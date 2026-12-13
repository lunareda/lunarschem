// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli netlist` subcommand and reusable SPICE netlist helper.

use ferroschem_files::AssetSearch;
use std::collections::BTreeSet;
use std::path::PathBuf;

use ferroschem_engine::{ConnectivityDiagnostic, Session, describe_connectivity};
use serde_json::{Value, json};

use crate::assets::{
    autoload_hierarchy_for_netlist, open_session_from_file_with_project, write_file_with_dirs,
};
use crate::print_usage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NetlistFormat {
    #[default]
    Spice,
    Verilog,
    Vhdl,
}

pub(crate) struct SpiceExportOpts {
    pub(crate) format: NetlistFormat,
    pub(crate) top_is_subckt: bool,
    pub(crate) uppercase_subckt: bool,
    pub(crate) hierarchical: bool,
    pub(crate) spiceprefix: bool,
    pub(crate) strict_scripts: bool,
    pub(crate) lvs_netlist: bool,
    pub(crate) lvs_ignore: bool,
    pub(crate) simulator: Option<String>,
    pub(crate) verilog_2001: bool,
    pub(crate) bitblast: bool,
    pub(crate) split_files: bool,
}

impl Default for SpiceExportOpts {
    fn default() -> Self {
        Self {
            format: NetlistFormat::Spice,
            top_is_subckt: false,
            uppercase_subckt: false,
            hierarchical: true,
            spiceprefix: true,
            strict_scripts: false,
            lvs_netlist: false,
            lvs_ignore: false,
            simulator: None,
            verilog_2001: true,
            bitblast: false,
            split_files: false,
        }
    }
}

pub(crate) struct NetlistCliArgs {
    pub(crate) input: PathBuf,
    pub(crate) output: Option<PathBuf>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) rcfile: Option<PathBuf>,
    pub(crate) project: Option<PathBuf>,
    pub(crate) no_rcfile: bool,
    pub(crate) opts: SpiceExportOpts,
    pub(crate) json_output: bool,
}

pub(crate) fn parse_netlist_args(args: &[String]) -> Result<NetlistCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut rcfile: Option<PathBuf> = None;
    let mut project: Option<PathBuf> = None;
    let mut no_rcfile = false;
    let mut opts = SpiceExportOpts::default();
    let mut explicit_format: Option<NetlistFormat> = None;
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "-o" | "--output" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `-o/--output`".to_owned())?;
                output = Some(PathBuf::from(val));
            }
            "--lib" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing directory after `--lib`".to_owned())?;
                lib_dirs.push(PathBuf::from(val));
            }
            "--descend" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing instance name after `--descend`".to_owned())?;
                descend_path.push(val.clone());
            }
            "--rcfile" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `--rcfile`".to_owned())?;
                rcfile = Some(PathBuf::from(val));
            }
            "--project" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `--project`".to_owned())?;
                project = Some(PathBuf::from(val));
            }
            "--no-rcfile" => no_rcfile = true,
            "--format" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing format after `--format`".to_owned())?;
                explicit_format = Some(match val.to_ascii_lowercase().as_str() {
                    "spice" => NetlistFormat::Spice,
                    "verilog" => NetlistFormat::Verilog,
                    "vhdl" => NetlistFormat::Vhdl,
                    other => {
                        return Err(format!(
                            "unknown netlist format `{other}` (expected `spice`, `verilog`, or `vhdl`)"
                        ));
                    }
                });
            }
            "--verilog-1995" => opts.verilog_2001 = false,
            "--verilog-2001" => opts.verilog_2001 = true,
            "--bitblast" => opts.bitblast = true,
            "--split-files" => opts.split_files = true,
            "--strict" => opts.strict_scripts = true,
            "--top-is-subckt" => opts.top_is_subckt = true,
            "--uppercase-subckt" => opts.uppercase_subckt = true,
            "--flat" => opts.hierarchical = false,
            "--no-spiceprefix" => opts.spiceprefix = false,
            "--lvs-netlist" => opts.lvs_netlist = true,
            "--lvs-ignore" => opts.lvs_ignore = true,
            "--simulator" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing simulator name after `--simulator`".to_owned())?;
                if val.trim().is_empty() {
                    return Err("`--simulator` must not be empty".to_owned());
                }
                opts.simulator = Some(val.trim().to_owned());
            }
            "--json" => json_output = true,
            "--help" | "-h" => {
                print_usage();
                return Err("help requested".to_owned());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            positional => {
                if input.is_none() {
                    input = Some(PathBuf::from(positional));
                } else {
                    return Err(format!("unexpected positional argument `{positional}`"));
                }
            }
        }
        i += 1;
    }

    let input = input.ok_or_else(|| "missing <input> file path".to_owned())?;
    opts.format = explicit_format.unwrap_or_else(|| {
        if let Some(out) = output.as_ref()
            && let Some(ext) = out.extension().and_then(|e| e.to_str())
        {
            match ext.to_ascii_lowercase().as_str() {
                "v" | "sv" => return NetlistFormat::Verilog,
                "vhdl" | "vhd" => return NetlistFormat::Vhdl,
                _ => {}
            }
        }
        NetlistFormat::Spice
    });
    Ok(NetlistCliArgs {
        input,
        output,
        lib_dirs,
        descend_path,
        rcfile,
        project,
        no_rcfile,
        opts,
        json_output,
    })
}

