# SPDX-License-Identifier: GPL-3.0-or-later
"""JSON-RPC 2.0 transports for live Desktop control channel and headless CLI RPC."""

from __future__ import annotations

import ipaddress
import json
import os
import shutil
import socket
import subprocess
import tempfile
import threading
import weakref
from collections import deque
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence, Tuple, Union

MAX_DISCOVERY_BYTES = 64 * 1024
MAX_RPC_LINE_BYTES = 4 * 1024 * 1024
MAX_STDERR_BYTES = 64 * 1024
DEFAULT_TIMEOUT_SECS = 15.0


class FerroSchemError(RuntimeError):
    """Error returned by FerroSchem's JSON-RPC control channel or headless CLI."""

    def __init__(self, message: str, code: Optional[int] = None) -> None:
        super().__init__(message)
        self.code = code


def default_session_file() -> Path:
    """Locate the runtime `session.json` written by a running `ferroschem-desktop`."""
    override = os.environ.get("FERROSCHEM_SESSION_FILE", "").strip()
    if override:
        return Path(override)

    xdg = os.environ.get("XDG_RUNTIME_DIR", "").strip()
    if xdg:
        return Path(xdg) / "ferroschem" / "session.json"

    home = os.environ.get("HOME", "").strip()
    if home:
        return Path(home) / ".cache" / "ferroschem" / "run" / "session.json"

    return Path(tempfile.gettempdir()) / "ferroschem-run" / "session.json"


def find_cli_binary() -> str:
    """Resolve the `ferroschem-cli` executable from env, PATH, or local target build."""
    env_bin = os.environ.get("FERROSCHEM_CLI", "").strip()
    if env_bin:
        return env_bin

    on_path = shutil.which("ferroschem-cli")
    if on_path:
        return on_path

    repo_root = Path(__file__).resolve().parents[2]
    exe_name = "ferroschem-cli.exe" if os.name == "nt" else "ferroschem-cli"
    for profile in ("debug", "release"):
        candidate = repo_root / "target" / profile / exe_name
        if candidate.is_file():
            return str(candidate)

    raise FerroSchemError(
        "could not locate `ferroschem-cli`; build it with `cargo build -p ferroschem-cli` "
        "or set FERROSCHEM_CLI"
    )


def _split_host_port(addr: str) -> Tuple[str, int]:
    addr = addr.strip()
    if addr.startswith("["):
        end_bracket = addr.find("]")
        if end_bracket <= 1 or not addr[end_bracket + 1 :].startswith(":"):
            raise FerroSchemError(f"invalid control address `{addr}`")
        host = addr[1:end_bracket]
        port_str = addr[end_bracket + 2 :]
    else:
        if ":" not in addr:
            raise FerroSchemError(f"invalid control address `{addr}`")
        host, port_str = addr.rsplit(":", 1)

    try:
        port = int(port_str)
    except ValueError as exc:
        raise FerroSchemError(f"invalid port in control address `{addr}`") from exc
    if not (1 <= port <= 65535):
        raise FerroSchemError(f"out-of-range port in control address `{addr}`")
    return host, port


def _ensure_loopback(host: str) -> None:
    if host.lower() == "localhost":
        return
    try:
        ip = ipaddress.ip_address(host)
    except ValueError as exc:
        raise FerroSchemError(f"refusing non-loopback control host `{host}`") from exc
    if not ip.is_loopback:
        raise FerroSchemError(f"refusing non-loopback control host `{host}`")


def _read_bounded_discovery(path: Path) -> Dict[str, Any]:
    try:
        with path.open("rb") as f:
            raw = f.read(MAX_DISCOVERY_BYTES + 1)
    except OSError as exc:
        raise FerroSchemError(
            f"cannot open control session file {path}: {exc} (is ferroschem-desktop running?)"
        ) from exc

    if len(raw) > MAX_DISCOVERY_BYTES:
        raise FerroSchemError(
            f"control session file {path} exceeds size limit ({MAX_DISCOVERY_BYTES} bytes)"
        )
    try:
        data = json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise FerroSchemError(f"invalid discovery JSON in {path}: {exc}") from exc
    if not isinstance(data, dict):
        raise FerroSchemError(f"discovery JSON in {path} must be an object")
    return data


