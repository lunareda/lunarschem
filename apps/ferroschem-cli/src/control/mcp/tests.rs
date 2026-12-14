// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_mcp_cli_flags() -> Result<(), String> {
    let parsed = parse_mcp_args(&[
        "--open".into(),
        "top.sch".into(),
        "--lib".into(),
        "devices".into(),
        "--descend".into(),
        "x1".into(),
    ])?;
    assert_eq!(parsed.open, Some(PathBuf::from("top.sch")));
    assert_eq!(parsed.lib_dirs, vec![PathBuf::from("devices")]);
    assert_eq!(parsed.descend_path, vec!["x1".to_owned()]);
    assert!(!parsed.connect);

    let connected = parse_mcp_args(&["--connect-session".into(), "/tmp/session.json".into()])?;
    assert!(!connected.assistant);
    let for_assistant = parse_mcp_args(&["--connect".into(), "--assistant".into()])?;
    assert!(for_assistant.connect && for_assistant.assistant);
    assert!(connected.connect);
    assert_eq!(
        connected.connect_session,
        Some(PathBuf::from("/tmp/session.json"))
    );

    assert!(parse_mcp_args(&["--connect".into(), "--open".into(), "a.sch".into()]).is_err());
    assert!(parse_mcp_args(&["--descend".into(), "x1".into()]).is_err());
    assert!(parse_mcp_args(&["--unknown".into()]).is_err());
    Ok(())
}
