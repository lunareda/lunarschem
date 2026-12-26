// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_export_args_and_infers_format() -> Result<(), String> {
    let to_native = parse_export_args(&[
        "rc.sch".into(),
        "-o".into(),
        "rc.lsch".into(),
        "--json".into(),
    ])?;
    assert_eq!(to_native.format, "native");
    assert!(to_native.json_output);

    let to_xschem = parse_export_args(&["res.lsym".into(), "-o".into(), "res.sym".into()])?;
    assert_eq!(to_xschem.format, "xschem");

    let explicit = parse_export_args(&[
        "in.sch".into(),
        "-o".into(),
        "out.txt".into(),
        "--format".into(),
        "xschem".into(),
    ])?;
    assert_eq!(explicit.format, "xschem");

    assert!(
        parse_export_args(&[
            "in.sch".into(),
            "-o".into(),
            "out.sch".into(),
            "--format".into(),
            "spice".into(),
        ])
        .is_err()
    );
    assert!(parse_export_args(&["in.sch".into()]).is_err());
    Ok(())
}
