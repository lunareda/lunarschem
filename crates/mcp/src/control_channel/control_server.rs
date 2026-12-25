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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
/// Most clients at once.
const MAX_CLIENTS: usize = 32;
/// How long a client may take to send a request with the token. One that never does would hold its place.
const CONTROL_LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a command may wait for the app to start on it. Once started, it takes as long as it needs.
const CONTROL_START_TIMEOUT: Duration = Duration::from_secs(10);

/// Pending command dispatched from the control channel to the UI/session thread.
pub struct ControlRequest {
    pub command_id: String,
    pub params: Value,
    reply_tx: mpsc::SyncSender<Result<Value, String>>,
    started: Arc<AtomicBool>,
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
                let clients = Arc::new(Clients {
                    token: token_worker,
                    max_line_bytes,
                    tx,
                    on_request: wake_cb,
                    shutdown: shutdown_worker,
                });
                accept_loop(&listener, &clients);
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
        let req = self.rx.try_recv().ok()?;
        req.started.store(true, Ordering::Release);
        Some(req)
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

/// What each client's thread needs.
struct Clients {
    token: String,
    max_line_bytes: usize,
    tx: mpsc::SyncSender<ControlRequest>,
    on_request: Arc<dyn Fn() + Send + Sync>,
    shutdown: Arc<AtomicBool>,
}

/// Each client gets a thread, so that one which waits for a long command, or says nothing, holds up no
/// other. The threads are not waited for at the end: they stop with the app.
fn accept_loop(listener: &TcpListener, clients: &Arc<Clients>) {
    while !clients.shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            // One of the counted is `clients` itself.
            Ok((stream, _peer)) if Arc::strong_count(clients) <= MAX_CLIENTS => {
                let _ = stream.set_nonblocking(false);
                let clients = Arc::clone(clients);
                let _ = thread::Builder::new()
                    .name("ferroschem-control-client".to_owned())
                    .spawn(move || handle_connection(stream, &clients));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => break,
        }
    }
}

/// The stream of a client, which ends at `until` while the client is not `known`, however slowly it sends.
struct Incoming {
    stream: TcpStream,
    until: Instant,
    known: Arc<AtomicBool>,
}

impl std::io::Read for Incoming {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut wait = CONTROL_IO_TIMEOUT;
        if !self.known.load(Ordering::Acquire) {
            wait = wait.min(self.until.saturating_duration_since(Instant::now()));
            if wait.is_zero() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
        }
        self.stream.set_read_timeout(Some(wait))?;
        self.stream.read(buf)
    }
}

fn handle_connection(mut stream: TcpStream, clients: &Clients) {
    let _ = stream.set_write_timeout(Some(CONTROL_IO_TIMEOUT));
    let Ok(read_stream) = stream.try_clone() else {
        return;
    };
    let known = Arc::new(AtomicBool::new(false));
    let mut reader = BufReader::new(Incoming {
        stream: read_stream,
        until: Instant::now() + CONTROL_LOGIN_TIMEOUT,
        known: Arc::clone(&known),
    });
    handle_control_io(&mut reader, &mut stream, clients, &known);
}

fn handle_control_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    clients: &Clients,
    known: &AtomicBool,
) {
    let max_line_bytes = clients.max_line_bytes;
    while !clients.shutdown.load(Ordering::Acquire) {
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
                let resp = handle_control_line(&line, clients, known);
                if write_json_line(writer, &resp).is_err() {
                    break;
                }
            }
        }
    }
}

fn handle_control_line(line: &str, clients: &Clients, known: &AtomicBool) -> Value {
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
    if !constant_time_eq(provided_token.as_bytes(), clients.token.as_bytes()) {
        return jsonrpc_err(req_id, ERR_UNAUTHORIZED, "unauthorized", None);
    }
    known.store(true, Ordering::Release);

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
            let started = Arc::new(AtomicBool::new(false));
            let req = ControlRequest {
                command_id: command_id.to_owned(),
                params: cmd_params,
                reply_tx,
                started: Arc::clone(&started),
            };
            if clients.tx.try_send(req).is_err() {
                return jsonrpc_err(req_id, ERR_INTERNAL, "control queue is full", None);
            }
            (clients.on_request)();

            let mut reply = reply_rx.recv_timeout(CONTROL_START_TIMEOUT);
            while matches!(reply, Err(mpsc::RecvTimeoutError::Timeout))
                && started.load(Ordering::Acquire)
            {
                reply = reply_rx.recv_timeout(CONTROL_START_TIMEOUT);
            }
            match reply {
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
mod tests;
