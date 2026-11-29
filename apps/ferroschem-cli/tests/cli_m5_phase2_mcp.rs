// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end stdio JSON-RPC 2.0 integration test for `ferroschem-cli mcp`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use ferroschem_engine::base64;
use serde_json::{Value, json};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferroschem_cli_m5_mcp_{prefix}_{}_{}",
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
    env!("CARGO_BIN_EXE_ferroschem-cli")
}

fn write_rc_symbol_lib(lib_root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let devices = lib_root.join("devices");
    fs::create_dir_all(&devices)?;

    fs::write(
        devices.join("ipin.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\nV {}\nS {}\nE {}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n",
    )?;
    fs::write(
        devices.join("opin.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=opin format=\"*.opin @lab\" template=\"name=p1 lab=xxx\"}\nV {}\nS {}\nE {}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n",
    )?;
    fs::write(
        devices.join("gnd.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nV {}\nS {}\nE {}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
    )?;
    fs::write(
        devices.join("res.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nV {}\nS {}\nE {}\nL 4 0 -30 0 30 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
    )?;
    fs::write(
        devices.join("capa.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=capacitor format=\"@name @pinlist @value m=@m\" template=\"name=C1 value=1p m=1\"}\nV {}\nS {}\nE {}\nL 4 -10 -6 10 -6 {}\nL 4 -10 6 10 6 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n",
    )?;
    Ok(())
}

#[test]
fn mcp_stdio_builds_rc_circuit_netlists_and_renders_png() -> Result<(), Box<dyn std::error::Error>>
{
    let tmp = TempDirGuard::new("stdio")?;
    write_rc_symbol_lib(tmp.path())?;

    let messages = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        }),
        json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "edit_batch",
                "arguments": {
                    "label": "Build RC lowpass",
                    "commands": [
                        { "id": "sch.instance.place", "params": { "symbol": "devices/ipin.sym", "pos": [0.0, 0.0], "props": { "lab": "VIN" } } },
                        { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [70.0, 0.0], "rot": 1, "snap": false, "props": { "value": "10k" } } },
                        { "id": "sch.instance.place", "params": { "symbol": "devices/capa.sym", "pos": [140.0, 70.0], "snap": false, "props": { "value": "1n" } } },
                        { "id": "sch.instance.place", "params": { "symbol": "devices/opin.sym", "pos": [180.0, 0.0], "props": { "lab": "VOUT" } } },
                        { "id": "sch.instance.place", "params": { "symbol": "devices/gnd.sym", "pos": [140.0, 140.0] } },
                        { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0], "lab": "VIN" } },
                        { "id": "sch.wire.add", "params": { "a": [100.0, 0.0], "b": [180.0, 0.0], "lab": "VOUT" } },
                        { "id": "sch.wire.add", "params": { "a": [140.0, 0.0], "b": [140.0, 40.0] } },
                        { "id": "sch.wire.add", "params": { "a": [140.0, 100.0], "b": [140.0, 140.0], "lab": "0" } }
                    ]
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "net_list",
                "arguments": {}
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "netlist_spice",
                "arguments": { "top_name": "rc_mcp" }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "view_render",
                "arguments": { "format": "png", "width": 320, "height": 240 }
            }
        }),
    ];

    let mut payload = String::new();
    for msg in &messages {
        payload.push_str(&serde_json::to_string(msg)?);
        payload.push('\n');
    }

    let mut child = Command::new(cli_bin())
        .args(["mcp", "--lib", &tmp.path().to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(payload.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    assert!(
        output.status.success(),
        "mcp server failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr from mcp server: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout_str = String::from_utf8(output.stdout)?;
    let responses: Vec<Value> = stdout_str
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    // 7 messages minus 1 notification = 6 responses.
    assert_eq!(responses.len(), 6);

    assert_eq!(responses[0]["id"], json!(1));
    assert_eq!(
        responses[0]["result"]["protocolVersion"],
        json!("2025-03-26")
    );

    let tools = responses[1]["result"]["tools"]
        .as_array()
        .ok_or("missing tools array")?;
    for expected in ["sch_wire_add", "edit_batch", "view_render", "netlist_spice"] {
        let entry = tools
            .iter()
            .find(|t| t["name"] == json!(expected))
            .ok_or_else(|| format!("missing tool `{expected}`"))?;
        assert!(entry["inputSchema"].is_object());
    }

    assert_eq!(responses[2]["id"], json!(3));
    assert_eq!(responses[2]["result"]["isError"], json!(false));

    assert_eq!(responses[3]["id"], json!(4));
    let nets_text = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .ok_or("missing net_list text")?;
    let nets_val: Value = serde_json::from_str(nets_text)?;
    assert_eq!(nets_val["has_shorts"], json!(false));
    let net_names: Vec<&str> = nets_val["nets"]
        .as_array()
        .ok_or("missing nets")?
        .iter()
        .filter_map(|n| n["name"].as_str())
        .collect();
    for expected_net in ["VIN", "VOUT", "0"] {
        assert!(
            net_names.contains(&expected_net),
            "missing net `{expected_net}` in {net_names:?}"
        );
    }

    assert_eq!(responses[4]["id"], json!(5));
    let spice_text = responses[4]["result"]["content"][0]["text"]
        .as_str()
        .ok_or("missing netlist_spice text")?;
    let spice_val: Value = serde_json::from_str(spice_text)?;
    let spice = spice_val["spice"].as_str().ok_or("missing spice string")?;
    assert!(
        spice.contains("R1 VOUT VIN 10k m=1") || spice.contains("R1 VIN VOUT 10k m=1"),
        "unexpected spice:\n{spice}"
    );
    assert!(
        spice.contains("C1 VOUT 0 1n m=1"),
        "unexpected spice:\n{spice}"
    );

    assert_eq!(responses[5]["id"], json!(6));
    assert_eq!(responses[5]["result"]["content"][0]["type"], json!("image"));
    assert_eq!(
        responses[5]["result"]["content"][0]["mimeType"],
        json!("image/png")
    );
    let b64 = responses[5]["result"]["content"][0]["data"]
        .as_str()
        .ok_or("missing base64 image data")?;
    let png_bytes = base64::decode(b64)?;
    assert!(png_bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
    Ok(())
}
