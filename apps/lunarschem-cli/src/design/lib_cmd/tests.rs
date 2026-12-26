// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_lib_cli_flags() -> Result<(), String> {
    let list = parse_lib_args(&[
        "list".into(),
        "--category".into(),
        "passives".into(),
        "--json".into(),
    ])?;
    assert_eq!(list.subcommand, LibSubcommand::List);
    assert_eq!(list.category.as_deref(), Some("passives"));
    assert!(list.json_out);

    let inspect = parse_lib_args(&[
        "inspect".into(),
        "devices/res.sym".into(),
        "--png".into(),
        "out.png".into(),
    ])?;
    assert_eq!(
        inspect.subcommand,
        LibSubcommand::Inspect {
            id: "devices/res.sym".into()
        }
    );
    assert_eq!(inspect.png_out, Some(PathBuf::from("out.png")));
    Ok(())
}