pub(crate) fn netlist_session(
    session: &mut Session,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
    opts: &SpiceExportOpts,
) -> Result<Value, String> {
    if opts.hierarchical || opts.format == NetlistFormat::Spice {
        autoload_hierarchy_for_netlist(session, search_dirs, loaded_files)?;
    }

    match opts.format {
        NetlistFormat::Spice => {
            let mut params = json!({
                "top_is_subckt": opts.top_is_subckt,
                "uppercase_subckt": opts.uppercase_subckt,
                "hierarchical": opts.hierarchical,
                "spiceprefix": opts.spiceprefix,
                "strict_scripts": opts.strict_scripts,
                "lvs_netlist": opts.lvs_netlist,
                "lvs_ignore": opts.lvs_ignore,
            });
            if let Some(sim) = &opts.simulator
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("simulator".to_owned(), Value::String(sim.clone()));
            }
            session
                .execute("netlist.spice", &params)
                .map_err(|e| e.to_string())
        }
        NetlistFormat::Verilog => session
            .execute(
                "netlist.verilog",
                &json!({
                    "hierarchical": opts.hierarchical,
                    "verilog_2001": opts.verilog_2001,
                    "bitblast": opts.bitblast,
                    "split_files": opts.split_files,
                    "strict_scripts": opts.strict_scripts,
                    "lvs_ignore": opts.lvs_ignore,
                }),
            )
            .map_err(|e| e.to_string()),
        NetlistFormat::Vhdl => session
            .execute(
                "netlist.vhdl",
                &json!({
                    "hierarchical": opts.hierarchical,
                    "split_files": opts.split_files,
                    "strict_scripts": opts.strict_scripts,
                    "lvs_ignore": opts.lvs_ignore,
                }),
            )
            .map_err(|e| e.to_string()),
    }
}

fn validate_split_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err(format!("unsafe split output filename `{name}`"));
    }
    Ok(())
}

/// Most warnings printed for one netlist.
const MAX_WARNINGS: usize = 50;

/// A part that was left out or a pin order that is not known must not go unnoticed.
fn print_warnings(result: &Value) {
    let Some(list) = result.get("diagnostics").and_then(Value::as_array) else {
        return;
    };
    for item in list.iter().take(MAX_WARNINGS) {
        let text = serde_json::from_value::<ConnectivityDiagnostic>(item.clone())
            .map_or_else(|_| item.to_string(), |d| describe_connectivity(&d));
        eprintln!("warning: {text}");
    }
    if list.len() > MAX_WARNINGS {
        eprintln!("warning: and {} more", list.len() - MAX_WARNINGS);
    }
}

pub(crate) fn run_netlist(args: &[String]) -> Result<(), String> {
    let parsed = parse_netlist_args(args)?;
    let (mut session, search_dirs, mut loaded_files) = open_session_from_file_with_project(
        &parsed.input,
        &parsed.lib_dirs,
        &parsed.descend_path,
        parsed.rcfile.as_deref(),
        parsed.project.as_deref(),
        parsed.no_rcfile,
    )?;

    let result = netlist_session(&mut session, &search_dirs, &mut loaded_files, &parsed.opts)?;

    if !parsed.json_output {
        print_warnings(&result);
    }

    if parsed.opts.split_files
        && matches!(
            parsed.opts.format,
            NetlistFormat::Verilog | NetlistFormat::Vhdl
        )
        && !parsed.json_output
        && let Some(out_dir) = &parsed.output
    {
        let files = result
            .get("files")
            .and_then(Value::as_object)
            .ok_or_else(|| "missing `files` in split HDL netlist output".to_owned())?;
        for (filename, content_val) in files {
            validate_split_filename(filename)?;
            let content = content_val
                .as_str()
                .ok_or_else(|| format!("non-string content for split file `{filename}`"))?;
            write_file_with_dirs(&out_dir.join(filename), content.as_bytes())?;
        }
        println!(
            "netlisted {} -> {} ({} files)",
            parsed.input.display(),
            out_dir.display(),
            files.len()
        );
        return Ok(());
    }

    let text_field = match parsed.opts.format {
        NetlistFormat::Spice => "spice",
        NetlistFormat::Verilog => "verilog",
        NetlistFormat::Vhdl => "vhdl",
    };

    let output_text = if parsed.json_output {
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
    } else {
        result
            .get(text_field)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("missing `{text_field}` in netlist output"))?
            .to_owned()
    };

    if let Some(out_path) = &parsed.output {
        write_file_with_dirs(out_path, output_text.as_bytes())?;
        println!(
            "netlisted {} -> {}",
            parsed.input.display(),
            out_path.display()
        );
    } else {
        print!("{output_text}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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

        let v_explicit =
            parse_netlist_args(&["top.sch".into(), "--format".into(), "verilog".into()])?;
        assert_eq!(v_explicit.opts.format, NetlistFormat::Verilog);
        assert!(v_explicit.opts.verilog_2001);

        let vhdl_inferred =
            parse_netlist_args(&["top.sch".into(), "-o".into(), "top.vhdl".into()])?;
        assert_eq!(vhdl_inferred.opts.format, NetlistFormat::Vhdl);
        let vhdl_explicit =
            parse_netlist_args(&["top.sch".into(), "--format".into(), "vhdl".into()])?;
        assert_eq!(vhdl_explicit.opts.format, NetlistFormat::Vhdl);

        assert!(validate_split_filename("top.v").is_ok());
        assert!(validate_split_filename("../evil.v").is_err());
        assert!(validate_split_filename("dir/evil.v").is_err());
        assert!(
            parse_netlist_args(&["--format".into(), "bogus".into(), "top.sch".into()]).is_err()
        );
        assert!(parse_netlist_args(&["--unknown".into()]).is_err());
        assert!(parse_netlist_args(&[]).is_err());
        Ok(())
    }
}