def _read_bounded_line_from_bytes(stream: Any, max_bytes: int) -> str:
    buf = bytearray()
    while True:
        chunk = stream.readline(max_bytes - len(buf) + 1)
        if not chunk:
            break
        buf.extend(chunk)
        if len(buf) > max_bytes:
            raise FerroSchemError(
                f"JSON-RPC response exceeded limit ({max_bytes} bytes)"
            )
        if buf.endswith(b"\n"):
            break
    if not buf:
        raise FerroSchemError("FerroSchem closed connection without response")
    try:
        return bytes(buf).decode("utf-8").rstrip("\r\n")
    except UnicodeDecodeError as exc:
        raise FerroSchemError(f"JSON-RPC response is not valid UTF-8: {exc}") from exc


class ControlChannelTransport:
    """Loopback TCP JSON-RPC client talking to a live `ferroschem-desktop` instance."""

    def __init__(
        self,
        addr: str,
        token: str,
        timeout: float = DEFAULT_TIMEOUT_SECS,
    ) -> None:
        host, port = _split_host_port(addr)
        _ensure_loopback(host)
        if not token:
            raise FerroSchemError("control channel bearer token must not be empty")
        self.addr = addr
        self.host = host
        self.port = port
        self.token = token
        self.timeout = timeout
        self._next_id = 1

    @classmethod
    def from_discovery_file(
        cls,
        session_file: Optional[Union[str, Path]] = None,
        timeout: float = DEFAULT_TIMEOUT_SECS,
    ) -> "ControlChannelTransport":
        path = Path(session_file) if session_file is not None else default_session_file()
        info = _read_bounded_discovery(path)
        addr = info.get("addr")
        token = info.get("token")
        if not isinstance(addr, str) or not isinstance(token, str):
            raise FerroSchemError(f"discovery file {path} missing `addr` or `token`")
        return cls(addr=addr, token=token, timeout=timeout)

    def request(self, method: str, params: Optional[Dict[str, Any]] = None) -> Any:
        req_id = self._next_id
        self._next_id += 1
        payload = {
            "jsonrpc": "2.0",
            "id": req_id,
            "token": self.token,
            "method": method,
            "params": params if params is not None else {},
        }
        line = json.dumps(payload, separators=(",", ":")) + "\n"

        try:
            with socket.create_connection((self.host, self.port), timeout=self.timeout) as sock:
                sock.settimeout(self.timeout)
                sock.sendall(line.encode("utf-8"))
                with sock.makefile("rb") as reader:
                    resp_line = _read_bounded_line_from_bytes(reader, MAX_RPC_LINE_BYTES)
        except OSError as exc:
            raise FerroSchemError(
                f"failed communicating with control channel {self.addr}: {exc}"
            ) from exc

        return _unwrap_rpc_response(resp_line, expected_id=req_id)

    def close(self) -> None:
        """No persistent socket is held open across calls."""


