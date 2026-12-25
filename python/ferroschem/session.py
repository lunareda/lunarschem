# SPDX-License-Identifier: GPL-3.0-or-later
"""High-level FerroSchem Python Session, atomic BatchBuilder, and Waveform helper."""

from __future__ import annotations

import base64
import binascii
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence, Tuple, Union

from .transport import ControlChannelTransport, FerroSchemError, HeadlessRpcTransport

PointLike = Union[Tuple[float, float], Sequence[float], Dict[str, float]]


@dataclass
class Waveform:
    """Sampled simulation waveform vectors returned by :meth:`Session.waveform`."""

    plot_name: str
    x: List[float]
    ys: Dict[str, List[float]] = field(default_factory=dict)
    units: Dict[str, str] = field(default_factory=dict)
    complex_samples: Dict[str, List[Dict[str, float]]] = field(default_factory=dict)

    def to_numpy(self) -> Dict[str, Any]:
        """Convert sampled vectors to NumPy arrays (requires optional `numpy`)."""
        try:
            import numpy as np  # type: ignore[import-not-found]
        except ImportError as exc:
            raise ImportError(
                "Waveform.to_numpy() requires optional `numpy` (`pip install ferroschem[numpy]`)"
            ) from exc

        arrays: Dict[str, Any] = {"x": np.asarray(self.x, dtype=float)}
        for name, values in self.ys.items():
            arrays[name] = np.asarray(values, dtype=float)
        return arrays


_ALLOWED_PLACE_OPTS = frozenset({"name", "props", "rot", "flip", "snap", "auto_name"})


def _validate_place_opts(opts: Dict[str, Any]) -> None:
    unknown = set(opts.keys()) - _ALLOWED_PLACE_OPTS
    if unknown:
        bad = ", ".join(sorted(unknown))
        raise TypeError(
            f"unsupported place() option(s): {bad} "
            f"(allowed: {', '.join(sorted(_ALLOWED_PLACE_OPTS))})"
        )


def _resolve_prop_target(target: Union[int, str, Dict[str, Any]]) -> Dict[str, Any]:
    if isinstance(target, dict):
        kind = target.get("kind")
        if not isinstance(kind, str) or not kind:
            raise ValueError("prop target dict must include a non-empty string `kind`")
        if kind != "document" and "index" not in target and "name" not in target:
            raise ValueError(
                "prop target dict must specify `index` or `name` (or use kind='document')"
            )
        return target
    if isinstance(target, int) and not isinstance(target, bool):
        return {"kind": "instance", "index": target}
    if isinstance(target, str):
        if not target.strip():
            raise ValueError("instance name target must be non-empty")
        return {"kind": "instance", "name": target}
    raise TypeError("`target` must be an int index, instance name string, or dict")


class BatchBuilder:
    """Context manager queuing edits and committing them atomically via `edit.batch`."""

    def __init__(self, session: "Session", label: str, source: Optional[str] = None) -> None:
        self._session = session
        self.label = label
        self.source = source
        self.commands: List[Dict[str, Any]] = []
        self.result: Optional[Dict[str, Any]] = None

    def execute(self, command_id: str, params: Optional[Dict[str, Any]] = None) -> "BatchBuilder":
        self.commands.append({"id": command_id, "params": params or {}})
        return self

    def add_wire(self, a: PointLike, b: PointLike, **opts: Any) -> "BatchBuilder":
        params: Dict[str, Any] = {"a": _norm_point(a), "b": _norm_point(b)}
        params.update(opts)
        return self.execute("sch.wire.add", params)

    def place(self, symbol: str, pos: PointLike, **opts: Any) -> "BatchBuilder":
        _validate_place_opts(opts)
        params: Dict[str, Any] = {"symbol": symbol, "pos": _norm_point(pos)}
        params.update(opts)
        return self.execute("sch.instance.place", params)

    def set_prop(
        self,
        target: Union[int, str, Dict[str, Any]],
        key: str,
        value: str,
    ) -> "BatchBuilder":
        resolved = _resolve_prop_target(target)
        return self.execute(
            "sch.prop.set",
            {"target": resolved, "key": key, "value": str(value)},
        )

    def __enter__(self) -> "BatchBuilder":
        return self

    def __exit__(self, exc_type: Any, exc_val: Any, exc_tb: Any) -> None:
        if exc_type is None and self.commands:
            self.result = self._session.batch(
                self.commands,
                label=self.label,
                source=self.source,
            )


