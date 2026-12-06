// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli netlist` subcommand and reusable SPICE netlist helper.

use std::collections::BTreeSet;
use std::path::PathBuf;

use ferroschem_engine::Session;
use serde_json::{Value, json};

use crate::assets::{
    autoload_hierarchy_for_netlist, open_session_from_file_with_project, write_file_with_dirs,
};
use crate::print_usage;

pub(crate) struct SpiceExportOpts {
    pub(crate) top_is_subckt: bool,
    pub(crate) uppercase_subckt: bool,
    pub(crate) hierarchical: bool,
    pub(crate) spiceprefix: bool,
    pub(crate) strict_scripts: bool,
    pub(crate) lvs_netlist: bool,
    pub(crate) lvs_ignore: bool,
}

impl Default for SpiceExportOpts {
    fn default() -> Self {
        Self {
            top_is_subckt: false,
            uppercase_subckt: false,
            hierarchical: true,
            spiceprefix: true,
            strict_scripts: false,
            lvs_netlist: false,
            lvs_ignore: false,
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
            "--strict" => opts.strict_scripts = true,
            "--top-is-subckt" => opts.top_is_subckt = true,
            "--uppercase-subckt" => opts.uppercase_subckt = true,
            "--flat" => opts.hierarchical = false,
            "--no-spiceprefix" => opts.spiceprefix = false,
            "--lvs-netlist" => opts.lvs_netlist = true,
            "--lvs-ignore" => opts.lvs_ignore = true,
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
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
    opts: &SpiceExportOpts,
) -> Result<Value, String> {
    if opts.hierarchical {
        autoload_hierarchy_for_netlist(session, search_dirs, loaded_files)?;
    }

    session
        .execute(
            "netlist.spice",
            &json!({
                "top_is_subckt": opts.top_is_subckt,
                "uppercase_subckt": opts.uppercase_subckt,
                "hierarchical": opts.hierarchical,
                "spiceprefix": opts.spiceprefix,
                "strict_scripts": opts.strict_scripts,
                "lvs_netlist": opts.lvs_netlist,
                "lvs_ignore": opts.lvs_ignore,
            }),
        )
        .map_err(|e| e.to_string())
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

    let output_text = if parsed.json_output {
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
    } else {
        result
            .get("spice")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `spice` in netlist output".to_owned())?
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

        assert!(parse_netlist_args(&["--unknown".into()]).is_err());
        assert!(parse_netlist_args(&[]).is_err());
        Ok(())
    }
}
