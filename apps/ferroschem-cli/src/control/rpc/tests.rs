// SPDX-License-Identifier: GPL-3.0-or-later
use std::io::Cursor;

use super::*;

#[test]
fn parses_rpc_flags_and_rejects_conflicting_inputs() -> Result<(), String> {
    let parsed = parse_rpc_args(&[
        "--new".into(),
        "--name".into(),
        "demo.fsch".into(),
        "--lib".into(),
        "/tmp/libs".into(),
        "--no-rcfile".into(),
    ])?;
    assert!(parsed.open_file.is_none());
    assert_eq!(parsed.doc_name.as_deref(), Some("demo.fsch"));
    assert_eq!(parsed.lib_dirs, vec![PathBuf::from("/tmp/libs")]);
    assert!(parsed.no_rcfile);

    assert!(parse_rpc_args(&["--new".into(), "--open".into(), "a.sch".into()]).is_err());
    assert!(parse_rpc_args(&["unexpected".into()]).is_err());
    Ok(())
}

#[test]
fn serve_rpc_io_keeps_state_handles_errors_and_shuts_down() -> Result<(), String> {
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"execute","params":{"id":"sch.wire.add","params":{"a":[0,0],"b":[40,0],"lab":"VIN"}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"execute","params":{"id":"sch.wire.count","params":{}}}"#,
        r#"{"bad": json"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"unknown"}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"shutdown"}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"ping"}"#,
    ]
    .join("\n");

    let mut session = Session::new();
    let mut loaded = BTreeSet::new();
    let mut out = Vec::new();
    serve_rpc_io(
        &mut session,
        &AssetSearch::default(),
        &mut loaded,
        Cursor::new(requests.as_bytes()),
        &mut out,
        MAX_RPC_LINE_BYTES,
    )?;

    let text = String::from_utf8(out).map_err(|e| e.to_string())?;
    let responses: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;

    // Shutdown stopped before processing id=6.
    assert_eq!(responses.len(), 6);
    assert_eq!(responses[0]["id"], json!(1));
    assert_eq!(responses[0]["result"]["ok"], json!(true));
    assert_eq!(responses[2]["id"], json!(3));
    assert_eq!(responses[2]["result"], json!(1));
    assert_eq!(responses[3]["error"]["code"], json!(ERR_PARSE));
    assert_eq!(responses[4]["error"]["code"], json!(ERR_METHOD_NOT_FOUND));
    assert_eq!(responses[5]["id"], json!(5));
    assert_eq!(responses[5]["result"]["ok"], json!(true));
    Ok(())
}
