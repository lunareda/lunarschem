// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_exec_flags_and_rejects_ambiguous_inputs() -> Result<(), String> {
    let args = vec![
        "--new".into(),
        "--name".into(),
        "demo.fsch".into(),
        "--cmd".into(),
        "sch.wire.add".into(),
        r#"{"a":[0,0],"b":[20,0]}"#.into(),
        "--cmd".into(),
        "sch.wire.count".into(),
        "--batch".into(),
        "-".into(),
        "--json".into(),
    ];
    let parsed = parse_exec_args(&args)?;
    assert!(parsed.new_doc);
    assert_eq!(parsed.doc_name.as_deref(), Some("demo.fsch"));
    assert_eq!(parsed.planned.len(), 3);
    assert!(parsed.json_output);

    assert!(parse_exec_args(&["top.sch".into(), "--new".into()]).is_err());
    assert!(parse_exec_args(&["top.sch".into()]).is_err());
    assert!(parse_exec_args(&["--new".into()]).is_err());
    Ok(())
}

#[test]
fn runs_stdin_batch_in_process_and_rejects_oversized_input() -> Result<(), String> {
    let batch_json = r#"[
        { "id": "sch.wire.add", "params": { "a": [0, 0], "b": [40, 0], "lab": "VIN" } }
    ]"#;
    let args = vec![
        "--new".into(),
        "--batch".into(),
        "-".into(),
        "--batch-label".into(),
        "Add VIN wire".into(),
        "--json".into(),
    ];
    run_exec_with_stdin(&args, batch_json.as_bytes())?;

    let tiny = b"123456";
    let err = read_bounded_utf8(&tiny[..], 4);
    assert!(err.is_err());
    Ok(())
}
