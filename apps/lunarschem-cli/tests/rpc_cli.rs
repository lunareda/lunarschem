// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for `lunarschem-cli rpc` and the `python/lunarschem/` SDK.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

#[test]
fn rpc_cli_maintains_session_recovers_from_parse_errors_and_shuts_down()
-> Result<(), Box<dyn std::error::Error>> {
    let bin = env!("CARGO_BIN_EXE_lunarschem-cli");
    let mut child = Command::new(bin)
        .args(["rpc", "--new", "--name", "rpc_test.lsch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdin = child.stdin.take().ok_or("missing rpc stdin")?;
    let stdout = child.stdout.take().ok_or("missing rpc stdout")?;
    let mut reader = BufReader::new(stdout);

    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"execute","params":{"id":"sch.instance.place","params":{"symbol":"fundamentals/res.lsym","pos":[0,0],"props":{"name":"R1","value":"1k"}}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"execute","params":{"id":"sch.wire.add","params":{"a":[0,-30],"b":[40,-30],"lab":"VIN"}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"execute","params":{"id":"sch.wire.add","params":{"a":[0,30],"b":[40,30],"lab":"0"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"execute","params":{"id":"netlist.spice","params":{}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"execute","params":{"id":"script.eval","params":{"lang":"lua","code":"return { n = #lunarschem.list_instances() }"}}}"#,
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

/// The first command of a session that looks at the whole circuit has the sheets below it.
#[test]
fn a_layout_is_compared_with_the_sheets_below_the_open_one()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("lunarschem-rpc-below-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let resistor = |name: &str, x: i32| {
        format!(
            "(instance \"fundamentals/res.lsym\" (at {x} 0) (rot 0) (flip false) (prop \"name\" \"{name}\") (prop \"value\" \"1k\"))"
        )
    };
    std::fs::write(
        dir.join("two.lsch"),
        format!(
            "(lunarschem_sch (version 1) {} {})",
            resistor("R1", 0),
            resistor("R2", 100)
        ),
    )?;
    std::fs::write(
        dir.join("two.lsym"),
        "(lunarschem_sym (version 1) (prop \"type\" \"subcircuit\") (prop \"format\" \"@name @pinlist @symname\") (prop \"template\" \"name=X1\"))",
    )?;
    let top = dir.join("top.lsch");
    std::fs::write(
        &top,
        "(lunarschem_sch (version 1) (instance \"two.lsym\" (at 0 0) (rot 0) (flip false) (prop \"name\" \"X1\")))",
    )?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_lunarschem-cli"))
        .args(["rpc", "--open"])
        .arg(&top)
        .arg("--lib")
        .arg(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or("missing rpc stdin")?;
    for (id, params) in [
        (
            "layout.new",
            json!({ "name": "top", "cell": "top", "pdk": "sky130A" }),
        ),
        ("layout.probe", json!({})),
    ] {
        let request = json!({
            "jsonrpc": "2.0", "id": 1, "method": "execute",
            "params": { "id": id, "params": params }
        });
        writeln!(stdin, "{request}")?;
    }
    drop(stdin);
    let output = child.wait_with_output()?;
    std::fs::remove_dir_all(&dir)?;
    let text = String::from_utf8(output.stdout)?;
    let last: Value = serde_json::from_str(text.lines().last().ok_or("no answer")?)?;
    assert_eq!(last["result"]["devices"]["of"], json!(2), "{text}");
    Ok(())
}

#[test]
fn python_sdk_unittest_suite_passes_against_cli_binary() -> Result<(), Box<dyn std::error::Error>> {
    let python_bin = std::env::var("LUNARSCHEM_PYTHON_BIN").unwrap_or_else(|_| "python3".into());
    let Ok(check) = Command::new(&python_bin).arg("--version").output() else {
        return Ok(());
    };
    if !check.status.success() {
        return Ok(());
    }

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let python_root = manifest_dir.join("../../python");
    let tests_dir = python_root.join("lunarschem/tests");
    let cli_bin = env!("CARGO_BIN_EXE_lunarschem-cli");

    let out = Command::new(&python_bin)
        .args(["-m", "unittest", "discover", "-s"])
        .arg(&tests_dir)
        .arg("-v")
        .env("PYTHONPATH", &python_root)
        .env("LUNARSCHEM_CLI", cli_bin)
        .output()?;

    assert!(
        out.status.success(),
        "python SDK tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    Ok(())
}
