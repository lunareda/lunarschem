// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_make_symbol_cli_flags_and_infers_formats() -> Result<(), String> {
    let args = [
        "amp.fsch".to_owned(),
        "-o".to_owned(),
        "out/amp.sym".to_owned(),
        "--layout".to_owned(),
        "power-tb".to_owned(),
        "--width".to_owned(),
        "180".to_owned(),
        "--spacing".to_owned(),
        "30".to_owned(),
        "--no-preserve-props".to_owned(),
        "--json".to_owned(),
    ];
    let parsed = parse_make_symbol_args(&args)?;
    assert_eq!(parsed.format, "xschem");
    assert_eq!(parsed.layout, "power_tb");
    assert_eq!(parsed.width, Some(180.0));
    assert_eq!(parsed.spacing, Some(30.0));
    assert!(!parsed.preserve_existing_props);
    assert!(parsed.json_output);
    Ok(())
}

#[test]
fn rejects_invalid_make_symbol_flags() {
    assert!(parse_make_symbol_args(&[]).is_err());
    assert!(parse_make_symbol_args(&["a.sch".into(), "--layout".into(), "bogus".into()]).is_err());
    assert!(parse_make_symbol_args(&["a.sch".into(), "--width".into(), "10".into()]).is_err());
}
