// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli erc` subcommand for headless Electrical Rule Checks.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::assets::{autoload_hierarchy_for_netlist, open_session_from_file_with_project};
use crate::print_usage;

pub(crate) struct ErcCliArgs {
    pub(crate) input: PathBuf,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) rcfile: Option<PathBuf>,
    pub(crate) project: Option<PathBuf>,
    pub(crate) no_rcfile: bool,
    pub(crate) hierarchy: bool,
    pub(crate) check_grid: Option<f64>,
    pub(crate) strict: bool,
    pub(crate) json_output: bool,
}

pub(crate) fn parse_erc_args(args: &[String]) -> Result<ErcCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut rcfile: Option<PathBuf> = None;
    let mut project: Option<PathBuf> = None;
    let mut no_rcfile = false;
    let mut hierarchy = false;
    let mut check_grid: Option<f64> = None;
    let mut strict = false;
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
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
            "--hierarchy" => hierarchy = true,
            "--check-grid" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing grid spacing after `--check-grid`".to_owned())?;
                let step = val
                    .parse::<f64>()
                    .map_err(|e| format!("invalid `--check-grid` value `{val}`: {e}"))?;
                if !step.is_finite() || step <= 0.0 {
                    return Err("`--check-grid` must be a positive finite number".to_owned());
                }
                check_grid = Some(step);
            }
            "--strict" => strict = true,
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
    Ok(ErcCliArgs {
        input,
        lib_dirs,
        descend_path,
        rcfile,
        project,
        no_rcfile,
        hierarchy,
        check_grid,
        strict,
        json_output,
    })
}

pub(crate) fn run_erc_cli(args: &[String]) -> Result<(), String> {
    let parsed = parse_erc_args(args)?;
    let (mut session, search_dirs, mut loaded_files) = open_session_from_file_with_project(
        &parsed.input,
        &parsed.lib_dirs,
        &parsed.descend_path,
        parsed.rcfile.as_deref(),
        parsed.project.as_deref(),
        parsed.no_rcfile,
    )?;

    if parsed.hierarchy {
        autoload_hierarchy_for_netlist(&mut session, &search_dirs, &mut loaded_files)?;
    }

    let mut params = json!({
        "hierarchy": parsed.hierarchy,
        "strict_drivers": parsed.strict,
    });
    if let Some(step) = parsed.check_grid
        && let Some(obj) = params.as_object_mut()
    {
        obj.insert("check_grid".to_owned(), json!(true));
        obj.insert("grid_spacing".to_owned(), json!(step));
    }

    let report = session
        .execute("erc.run", &params)
        .map_err(|e| e.to_string())?;

    let errors = report
        .get("error_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let warnings = report
        .get("warning_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let infos = report
        .get("info_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    if parsed.json_output {
        let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        println!("{text}");
    } else {
        let sheets = report
            .get("sheets_checked")
            .and_then(Value::as_u64)
            .unwrap_or(1);
        println!(
            "ERC {} ({sheets} sheet(s)): {errors} error(s), {warnings} warning(s), {infos} info(s)",
            parsed.input.display()
        );
        if let Some(issues) = report.get("issues").and_then(Value::as_array) {
            for issue in issues {
                let sev = issue
                    .get("severity")
                    .and_then(Value::as_str)
                    .unwrap_or("info");
                let rule = issue
                    .get("rule")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let sheet = issue.get("sheet").and_then(Value::as_str).unwrap_or("");
                let msg = issue.get("message").and_then(Value::as_str).unwrap_or("");
                println!("  [{sev}] {sheet} ({rule}): {msg}");
            }
        }
    }

    if errors > 0 || (parsed.strict && warnings > 0) {
        return Err(format!(
            "ERC failed with {errors} error(s) and {warnings} warning(s)"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
