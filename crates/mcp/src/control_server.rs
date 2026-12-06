// SPDX-License-Identifier: GPL-3.0-or-later
//! Loopback TCP control server + `mpsc` UI-thread request bridge
//! (`#[cfg(not(target_arch = "wasm32"))]`).

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ferroschem_engine::Session;
use serde_json::{Value, json};

use crate::control::{SessionDiscovery, constant_time_eq, generate_token, write_discovery_file};
use crate::protocol::{
    ERR_COMMAND_FAILED, ERR_INTERNAL, ERR_INVALID_PARAMS, ERR_INVALID_REQUEST,
    ERR_METHOD_NOT_FOUND, ERR_PARSE, ERR_UNAUTHORIZED, MAX_RPC_LINE_BYTES, jsonrpc_err, jsonrpc_ok,
};
use crate::server::{LineRead, read_bounded_line, write_json_line};

const CONTROL_QUEUE_CAP: usize = 64;
const CONTROL_IO_TIMEOUT: Duration = Duration::from_secs(5);
const CONTROL_REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Pending command dispatched from the control channel to the UI/session thread.
pub struct ControlRequest {
    pub command_id: String,
    pub params: Value,
    reply_tx: mpsc::SyncSender<Result<Value, String>>,
}

impl ControlRequest {
    /// Deliver the execution result back to the waiting control-channel client.
    pub fn reply(self, outcome: Result<Value, String>) {
        let _ = self.reply_tx.send(outcome);
    }
}

/// Authenticated `127.0.0.1:0` JSON-RPC server bridging remote commands over `mpsc`.
pub struct ControlServer {
    addr: SocketAddr,
    token: String,
    discovery_path: Option<PathBuf>,
    shutdown: Arc<AtomicBool>,
    rx: mpsc::Receiver<ControlRequest>,
    thread: Option<thread::JoinHandle<()>>,
}

impl ControlServer {
    /// Bind on `127.0.0.1:0`, generate a 256-bit token, optionally write a `0o600`
    /// discovery file, and invoke `on_request` whenever a command is queued.
    pub fn start<F>(discovery_path: Option<PathBuf>, on_request: F) -> Result<Self, String>
    where
        F: Fn() + Send + Sync + 'static,
    {
        Self::start_with_max_line_bytes(discovery_path, MAX_RPC_LINE_BYTES, on_request)
    }

    /// Start a control server with an explicit per-line frame cap (primarily for tests).
    pub fn start_with_max_line_bytes<F>(
        discovery_path: Option<PathBuf>,
        max_line_bytes: usize,
        on_request: F,
    ) -> Result<Self, String>
    where
        F: Fn() + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("failed to bind localhost control listener: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("failed to configure control listener: {e}"))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("failed to read control listener address: {e}"))?;
        let token = generate_token()?;

        if let Some(path) = discovery_path.as_deref() {
            let started_unix_secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let discovery = SessionDiscovery {
                pid: std::process::id(),
                addr: addr.to_string(),
                token: token.clone(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
                started_unix_secs,
            };
            write_discovery_file(path, &discovery)?;
        }

        let (tx, rx) = mpsc::sync_channel::<ControlRequest>(CONTROL_QUEUE_CAP);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_worker = Arc::clone(&shutdown);
        let token_worker = token.clone();
        let wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(on_request);

        let thread = thread::Builder::new()
            .name("ferroschem-control".to_owned())
            .spawn(move || {
                accept_loop(
                    listener,
                    &token_worker,
                    max_line_bytes,
                    &tx,
                    &wake_cb,
                    &shutdown_worker,
                );
            })
            .map_err(|e| format!("failed to spawn control thread: {e}"))?;

        Ok(Self {
            addr,
            token,
            discovery_path,
            shutdown,
            rx,
            thread: Some(thread),
        })
    }

    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    #[must_use]
    pub fn discovery_path(&self) -> Option<&Path> {
        self.discovery_path.as_deref()
    }

    #[must_use]
    pub fn try_recv(&self) -> Option<ControlRequest> {
        self.rx.try_recv().ok()
    }

    /// Drain all currently queued requests directly against `session`.
    pub fn drain_into_session(&self, session: &mut Session) -> usize {
        let mut count = 0;
        while let Some(req) = self.try_recv() {
            let outcome = session
                .execute(&req.command_id, &req.params)
                .map_err(|e| e.to_string());
            req.reply(outcome);
            count += 1;
        }
        count
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        if let Some(path) = self.discovery_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn accept_loop(
    listener: TcpListener,
    expected_token: &str,
    max_line_bytes: usize,
    tx: &mpsc::SyncSender<ControlRequest>,
    on_request: &Arc<dyn Fn() + Send + Sync>,
    shutdown: &AtomicBool,
) {
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _peer)) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                let _ = stream.set_nonblocking(false);
                handle_connection(stream, expected_token, max_line_bytes, tx, on_request);
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => break,
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    expected_token: &str,
    max_line_bytes: usize,
    tx: &mpsc::SyncSender<ControlRequest>,
    on_request: &Arc<dyn Fn() + Send + Sync>,
) {
    let _ = stream.set_read_timeout(Some(CONTROL_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONTROL_IO_TIMEOUT));

    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_stream);
    handle_control_io(
        &mut reader,
        &mut stream,
        expected_token,
        max_line_bytes,
        tx,
        on_request,
    );
}

