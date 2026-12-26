// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end integration tests for `lunarschem-cli connect` and
//! `lunarschem-cli mcp --connect-session`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lunarschem_engine::{Session, base64};
use lunarschem_mcp::ControlServer;
use serde_json::{Value, json};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lunarschem_cli_ctrl_{prefix}_{}_{}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir)?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lunarschem-cli")
}

#[test]
fn cli_connect_and_mcp_drive_live_control_server() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("live")?;
    let disc_path = tmp.path().join("session.json");

    let server = ControlServer::start(Some(disc_path.clone()), || {})?;
    let disc_for_worker = disc_path.clone();

    let worker = thread::spawn(move || -> Result<(), String> {
        let run = (|| -> Result<(), Box<dyn std::error::Error>> {
            // 1. Ping live session
            let ping_out = Command::new(cli_bin())
                .args([
                    "connect",
                    "--session",
                    &disc_for_worker.to_string_lossy(),
                    "--ping",
                ])
                .output()?;
            assert!(
                ping_out.status.success(),
                "connect --ping failed: {}",
                String::from_utf8_lossy(&ping_out.stderr)
            );
            let ping_val: Value = serde_json::from_slice(&ping_out.stdout)?;
            assert_eq!(ping_val["ok"], json!(true));

            // 2. Mutate live session via `connect sch.wire.add`
            let add_out = Command::new(cli_bin())
                .args([
                    "connect",
                    "--session",
                    &disc_for_worker.to_string_lossy(),
                    "sch.wire.add",
                    r#"{"a":[0,0],"b":[40,0],"lab":"VIN"}"#,
                ])
                .output()?;
            assert!(
                add_out.status.success(),
                "connect sch.wire.add failed: {}",
                String::from_utf8_lossy(&add_out.stderr)
            );

            // 3. Attach MCP stdio server to the same live session and verify net_list + PNG render
            let mcp_reqs = [
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "initialize",
                    "params": { "protocolVersion": "2025-03-26" }
                }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/call",
                    "params": { "name": "net_list", "arguments": {} }
                }),
                json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/call",
                    "params": { "name": "view_render", "arguments": { "format": "png", "width": 160, "height": 120 } }
                }),
            ];
            let mut payload = String::new();
            for msg in &mcp_reqs {
                payload.push_str(&serde_json::to_string(msg)?);
                payload.push('\n');
            }

            let mut child = Command::new(cli_bin())
                .args([
                    "mcp",
                    "--connect-session",
                    &disc_for_worker.to_string_lossy(),
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;

            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(payload.as_bytes())?;
            }
            let mcp_out = child.wait_with_output()?;
            assert!(
                mcp_out.status.success(),
                "mcp --connect-session failed: {}",
                String::from_utf8_lossy(&mcp_out.stderr)
            );
            assert!(mcp_out.stderr.is_empty());

            let stdout_str = String::from_utf8(mcp_out.stdout)?;
            let resps: Vec<Value> = stdout_str
                .lines()
                .map(serde_json::from_str)
                .collect::<Result<_, _>>()?;
            assert_eq!(resps.len(), 3);

            let nets_text = resps[1]["result"]["content"][0]["text"]
                .as_str()
                .ok_or("missing net_list text")?;
            assert!(nets_text.contains("VIN"));

            assert_eq!(resps[2]["result"]["content"][0]["type"], json!("image"));
            let b64 = resps[2]["result"]["content"][0]["data"]
                .as_str()
                .ok_or("missing image data")?;
            let png = base64::decode(b64)?;
            assert!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
            Ok(())
        })();
        run.map_err(|e| e.to_string())
    });

    let mut session = Session::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !worker.is_finished() && Instant::now() < deadline {
        server.drain_into_session(&mut session);
        thread::sleep(Duration::from_millis(1));
    }
    server.drain_into_session(&mut session);
    if !worker.is_finished() {
        return Err("timed out waiting for control channel CLI worker".into());
    }

    worker.join().map_err(|_| "client worker panicked")??;
    assert_eq!(session.execute("sch.wire.count", &Value::Null)?, json!(1));
    Ok(())
}
