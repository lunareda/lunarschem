// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_netlist_cli_flags() -> Result<(), String> {
    let net_args = vec![
        "cmos_inv.sch".into(),
        "--lib".into(),
        "devices".into(),
        "--top-is-subckt".into(),
        "--uppercase-subckt".into(),
        "--flat".into(),
        "--no-spiceprefix".into(),
        "--lvs-netlist".into(),
        "--lvs-ignore".into(),
        "--json".into(),
        "-o".into(),
        "cmos.spice".into(),
    ];
    let n = parse_netlist_args(&net_args)?;
    assert_eq!(n.input, PathBuf::from("cmos_inv.sch"));
    assert_eq!(n.output, Some(PathBuf::from("cmos.spice")));
    assert!(n.opts.top_is_subckt);
    assert!(n.opts.uppercase_subckt);
    assert!(!n.opts.hierarchical);
    assert!(!n.opts.spiceprefix);
    assert!(n.opts.lvs_netlist);
    assert!(n.opts.lvs_ignore);
    assert!(n.json_output);
    assert_eq!(n.opts.format, NetlistFormat::Spice);

    let v_args = vec![
        "top.sch".into(),
        "--verilog-2001".into(),
        "--bitblast".into(),
        "--split-files".into(),
        "-o".into(),
        "top.v".into(),
    ];
    let v = parse_netlist_args(&v_args)?;
    assert_eq!(v.opts.format, NetlistFormat::Verilog);
    assert!(v.opts.verilog_2001);
    assert!(v.opts.bitblast);
    assert!(v.opts.split_files);

    let v95 = parse_netlist_args(&[
        "top.sch".into(),
        "--format".into(),
        "verilog".into(),
        "--verilog-1995".into(),
    ])?;
    assert_eq!(v95.opts.format, NetlistFormat::Verilog);
    assert!(!v95.opts.verilog_2001);

    let v_explicit = parse_netlist_args(&["top.sch".into(), "--format".into(), "verilog".into()])?;
    assert_eq!(v_explicit.opts.format, NetlistFormat::Verilog);
    assert!(v_explicit.opts.verilog_2001);

    let vhdl_inferred = parse_netlist_args(&["top.sch".into(), "-o".into(), "top.vhdl".into()])?;
    assert_eq!(vhdl_inferred.opts.format, NetlistFormat::Vhdl);
    let vhdl_explicit = parse_netlist_args(&["top.sch".into(), "--format".into(), "vhdl".into()])?;
    assert_eq!(vhdl_explicit.opts.format, NetlistFormat::Vhdl);

    assert!(validate_split_filename("top.v").is_ok());
    assert!(validate_split_filename("../evil.v").is_err());
    assert!(validate_split_filename("dir/evil.v").is_err());
    assert!(parse_netlist_args(&["--format".into(), "bogus".into(), "top.sch".into()]).is_err());
    assert!(parse_netlist_args(&["--unknown".into()]).is_err());
    assert!(parse_netlist_args(&[]).is_err());
    Ok(())
}
