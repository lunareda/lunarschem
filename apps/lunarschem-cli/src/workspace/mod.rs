// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace commands, modelled on a package manager's: `new`, `init`, `check`, `doctor`,
//! `config`, `list`, `test`, `clean`, `lock`, `watch`, `completions`, `tools`, `pdk use`
//! and `lib add`; and the global `--workspace` and `--tool` flags.

mod check;
mod config;
pub(crate) mod globals;
mod maint;
mod scaffold;
pub(crate) mod testbench;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lunarschem_engine::Session;
use lunarschem_script::{
    DEFAULT_DISCOVERY_MAX_DEPTH, LoadedWorkspace, NativeVfs, find_workspace_root,
};
use serde_json::Value;

/// The subcommands this module answers.
pub(crate) const COMMANDS: &[&str] = &[
    "new",
    "init",
    "check",
    "doctor",
    "config",
    "list",
    "test",
    "clean",
    "lock",
    "watch",
    "completions",
    "tools",
    "pdk",
];

/// Run workspace subcommand `cmd` with `args`.
pub(crate) fn run(cmd: &str, args: &[String]) -> ExitCode {
    let result = match cmd {
        "new" => scaffold::run_new(args).map(|()| ExitCode::SUCCESS),
        "init" => scaffold::run_init(args).map(|()| ExitCode::SUCCESS),
        "check" => check::run_check(args),
        "doctor" => check::run_doctor(args),
        "tools" => check::run_tools(args).map(|()| ExitCode::SUCCESS),
        "config" => config::run_config(args).map(|()| ExitCode::SUCCESS),
        "pdk" => config::run_pdk(args).map(|()| ExitCode::SUCCESS),
        "list" => testbench::run_list(args).map(|()| ExitCode::SUCCESS),
        "test" => testbench::run_test(args),
        "clean" => maint::run_clean(args).map(|()| ExitCode::SUCCESS),
        "lock" => maint::run_lock(args).map(|()| ExitCode::SUCCESS),
        "watch" => maint::run_watch(args),
        "completions" => maint::run_completions(args).map(|()| ExitCode::SUCCESS),
        other => Err(format!("unknown workspace command `{other}`")),
    };
    result.unwrap_or_else(|err| {
        eprintln!("error: {err}");
        ExitCode::FAILURE
    })
}

/// `lunarschem-cli lib add <dir>`: add a symbol library folder to the workspace.
pub(crate) fn run_lib_add(args: &[String]) -> Result<(), String> {
    config::run_lib_add(args)
}

/// The workspace folder: `--workspace`, else the nearest one above the current folder.
pub(crate) fn find_root() -> Result<PathBuf, String> {
    if let Some(dir) = globals::workspace_dir() {
        return lunarschem_files::real_path(dir).map_err(|e| format!("{}: {e}", dir.display()));
    }
    let cwd =
        std::env::current_dir().map_err(|e| format!("cannot read the current folder: {e}"))?;
    find_workspace_root(
        &cwd.to_string_lossy(),
        &NativeVfs,
        DEFAULT_DISCOVERY_MAX_DEPTH,
    )
    .map(PathBuf::from)
    .ok_or_else(|| {
        "no workspace here: no lunarschem.toml or lunarschem.yaml in this folder or above it \
             (start one with `lunarschem-cli init`)"
            .to_owned()
    })
}

/// Open the workspace for a command: the session with its settings and tool paths in
/// effect (a workspace run from the command line is trusted, like a build file), and the
/// loaded files.
pub(crate) fn open() -> Result<(Session, LoadedWorkspace), String> {
    let root = find_root()?;
    open_at(&root)
}

pub(crate) fn open_at(root: &Path) -> Result<(Session, LoadedWorkspace), String> {
    let mut session = Session::new();
    session.open_workspace(root).map_err(|e| e.to_string())?;
    session.trust_workspace_tools(true);
    let loaded = session
        .workspace()
        .cloned()
        .ok_or("the workspace did not open")?;
    Ok((session, loaded))
}

/// Print `issues` (from `workspace.check` or `workspace.info`) the way a compiler does.
pub(crate) fn print_issues(issues: &Value) {
    for issue in issues.as_array().into_iter().flatten() {
        let severity = issue["severity"].as_str().unwrap_or("error");
        let file = issue["file"].as_str().unwrap_or("");
        let at = match issue["line"].as_u64() {
            Some(line) => format!("{file}:{line}"),
            None => file.to_owned(),
        };
        let message = issue["message"].as_str().unwrap_or("");
        eprintln!("{severity}: {at}: {message}");
        if let Some(hint) = issue["hint"].as_str() {
            eprintln!("  fix: {hint}");
        }
    }
}

/// Print `value` as pretty JSON.
pub(crate) fn print_json(value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    println!("{text}");
    Ok(())
}