fn handle_control_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    expected_token: &str,
    max_line_bytes: usize,
    tx: &mpsc::SyncSender<ControlRequest>,
    on_request: &Arc<dyn Fn() + Send + Sync>,
) {
    loop {
        match read_bounded_line(reader, max_line_bytes) {
            Ok(LineRead::Eof) | Err(_) => break,
            Ok(LineRead::TooLong) => {
                let err = jsonrpc_err(
                    Value::Null,
                    ERR_INVALID_REQUEST,
                    format!("control line exceeds maximum size ({max_line_bytes} bytes)"),
                    None,
                );
                if write_json_line(writer, &err).is_err() {
                    break;
                }
            }
            Ok(LineRead::InvalidUtf8) => {
                let err = jsonrpc_err(
                    Value::Null,
                    crate::protocol::ERR_PARSE,
                    "control line is not valid UTF-8",
                    None,
                );
                if write_json_line(writer, &err).is_err() {
                    break;
                }
            }
            Ok(LineRead::Line(line)) => {
                if line.trim().is_empty() {
                    continue;
                }
                let resp = handle_control_line(&line, expected_token, tx, on_request);
                if write_json_line(writer, &resp).is_err() {
                    break;
                }
            }
        }
    }
}

fn handle_control_line(
    line: &str,
    expected_token: &str,
    tx: &mpsc::SyncSender<ControlRequest>,
    on_request: &Arc<dyn Fn() + Send + Sync>,
) -> Value {
    let val: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(err) => {
            return jsonrpc_err(Value::Null, ERR_PARSE, format!("invalid JSON: {err}"), None);
        }
    };
    let Some(obj) = val.as_object() else {
        return jsonrpc_err(
            Value::Null,
            ERR_INVALID_REQUEST,
            "control request must be a JSON object",
            None,
        );
    };
    let req_id = obj.get("id").cloned().unwrap_or(Value::Null);

    let provided_token = obj.get("token").and_then(Value::as_str).unwrap_or("");
    if !constant_time_eq(provided_token.as_bytes(), expected_token.as_bytes()) {
        return jsonrpc_err(req_id, ERR_UNAUTHORIZED, "unauthorized", None);
    }

    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return jsonrpc_err(
            req_id,
            ERR_INVALID_REQUEST,
            "`jsonrpc` must be \"2.0\"",
            None,
        );
    }

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return jsonrpc_err(req_id, ERR_INVALID_REQUEST, "missing string `method`", None);
    };

    match method {
        "ping" => jsonrpc_ok(
            req_id,
            json!({
                "ok": true,
                "pid": std::process::id(),
                "version": env!("CARGO_PKG_VERSION"),
            }),
        ),
        "execute" => {
            let Some(params_obj) = obj.get("params").and_then(Value::as_object) else {
                return jsonrpc_err(
                    req_id,
                    ERR_INVALID_PARAMS,
                    "`execute` params must be an object",
                    None,
                );
            };
            let Some(command_id) = params_obj
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return jsonrpc_err(
                    req_id,
                    ERR_INVALID_PARAMS,
                    "missing non-empty string `params.id`",
                    None,
                );
            };
            let cmd_params = params_obj.get("params").cloned().unwrap_or(Value::Null);

            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            let req = ControlRequest {
                command_id: command_id.to_owned(),
                params: cmd_params,
                reply_tx,
            };
            if tx.try_send(req).is_err() {
                return jsonrpc_err(req_id, ERR_INTERNAL, "control queue is full", None);
            }
            (on_request)();

            match reply_rx.recv_timeout(CONTROL_REPLY_TIMEOUT) {
                Ok(Ok(result)) => jsonrpc_ok(req_id, result),
                Ok(Err(err)) => jsonrpc_err(req_id, ERR_COMMAND_FAILED, err, None),
                Err(_) => jsonrpc_err(
                    req_id,
                    ERR_INTERNAL,
                    "timed out waiting for UI session response",
                    None,
                ),
            }
        }
        other => jsonrpc_err(
            req_id,
            ERR_METHOD_NOT_FOUND,
            format!("unknown control method `{other}`"),
            None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;
    use std::time::Instant;

    use super::*;
    use crate::control::ControlClient;

    static NEXT_CONTROL_TEST_ID: AtomicU64 = AtomicU64::new(1);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Result<Self, Box<dyn std::error::Error>> {
            let id = NEXT_CONTROL_TEST_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "ferroschem_mcp_ctrl_{prefix}_{}_{}",
                std::process::id(),
                id
            ));
            fs::create_dir_all(&dir)?;
            Ok(Self { path: dir })
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn authenticated_client_executes_commands_and_discovery_cleans_up()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = TempDirGuard::new("auth")?;
        let disc_path = tmp.path.join("session.json");

        let woken = Arc::new(AtomicBool::new(false));
        let woken_cb = Arc::clone(&woken);
        let server = ControlServer::start(Some(disc_path.clone()), move || {
            woken_cb.store(true, Ordering::Release);
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&disc_path)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let disc_for_worker = disc_path.clone();
        let worker = thread::spawn(move || -> Result<(), String> {
            let client = ControlClient::from_discovery_file(&disc_for_worker)?;
            let pong = client.ping()?;
            if pong["ok"] != json!(true) {
                return Err(format!("unexpected ping response: {pong}"));
            }
            client.execute(
                "sch.wire.add",
                &json!({ "a": [0, 0], "b": [40, 0], "lab": "VIN" }),
            )?;
            let nets = client.execute("net.list", &Value::Null)?;
            if nets["nets"][0]["name"] != json!("VIN") {
                return Err(format!("unexpected nets: {nets}"));
            }
            let render = client.execute(
                "view.render",
                &json!({ "format": "png", "width": 64, "height": 64 }),
            )?;
            if render["png_base64"].as_str().is_none() {
                return Err("missing png_base64".to_owned());
            }
            Ok(())
        });

        let mut session = Session::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !worker.is_finished() && Instant::now() < deadline {
            server.drain_into_session(&mut session);
            thread::sleep(Duration::from_millis(1));
        }
        server.drain_into_session(&mut session);
        if !worker.is_finished() {
            return Err("timed out waiting for control client worker".into());
        }

        worker.join().map_err(|_| "client thread panicked")??;
        assert!(woken.load(Ordering::Acquire));
        assert_eq!(session.execute("sch.wire.count", &Value::Null)?, json!(1));

        drop(server);
        assert!(!disc_path.exists());
        Ok(())
    }

    #[test]
    fn rejects_missing_or_wrong_bearer_token_without_mutating_session()
    -> Result<(), Box<dyn std::error::Error>> {
        let server = ControlServer::start(None, || {})?;

        let bad_client = ControlClient::new(server.addr().to_string(), "wrong-token");
        let ping_err = bad_client.ping();
        assert!(ping_err.is_err());
        let exec_err = bad_client.execute("sch.wire.add", &json!({ "a": [0, 0], "b": [20, 0] }));
        assert!(exec_err.is_err());

        // Missing token field altogether via raw TCP.
        let mut raw = TcpStream::connect(server.addr())?;
        raw.write_all(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)?;
        raw.write_all(b"\n")?;
        let mut reader = BufReader::new(&raw);
        let line = match read_bounded_line(&mut reader, MAX_RPC_LINE_BYTES)? {
            LineRead::Line(s) => s,
            _ => return Err("expected error response".into()),
        };
        let parsed: Value = serde_json::from_str(&line)?;
        assert_eq!(parsed["error"]["code"], json!(ERR_UNAUTHORIZED));
        assert!(server.try_recv().is_none());
        Ok(())
    }

    #[test]
    fn rejects_oversized_frame_and_keeps_connection_framed()
    -> Result<(), Box<dyn std::error::Error>> {
        let server = ControlServer::start_with_max_line_bytes(None, 160, || {})?;
        let mut stream = TcpStream::connect(server.addr())?;
        let oversized = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"token\":\"{}\",\"method\":\"ping\",\"pad\":\"{}\"}}\n",
            server.token(),
            "a".repeat(128)
        );
        stream.write_all(oversized.as_bytes())?;
        let valid = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"token\":\"{}\",\"method\":\"ping\"}}\n",
            server.token()
        );
        stream.write_all(valid.as_bytes())?;
        stream.flush()?;

        let mut reader = BufReader::new(&stream);
        let first = match read_bounded_line(&mut reader, MAX_RPC_LINE_BYTES)? {
            LineRead::Line(s) => serde_json::from_str::<Value>(&s)?,
            _ => return Err("expected first error line".into()),
        };
        let second = match read_bounded_line(&mut reader, MAX_RPC_LINE_BYTES)? {
            LineRead::Line(s) => serde_json::from_str::<Value>(&s)?,
            _ => return Err("expected second ok line".into()),
        };

        assert_eq!(first["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(second["id"], json!(2));
        assert_eq!(second["result"]["ok"], json!(true));
        Ok(())
    }

    #[test]
    fn client_refuses_non_loopback_address() {
        let client = ControlClient::new("8.8.8.8:1234", "tok");
        let err = client.ping();
        assert!(err.is_err());
    }

    #[test]
    fn control_io_enforces_token_and_recovers_from_oversized_frames()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::io::Cursor;

        let (tx, rx) = mpsc::sync_channel::<ControlRequest>(8);
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let expected = "secret-token";
        let payload = [
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":2,"token":"wrong","method":"ping"}"#.to_owned(),
            format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":3,\"token\":\"{expected}\",\"method\":\"ping\",\"pad\":\"{}\"}}",
                "x".repeat(128)
            ),
            format!("{{\"jsonrpc\":\"2.0\",\"id\":4,\"token\":\"{expected}\",\"method\":\"ping\"}}"),
        ]
        .join("\n");

        let mut reader = Cursor::new(payload.into_bytes());
        let mut out = Vec::new();
        handle_control_io(&mut reader, &mut out, expected, 96, &tx, &wake);

        assert!(rx.try_recv().is_err());
        let text = String::from_utf8(out)?;
        let lines: Vec<Value> = text
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["error"]["code"], json!(ERR_UNAUTHORIZED));
        assert_eq!(lines[1]["error"]["code"], json!(ERR_UNAUTHORIZED));
        assert_eq!(lines[2]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(lines[3]["id"], json!(4));
        assert_eq!(lines[3]["result"]["ok"], json!(true));
        Ok(())
    }
}
