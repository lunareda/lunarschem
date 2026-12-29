// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli check` reads the workspace and reports mistakes, with a non-zero exit
//! when there are errors. `lunarschem-cli doctor` looks at this machine instead: which tools
//! are found, their versions, and whether mixed analog and digital runs can work.
//! `lunarschem-cli tools` lists the tool paths in use and where each came from.

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;

use lunarschem_engine::tools_status;
use lunarschem_hdl::HdlBackend;
use lunarschem_hdl::native::{GhdlBackend, IcarusBackend, VerilatorBackend};
use lunarschem_script::LoadedWorkspace;
use serde_json::{Value, json};

use super::{open, print_issues, print_json};
use crate::flags::Flags;

pub(crate) fn run_check(args: &[String]) -> Result<ExitCode, String> {
    let flags = Flags::parse(args, &[], &["json"])?;
    let report = match open() {
        Ok((session, loaded)) => {
            let mut report = session.workspace_check();
            let extra = file_issues(&loaded);
            if let Some(list) = report["issues"].as_array_mut() {
                list.extend(extra);
            }
            recount(&mut report);
            report["workspace"] = json!(loaded.root);
            report
        }
        Err(message) => json!({
            "ok": false, "errors": 1, "warnings": 0,
            "issues": [{ "severity": "error", "file": "", "line": null, "message": message, "hint": null }],
        }),
    };
    if flags.has("json") {
        print_json(&report)?;
    } else {
        print_issues(&report["issues"]);
        let errors = report["errors"].as_u64().unwrap_or(0);
        let warnings = report["warnings"].as_u64().unwrap_or(0);
        if errors == 0 {
            println!("workspace is fine ({warnings} warning{})", plural(warnings));
        } else {
            eprintln!(
                "{errors} error{}, {warnings} warning{}",
                plural(errors),
                plural(warnings)
            );
        }
    }
    Ok(if report["ok"] == true {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

const fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn recount(report: &mut Value) {
    let issues = report["issues"].as_array().cloned().unwrap_or_default();
    let errors = issues.iter().filter(|i| i["severity"] == "error").count();
    report["errors"] = json!(errors);
    report["warnings"] = json!(issues.len() - errors);
    report["ok"] = json!(errors == 0);
}

/// Files the workspace names that are not there: testbenches, library folders, members.
fn file_issues(ws: &LoadedWorkspace) -> Vec<Value> {
    let root = Path::new(&ws.root);
    let file = ws
        .files
        .shared
        .as_ref()
        .map(|(p, _)| p.clone())
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut issue = |message: String, hint: &str| {
        out.push(json!({ "severity": "error", "file": file, "line": null, "message": message, "hint": hint }));
    };
    for (name, tb) in &ws.merged.testbenches {
        if !tb.file.is_empty() && !root.join(&tb.file).is_file() {
            issue(
                format!("testbench `{name}`: {} does not exist", tb.file),
                "the path is relative to the workspace folder",
            );
        }
    }
    for dir in &ws.merged.libraries.search_paths {
        let expanded =
            lunarschem_toolpaths::expand_path(dir, Some(root), &|v| std::env::var(v).ok());
        if let Ok(path) = expanded
            && !path.is_dir()
        {
            issue(
                format!("library folder {dir} does not exist"),
                "create it, or remove it from libraries.search_paths",
            );
        }
    }
    for member in ws.member_dirs() {
        if !Path::new(&member).is_dir() {
            issue(
                format!("member folder {member} does not exist"),
                "create it, or remove it from workspace.members",
            );
        }
    }
    out
}

pub(crate) fn run_tools(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &[], &["json", "versions"])?;
    let _ = open();
    let status = tools_status(flags.has("versions"));
    if flags.has("json") {
        return print_json(&status);
    }
    for row in status["tools"].as_array().into_iter().flatten() {
        let mark = if row["found"] == true {
            "found  "
        } else {
            "missing"
        };
        let version = row["version"]
            .as_str()
            .map(|v| format!("  ({v})"))
            .unwrap_or_default();
        println!(
            "{mark}  {:<16} {}{}{version}",
            row["tool"].as_str().unwrap_or(""),
            path_or_dash(row),
            source_suffix(row),
        );
    }
    Ok(())
}

pub(crate) fn run_doctor(args: &[String]) -> Result<ExitCode, String> {
    let flags = Flags::parse(args, &[], &["json", "fix", "yes"])?;
    let workspace = open();
    let status = tools_status(true);
    let digital = digital_report();
    let mut problems: Vec<String> = Vec::new();
    let tool_row = |key: &str| {
        status["tools"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["tool"] == key).cloned())
            .unwrap_or_default()
    };
    if tool_row("ngspice")["found"] != true {
        problems.push("ngspice was not found: analog simulation cannot run".to_owned());
    }
    if let Some(bridge) = digital.iter().find(|d| d["simulator"] == "icarus")
        && bridge["found"] == true
        && bridge["mixed"].is_string()
    {
        problems.push(format!(
            "Icarus blocks cannot run inside analog simulations: {}",
            bridge["mixed"].as_str().unwrap_or("")
        ));
    }
    let ws_report = workspace.as_ref().ok().map(|(s, _)| s.workspace_check());
    if let Some(report) = &ws_report
        && report["ok"] != true
    {
        problems.push(format!(
            "the workspace has {} error(s); run `lunarschem-cli check`",
            report["errors"]
        ));
    }
    let report = json!({
        "tools": status["tools"],
        "digital": digital,
        "workspace": workspace.as_ref().ok().map(|(_, w)| w.root.clone()),
        "search_folders": lunarschem_toolpaths::extra_dirs(),
        "problems": problems,
    });
    if flags.has("json") {
        print_json(&report)?;
    } else {
        print_doctor(&report);
    }
    if flags.has("fix") {
        if let Ok((_, ws)) = &workspace {
            fix_workspace(ws, flags.has("yes"))?;
        }
        if problems.iter().any(|p| p.starts_with("Icarus")) {
            println!();
            println!("{BRIDGE_STEPS}");
        }
    }
    Ok(if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// `  [where it came from]`, or nothing when the tool has no path (issue #10).
fn source_suffix(row: &Value) -> String {
    row["source"]
        .as_str()
        .map(|s| format!("  [{s}]"))
        .unwrap_or_default()
}

fn path_or_dash(row: &Value) -> &str {
    row["path"]
        .as_str()
        .filter(|p| !p.is_empty())
        .unwrap_or("-")
}

/// Whether each digital simulator is found, and whether it can run inside ngspice.
fn digital_report() -> Vec<Value> {
    let backends: [Box<dyn HdlBackend>; 3] = [
        Box::new(IcarusBackend::default()),
        Box::new(VerilatorBackend::default()),
        Box::new(GhdlBackend::default()),
    ];
    backends
        .iter()
        .map(|b| {
            let version = b.version();
            let mixed = match (&version, b.cosim_support()) {
                (Err(_), _) => Value::Null,
                (Ok(_), Ok(_)) => json!(true),
                (Ok(_), Err(e)) => json!(e.to_string()),
            };
            json!({
                "simulator": b.simulator().id(),
                "found": version.is_ok(),
                "problem": version.as_ref().err().map(ToString::to_string)
                    .filter(|why| lunarschem_hdl::missing_tool(why).is_none()),
                "version": version.ok(),
                "mixed": mixed,
            })
        })
        .collect()
}

/// The word before a tool: `check` when the program is there and the simulator cannot use it. The
/// simulator decides that, so a tool that it accepts is always `ok`.
fn tool_mark(row: &Value, digital: &Value) -> &'static str {
    if row["found"] != true {
        return "missing";
    }
    let refused = digital.as_array().into_iter().flatten().any(|d| {
        let program = match d["simulator"].as_str() {
            Some("icarus") => Some("iverilog"),
            other => other,
        };
        program == row["tool"].as_str() && d["problem"].is_string()
    });
    if refused { "check  " } else { "ok     " }
}

/// What `doctor` says of one digital simulator.
fn digital_line(d: &Value) -> String {
    match (&d["found"], &d["problem"], &d["mixed"]) {
        (Value::Bool(false), Value::String(why), _) => format!("found, but cannot be used: {why}"),
        (Value::Bool(false), _, _) => "not found".to_owned(),
        (_, _, Value::Bool(true)) => "found, runs inside analog simulations".to_owned(),
        (_, _, Value::String(why)) => format!("found, but not inside analog simulations: {why}"),
        _ => "found".to_owned(),
    }
}

fn print_doctor(report: &Value) {
    println!("tools:");
    for row in report["tools"].as_array().into_iter().flatten() {
        let mark = tool_mark(row, &report["digital"]);
        let version = row["version"]
            .as_str()
            .map(|v| format!("  {v}"))
            .unwrap_or_default();
        println!(
            "  {mark} {:<16} {}{}{version}",
            row["tool"].as_str().unwrap_or(""),
            path_or_dash(row),
            source_suffix(row),
        );
    }
    println!("digital simulators:");
    for d in report["digital"].as_array().into_iter().flatten() {
        let name = d["simulator"].as_str().unwrap_or("");
        println!("  {name:<10} {}", digital_line(d));
    }
    match report["workspace"].as_str() {
        Some(root) => println!("workspace: {root}"),
        None => println!("workspace: none here"),
    }
    let problems = report["problems"].as_array().cloned().unwrap_or_default();
    if problems.is_empty() {
        println!("no problems found");
    } else {
        println!("problems:");
        for p in problems {
            println!("  - {}", p.as_str().unwrap_or(""));
        }
        println!("`lunarschem-cli doctor --fix` offers the fixes it can make");
    }
}

/// Fix what is safe to fix in the workspace, asking first for each change.
fn fix_workspace(ws: &LoadedWorkspace, yes: bool) -> Result<(), String> {
    let root = Path::new(&ws.root);
    for dir in &ws.merged.libraries.search_paths {
        if let Ok(path) =
            lunarschem_toolpaths::expand_path(dir, Some(root), &|v| std::env::var(v).ok())
            && !path.is_dir()
            && path.starts_with(root)
            && ask(
                &format!("create the missing library folder {}?", path.display()),
                yes,
            )
        {
            std::fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("created {}", path.display());
        }
    }
    let ignore = root.join(".gitignore");
    let text = std::fs::read_to_string(&ignore).unwrap_or_default();
    let has_local = text
        .lines()
        .any(|l| l.trim().starts_with("lunarschem.local"));
    if root.join(".git").exists()
        && !has_local
        && ask(
            "keep lunarschem.local.* out of version control (.gitignore)?",
            yes,
        )
    {
        let mut text = text;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("lunarschem.local.toml\nlunarschem.local.yaml\nlunarschem.local.yml\n");
        std::fs::write(&ignore, text).map_err(|e| format!("{}: {e}", ignore.display()))?;
        println!("updated {}", ignore.display());
    }
    Ok(())
}

/// Ask a yes or no question on the terminal; `--yes` answers yes.
fn ask(question: &str, yes: bool) -> bool {
    if yes {
        return true;
    }
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line).is_ok();
    read && matches!(line.trim(), "y" | "Y" | "yes")
}

const BRIDGE_STEPS: &str = "Icarus blocks run inside ngspice with two libraries: ngspice's ivlng, which comes with \
LunarSchem, and Icarus's own libvvp, which most packages of Icarus leave out. Either of these is enough:\n\
  - install Verilator: LunarSchem then builds the blocks with it by itself\n\
  - build Icarus Verilog 13 or later from source, configured with --enable-libvvp\n\
An ngspice of your own needs 43 or later, built with --enable-xspice and with libvvp installed.\n\
Then run `lunarschem-cli doctor` again.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_says_the_same_of_a_simulator_in_both_lists() {
        let row = |tool: &str| json!({"tool": tool, "found": true, "version": "rev v5.054"});
        let refused = json!({"simulator": "verilator", "found": false, "problem": "no version"});
        let accepted =
            json!({"simulator": "icarus", "found": true, "problem": null, "mixed": true});
        let missing = json!({"simulator": "ghdl", "found": false, "problem": null});
        assert!(digital_line(&refused).ends_with("cannot be used: no version"));
        assert_eq!(digital_line(&missing), "not found");
        let digital = json!([refused, accepted, missing]);
        assert_eq!(tool_mark(&row("verilator"), &digital), "check  ");
        // Whatever the simulator accepts, and every other tool that is there, stays "ok".
        for tool in ["iverilog", "vvp", "ngspice", "openvaf", "yosys"] {
            assert_eq!(tool_mark(&row(tool), &digital), "ok     ", "{tool}");
        }
    }
}
