// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::json;

#[test]
fn parses_connect_cli_flags_and_validates_combinations() -> Result<(), String> {
    let ping_args = parse_connect_args(&[
        "--session".into(),
        "/tmp/session.json".into(),
        "--ping".into(),
    ])?;
    assert!(ping_args.ping);
    assert_eq!(
        ping_args.session_file,
        Some(PathBuf::from("/tmp/session.json"))
    );

    let cmd_args = parse_connect_args(&[
        "--addr".into(),
        "127.0.0.1:12345".into(),
        "--token".into(),
        "abc".into(),
        "sch.wire.add".into(),
        r#"{"a":[0,0],"b":[10,0]}"#.into(),
    ])?;
    assert_eq!(cmd_args.command_id.as_deref(), Some("sch.wire.add"));
    assert_eq!(cmd_args.params, json!({ "a": [0, 0], "b": [10, 0] }));

    assert!(parse_connect_args(&["--addr".into(), "127.0.0.1:1".into(), "--ping".into()]).is_err());
    assert!(parse_connect_args(&["--ping".into(), "sch.wire.count".into()]).is_err());
    assert!(parse_connect_args(&[]).is_err());
    Ok(())
}
