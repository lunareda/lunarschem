// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_render_cli_flags() -> Result<(), String> {
    let render_args = vec![
        "top.sch".into(),
        "-o".into(),
        "out.png".into(),
        "--lib".into(),
        "devices".into(),
        "--grid".into(),
    ];
    let r = parse_render_args(&render_args)?;
    assert_eq!(r.format, "png");
    assert!(r.grid);
    assert_eq!(r.lib_dirs, vec![PathBuf::from("devices")]);
    assert!(parse_render_args(&["--unknown".into()]).is_err());
    assert!(parse_render_args(&[]).is_err());
    Ok(())
}