class HeadlessRpcTransport:
    """Stateful stdio JSON-RPC client managing a `ferroschem-cli rpc` subprocess."""

    def __init__(
        self,
        open_file: Optional[Union[str, Path]] = None,
        *,
        name: Optional[str] = None,
        lib_dirs: Sequence[Union[str, Path]] = (),
        descend: Sequence[str] = (),
        rcfile: Optional[Union[str, Path]] = None,
        project: Optional[Union[str, Path]] = None,
        no_rcfile: bool = False,
        cli_bin: Optional[str] = None,
    ) -> None:
        exe = cli_bin or find_cli_binary()
        cmd: List[str] = [exe, "rpc"]
        if open_file is not None:
            cmd.extend(["--open", str(open_file)])
        else:
            cmd.append("--new")
        if name is not None:
            cmd.extend(["--name", name])
        for lib_dir in lib_dirs:
            cmd.extend(["--lib", str(lib_dir)])
        for inst in descend:
            cmd.extend(["--descend", inst])
        if rcfile is not None:
            cmd.extend(["--rcfile", str(rcfile)])
        if project is not None:
            cmd.extend(["--project", str(project)])
        if no_rcfile:
            cmd.append("--no-rcfile")

        try:
            self._proc: Optional[subprocess.Popen[bytes]] = subprocess.Popen(
                cmd,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
        except OSError as exc:
            raise FerroSchemError(f"failed to launch `{exe} rpc`: {exc}") from exc

        self._next_id = 1
        self._stderr_chunks: deque[bytes] = deque()
        self._stderr_bytes = 0
        self._stderr_lock = threading.Lock()
        self._stderr_thread: Optional[threading.Thread] = None
        if self._proc is not None and self._proc.stderr is not None:
            t = threading.Thread(
                target=self._drain_stderr,
                args=(self._proc.stderr,),
                daemon=True,
            )
            t.start()
            self._stderr_thread = t
        self._finalizer = weakref.finalize(self, _terminate_proc, self._proc)

        # Verify the child process came up cleanly (e.g., valid `--open` / `--rcfile`).
        try:
            self.request("ping", {})
        except Exception:
            self.close()
            stderr_msg = self._buffered_stderr()
            if stderr_msg:
                raise FerroSchemError(f"`ferroschem-cli rpc` startup failed: {stderr_msg}")
            raise

    def _drain_stderr(self, stream: Any) -> None:
        try:
            while True:
                chunk = stream.read(4096)
                if not chunk:
                    break
                with self._stderr_lock:
                    self._stderr_chunks.append(chunk)
                    self._stderr_bytes += len(chunk)
                    while self._stderr_bytes > MAX_STDERR_BYTES and self._stderr_chunks:
                        dropped = self._stderr_chunks.popleft()
                        self._stderr_bytes -= len(dropped)
        except OSError:
            pass

    def _buffered_stderr(self) -> str:
        with self._stderr_lock:
            raw = b"".join(self._stderr_chunks)
        return raw.decode("utf-8", errors="replace").strip()

    def request(self, method: str, params: Optional[Dict[str, Any]] = None) -> Any:
        proc = self._proc
        if proc is None or proc.poll() is not None:
            raise FerroSchemError("headless `ferroschem-cli rpc` process is not running")
        if proc.stdin is None or proc.stdout is None:
            raise FerroSchemError("headless `ferroschem-cli rpc` pipes are unavailable")

        req_id = self._next_id
        self._next_id += 1
        payload = {
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params if params is not None else {},
        }
        line = (json.dumps(payload, separators=(",", ":")) + "\n").encode("utf-8")

        try:
            proc.stdin.write(line)
            proc.stdin.flush()
            resp_line = _read_bounded_line_from_bytes(proc.stdout, MAX_RPC_LINE_BYTES)
        except FerroSchemError:
            self.close()
            raise
        except OSError as exc:
            self.close()
            raise FerroSchemError(f"stdio RPC error: {exc}") from exc

        return _unwrap_rpc_response(resp_line, expected_id=req_id)

    def close(self) -> None:
        proc = self._proc
        if proc is None:
            return
        self._proc = None
        if getattr(self, "_finalizer", None) is not None:
            self._finalizer.detach()
        _terminate_proc(proc)
        if self._stderr_thread is not None and self._stderr_thread.is_alive():
            self._stderr_thread.join(timeout=0.5)


def _terminate_proc(proc: Optional[subprocess.Popen[bytes]]) -> None:
    if proc is None:
        return
    if proc.poll() is None:
        try:
            if proc.stdin is not None and not proc.stdin.closed:
                shutdown = (
                    json.dumps({"jsonrpc": "2.0", "id": 0, "method": "shutdown"}) + "\n"
                ).encode("utf-8")
                proc.stdin.write(shutdown)
                proc.stdin.flush()
        except OSError:
            pass
        try:
            proc.wait(timeout=2.0)
        except subprocess.TimeoutExpired:
            proc.terminate()
            try:
                proc.wait(timeout=2.0)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
    for stream in (proc.stdin, proc.stdout, proc.stderr):
        if stream is not None and not stream.closed:
            try:
                stream.close()
            except OSError:
                pass


def _unwrap_rpc_response(resp_line: str, expected_id: Optional[int] = None) -> Any:
    try:
        resp = json.loads(resp_line)
    except json.JSONDecodeError as exc:
        raise FerroSchemError(f"invalid JSON-RPC response: {exc}") from exc

    if not isinstance(resp, dict):
        raise FerroSchemError("JSON-RPC response must be an object")

    resp_id = resp.get("id")
    if "error" in resp and resp["error"] is not None:
        if expected_id is not None and resp_id is not None and resp_id != expected_id:
            raise FerroSchemError(
                f"JSON-RPC response id mismatch: expected {expected_id}, got {resp_id}"
            )
        err = resp["error"]
        if isinstance(err, dict):
            msg = str(err.get("message", "RPC error"))
            code = err.get("code")
            raise FerroSchemError(msg, code=code if isinstance(code, int) else None)
        raise FerroSchemError(str(err))

    if expected_id is not None and resp_id != expected_id:
        raise FerroSchemError(
            f"JSON-RPC response id mismatch: expected {expected_id}, got {resp_id}"
        )

    if "result" not in resp:
        raise FerroSchemError("missing `result` in JSON-RPC response")
    return resp["result"]
