// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_erc_cli_flags() -> Result<(), String> {
    let args = vec![
        "top.fsch".into(),
        "--lib".into(),
        "syms".into(),
        "--hierarchy".into(),
        "--check-grid".into(),
        "10".into(),
        "--strict".into(),
        "--json".into(),
    ];
    let parsed = parse_erc_args(&args)?;
    assert_eq!(parsed.input, PathBuf::from("top.fsch"));
    assert!(parsed.hierarchy);
    assert_eq!(parsed.check_grid, Some(10.0));
    assert!(parsed.strict);
    assert!(parsed.json_output);

    assert!(parse_erc_args(&["top.fsch".into(), "--check-grid".into(), "0".into()]).is_err());
    assert!(parse_erc_args(&[]).is_err());
    Ok(())
}