class Session:
    """Python automation facade over FerroSchem's unified `Session::execute` engine."""

    def __init__(self, transport: Union[ControlChannelTransport, HeadlessRpcTransport]) -> None:
        self._transport = transport

    def __enter__(self) -> "Session":
        return self

    def __exit__(self, exc_type: Any, exc_val: Any, exc_tb: Any) -> None:
        self.close()

    def close(self) -> None:
        self._transport.close()

    def ping(self) -> Dict[str, Any]:
        return dict(self._transport.request("ping", {}))

    def execute(self, command_id: str, params: Optional[Dict[str, Any]] = None) -> Any:
        return self._transport.request(
            "execute",
            {"id": command_id, "params": params if params is not None else {}},
        )

    def batch(
        self,
        commands: Sequence[Dict[str, Any]],
        *,
        label: str = "Python batch",
        source: Optional[str] = None,
    ) -> Dict[str, Any]:
        params: Dict[str, Any] = {"label": label, "commands": list(commands)}
        if source is not None:
            params["source"] = source
        return dict(self.execute("edit.batch", params))

    def atomic(self, label: str = "Python batch", *, source: Optional[str] = None) -> BatchBuilder:
        return BatchBuilder(self, label=label, source=source)

    # ---- Document & File Helpers ----

    def load_text(self, text: str, *, name: Optional[str] = None) -> Dict[str, Any]:
        params: Dict[str, Any] = {"text": text}
        if name is not None:
            params["name"] = name
        return dict(self.execute("doc.load", params))

    def load_file(self, path: Union[str, Path]) -> Dict[str, Any]:
        p = Path(path)
        return self.load_text(p.read_text(encoding="utf-8"), name=p.name)

    def export(self, fmt: str = "native") -> str:
        res = self.execute("doc.export", {"format": fmt})
        return str(res["text"])

    def save(self, path: Union[str, Path], fmt: Optional[str] = None) -> Path:
        out = Path(path)
        chosen = fmt
        if chosen is None:
            chosen = "xschem" if out.suffix.lower() in {".sch", ".sym"} else "native"
        text = self.export(chosen)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(text, encoding="utf-8")
        return out

    # ---- Schematic Editing ----

    def add_wire(self, a: PointLike, b: PointLike, **opts: Any) -> Dict[str, Any]:
        params: Dict[str, Any] = {"a": _norm_point(a), "b": _norm_point(b)}
        params.update(opts)
        return dict(self.execute("sch.wire.add", params))

    def place(self, symbol: str, pos: PointLike, **opts: Any) -> Dict[str, Any]:
        _validate_place_opts(opts)
        params: Dict[str, Any] = {"symbol": symbol, "pos": _norm_point(pos)}
        params.update(opts)
        return dict(self.execute("sch.instance.place", params))

    def move_instance(
        self,
        *,
        indices: Optional[Sequence[int]] = None,
        pos: Optional[PointLike] = None,
        dx: Optional[float] = None,
        dy: Optional[float] = None,
        snap: Optional[bool] = None,
    ) -> Dict[str, Any]:
        params: Dict[str, Any] = {}
        if indices is not None:
            params["indices"] = list(indices)
        if pos is not None:
            params["pos"] = _norm_point(pos)
        if dx is not None:
            params["dx"] = dx
        if dy is not None:
            params["dy"] = dy
        if snap is not None:
            params["snap"] = snap
        return dict(self.execute("sch.instance.move", params))

    def rotate_instance(
        self,
        *,
        indices: Optional[Sequence[int]] = None,
        turns: int = 1,
    ) -> Dict[str, Any]:
        params: Dict[str, Any] = {"turns": turns}
        if indices is not None:
            params["indices"] = list(indices)
        return dict(self.execute("sch.instance.rotate", params))

    def flip_instance(
        self,
        *,
        indices: Optional[Sequence[int]] = None,
        axis: str = "x",
    ) -> Dict[str, Any]:
        params: Dict[str, Any] = {"axis": axis}
        if indices is not None:
            params["indices"] = list(indices)
        return dict(self.execute("sch.instance.flip", params))

    def set_prop(
        self,
        target: Union[int, str, Dict[str, Any]],
        key: str,
        value: str,
    ) -> Dict[str, Any]:
        resolved = _resolve_prop_target(target)
        try:
            return dict(
                self.execute(
                    "sch.prop.set",
                    {"target": resolved, "key": key, "value": str(value)},
                )
            )
        except FerroSchemError as exc:
            if isinstance(target, str) and "not found" in str(exc):
                raise KeyError(f"instance `{target}` not found") from exc
            raise

    def undo(self) -> Dict[str, Any]:
        return dict(self.execute("edit.undo", {}))

    def redo(self) -> Dict[str, Any]:
        return dict(self.execute("edit.redo", {}))

    def history(self) -> Dict[str, Any]:
        return dict(self.execute("edit.history.list", {}))

    # ---- Query, Netlist & Render ----

    def wire_count(self) -> int:
        return int(self.execute("sch.wire.count", {}))

    def instances(self) -> List[Dict[str, Any]]:
        return list(self.execute("doc.instances", {}))

    def nets(self) -> Dict[str, Any]:
        return dict(self.execute("net.list", {}))

    def inspect_net(self, name: str) -> Dict[str, Any]:
        return dict(self.execute("net.inspect", {"name": name}))

    def netlist_spice(self, **opts: Any) -> Dict[str, Any]:
        return dict(self.execute("netlist.spice", opts))

    def render(self, fmt: str = "svg", **opts: Any) -> Dict[str, Any]:
        params = {"format": fmt}
        params.update(opts)
        res = dict(self.execute("view.render", params))
        if fmt.lower() == "png" and "png_base64" in res:
            try:
                res["bytes"] = base64.b64decode(res["png_base64"], validate=True)
            except (binascii.Error, ValueError) as exc:
                raise FerroSchemError(f"invalid base64 PNG payload: {exc}") from exc
        return res

    def render_png_bytes(self, **opts: Any) -> bytes:
        res = self.render("png", **opts)
        data = res.get("bytes")
        if not isinstance(data, (bytes, bytearray)):
            raise RuntimeError("view.render did not return PNG bytes")
        return bytes(data)

    # ---- Scripting & Project ----

    def eval_lua(self, code: str, **opts: Any) -> Dict[str, Any]:
        params: Dict[str, Any] = {"lang": "lua", "code": code}
        params.update(opts)
        return dict(self.execute("script.eval", params))

    def eval_tcl(self, code: str) -> Dict[str, Any]:
        return dict(self.execute("script.eval", {"lang": "tcl", "code": code}))

    def project_config(self) -> Dict[str, Any]:
        return dict(self.execute("project.config.get", {}))

    def load_toml(self, text: str, **opts: Any) -> Dict[str, Any]:
        params: Dict[str, Any] = {"text": text}
        params.update(opts)
        return dict(self.execute("project.config.load_toml", params))

    def load_xschemrc(self, text: str, **opts: Any) -> Dict[str, Any]:
        params: Dict[str, Any] = {"text": text}
        params.update(opts)
        return dict(self.execute("project.config.load_xschemrc", params))

    # ---- Simulation & FerroSignal ----

    def configure_sim(self, **opts: Any) -> Dict[str, Any]:
        return dict(self.execute("sim.config.set", opts))

    def prepare_sim(self, **opts: Any) -> Dict[str, Any]:
        return dict(self.execute("sim.prepare", opts))

    def run_sim(self, **opts: Any) -> Dict[str, Any]:
        return dict(self.execute("sim.run", opts))

    def sim_signals(self) -> Dict[str, Any]:
        return dict(self.execute("sim.signals", {}))

    def sim_sample(self, signal: str, **opts: Any) -> Dict[str, Any]:
        params: Dict[str, Any] = {"signal": signal}
        params.update(opts)
        return dict(self.execute("sim.sample", params))

    def sim_measure(self, signal: str, **opts: Any) -> Dict[str, Any]:
        params: Dict[str, Any] = {"signal": signal}
        params.update(opts)
        return dict(self.execute("sim.measure", params))

    def sim_op_summary(self, **opts: Any) -> Dict[str, Any]:
        return dict(self.execute("sim.op.summary", opts))

    def render_plot(self, signals: Sequence[str], fmt: str = "svg", **opts: Any) -> Dict[str, Any]:
        params: Dict[str, Any] = {"signals": list(signals), "format": fmt}
        params.update(opts)
        res = dict(self.execute("sim.plot.render", params))
        if fmt.lower() == "png" and "png_base64" in res:
            try:
                res["bytes"] = base64.b64decode(res["png_base64"], validate=True)
            except (binascii.Error, ValueError) as exc:
                raise FerroSchemError(f"invalid base64 PNG payload: {exc}") from exc
        return res

    def waveform(self, signals: Sequence[str], **opts: Any) -> Waveform:
        """Sample one or more simulation signals into a structured :class:`Waveform`."""
        sig_list = list(signals)
        if not sig_list:
            raise ValueError("`signals` must contain at least one signal name")

        x_vals: List[float] = []
        ys: Dict[str, List[float]] = {}
        units: Dict[str, str] = {}
        complex_samples: Dict[str, List[Dict[str, float]]] = {}
        plot_name = ""

        for idx, sig_name in enumerate(sig_list):
            sampled = self.sim_sample(sig_name, **opts)
            if idx == 0:
                plot_name = str(sampled.get("plot_name", ""))
                x_vals = [float(pt["x"]) for pt in sampled.get("samples", [])]
            canonical_name = str(sampled.get("signal", sig_name))
            units[canonical_name] = str(sampled.get("unit", ""))
            pts = sampled.get("samples", [])
            if sampled.get("is_complex"):
                complex_samples[canonical_name] = [
                    {
                        "x": float(pt["x"]),
                        "re": float(pt["re"]),
                        "im": float(pt["im"]),
                        "magnitude_db": float(pt["magnitude_db"]),
                        "phase_deg": float(pt["phase_deg"]),
                    }
                    for pt in pts
                ]
                ys[canonical_name] = [float(pt["magnitude_db"]) for pt in pts]
            else:
                ys[canonical_name] = [float(pt["y"]) for pt in pts]

        return Waveform(
            plot_name=plot_name,
            x=x_vals,
            ys=ys,
            units=units,
            complex_samples=complex_samples,
        )


Client = Session


def _norm_point(pt: PointLike) -> Union[List[float], Dict[str, float]]:
    if isinstance(pt, dict):
        return {"x": float(pt["x"]), "y": float(pt["y"])}
    seq = list(pt)
    if len(seq) != 2:
        raise ValueError(f"point must have 2 coordinates, got {len(seq)}")
    return [float(seq[0]), float(seq[1])]
