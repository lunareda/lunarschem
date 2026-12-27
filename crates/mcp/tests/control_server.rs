// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_mcp::control_server` through the public API.

use lunarschem_engine::Session;
use lunarschem_mcp::CommandBackend;
use lunarschem_mcp::control::ControlClient;
use lunarschem_mcp::control_server::ControlServer;
use lunarschem_mcp::protocol::{ERR_INVALID_REQUEST, ERR_UNAUTHORIZED, MAX_RPC_LINE_BYTES};
use lunarschem_mcp::server::{LineRead, read_bounded_line};
use serde_json::{Value, json};
use std::io::{BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{fs, thread};

static NEXT_CONTROL_TEST_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_CONTROL_TEST_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lunarschem_mcp_ctrl_{prefix}_{}_{}",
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

/// A simulation takes longer than the app may take to start on a command.
#[test]
fn a_long_command_is_waited_for() -> Result<(), Box<dyn std::error::Error>> {
    let server = ControlServer::start(None, || {})?;
    let client = ControlClient::new(server.addr().to_string(), server.token());
    let worker = thread::spawn(move || client.execute("sim.run", &Value::Null));
    let deadline = Instant::now() + Duration::from_secs(5);
    let request = loop {
        if let Some(request) = server.try_recv() {
            break request;
        }
        if Instant::now() > deadline {
            return Err("the command did not arrive".into());
        }
        thread::sleep(Duration::from_millis(1));
    };
    thread::sleep(Duration::from_secs(11));
    request.reply(Ok(json!("done")));
    let answer = worker.join().map_err(|_| "client thread panicked")??;
    assert_eq!(answer, json!("done"));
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
fn rejects_oversized_frame_and_keeps_connection_framed() -> Result<(), Box<dyn std::error::Error>> {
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

/// Anyone on this computer can connect, and a command can take minutes. Neither may hold up the others,
/// or the end of the app.
#[test]
fn a_silent_client_and_a_long_command_hold_up_nobody() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("busy")?;
    let disc_path = tmp.path.join("session.json");
    let server = ControlServer::start(Some(disc_path.clone()), || {})?;
    let mut silent = TcpStream::connect(server.addr())?;
    silent.write_all(b"\n")?;

    let client = ControlClient::from_discovery_file(&disc_path)?;
    let waiting = thread::spawn(move || client.execute("sim.run", &Value::Null));
    let began = Instant::now();
    let long = loop {
        if let Some(request) = server.try_recv() {
            break request;
        }
        assert!(began.elapsed() < Duration::from_secs(5), "the command came");
        thread::sleep(Duration::from_millis(5));
    };
    let other = ControlClient::from_discovery_file(&disc_path)?;
    assert_eq!(other.ping()?["ok"], json!(true));
    let began = Instant::now();
    drop(server);
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "the app can close"
    );
    drop(long);
    let answer = waiting.join().map_err(|_| "the client panicked")?;
    assert!(answer.is_err());
    Ok(())
}

/// An agent stays connected for days, and the app is closed and opened in between.
#[test]
fn a_connected_agent_finds_the_app_again_after_a_restart() -> Result<(), Box<dyn std::error::Error>>
{
    let tmp = TempDirGuard::new("restart")?;
    let disc_path = tmp.path.join("session.json");
    let first = ControlServer::start(Some(disc_path.clone()), || {})?;
    let mut agent = ControlClient::from_discovery_file(&disc_path)?;
    drop(first);
    let closed = CommandBackend::execute(&mut agent, "net.list", &Value::Null);
    assert!(closed.is_err_and(|why| why.contains("Ask the user to open it")));

    let second = ControlServer::start(Some(disc_path), || {})?;
    let asked =
        thread::spawn(move || CommandBackend::execute(&mut agent, "net.list", &Value::Null));
    let mut session = Session::new();
    let began = Instant::now();
    while !asked.is_finished() && began.elapsed() < Duration::from_secs(5) {
        second.drain_into_session(&mut session);
        thread::sleep(Duration::from_millis(1));
    }
    let answer = asked.join().map_err(|_| "the client panicked")??;
    assert_eq!(answer["nets"], json!([]));
    Ok(())
}
