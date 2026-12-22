// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for `ferroschem-cli rpc` and the `python/ferroschem/` SDK.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

#[test]
fn rpc_cli_maintains_session_recovers_from_parse_errors_and_shuts_down()
-> Result<(), Box<dyn std::error::Error>> {
    let bin = env!("CARGO_BIN_EXE_ferroschem-cli");
    let mut child = Command::new(bin)
        .args(["rpc", "--new", "--name", "rpc_test.fsch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdin = child.stdin.take().ok_or("missing rpc stdin")?;
    let stdout = child.stdout.take().ok_or("missing rpc stdout")?;
    let mut reader = BufReader::new(stdout);

    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"execute","params":{"id":"sch.instance.place","params":{"symbol":"fundamentals/res.fsym","pos":[0,0],"props":{"name":"R1","value":"1k"}}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"execute","params":{"id":"sch.wire.add","params":{"a":[0,-30],"b":[40,-30],"lab":"VIN"}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"execute","params":{"id":"sch.wire.add","params":{"a":[0,30],"b":[40,30],"lab":"0"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"execute","params":{"id":"netlist.spice","params":{}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"execute","params":{"id":"script.eval","params":{"lang":"lua","code":"return { n = #ferroschem.list_instances() }"}}}"#,
        r#"{"bad": json"#,
        r#"{"jsonrpc":"2.0","id":7,"method":"shutdown"}"#,
    ];

    let mut responses = Vec::new();
    for line in &requests {
        writeln!(stdin, "{line}")?;
        stdin.flush()?;
        let mut resp_line = String::new();
        let read = reader.read_line(&mut resp_line)?;
        assert!(read > 0, "unexpected EOF waiting for RPC response");
        responses.push(serde_json::from_str::<Value>(&resp_line)?);
    }
    drop(stdin);

    let status = child.wait()?;
    assert!(status.success(), "rpc process exited with {status}");

    assert_eq!(responses[0]["result"]["ok"], json!(true));
    assert_eq!(responses[1]["result"]["name"], json!("R1"));
    let spice = responses[4]["result"]["spice"]
        .as_str()
        .ok_or("missing spice netlist")?;
    assert!(spice.contains("R1 VIN 0 1k"), "spice:\n{spice}");
    // R1 plus the net label part each `lab` places (VIN, 0).
    assert_eq!(responses[5]["result"]["result"]["n"], json!(3));
    assert_eq!(responses[6]["error"]["code"], json!(-32700));
    assert_eq!(responses[7]["result"]["ok"], json!(true));
    Ok(())
}

#[test]
fn python_sdk_unittest_suite_passes_against_cli_binary() -> Result<(), Box<dyn std::error::Error>> {
    let python_bin = std::env::var("FERROSCHEM_PYTHON_BIN").unwrap_or_else(|_| "python3".into());
    let Ok(check) = Command::new(&python_bin).arg("--version").output() else {
        return Ok(());
    };
    if !check.status.success() {
        return Ok(());
    }

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let python_root = manifest_dir.join("../../python");
    let tests_dir = python_root.join("ferroschem/tests");
    let cli_bin = env!("CARGO_BIN_EXE_ferroschem-cli");

    let out = Command::new(&python_bin)
        .args(["-m", "unittest", "discover", "-s"])
        .arg(&tests_dir)
        .arg("-v")
        .env("PYTHONPATH", &python_root)
        .env("FERROSCHEM_CLI", cli_bin)
        .output()?;

    assert!(
        out.status.success(),
        "python SDK tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    Ok(())
}
