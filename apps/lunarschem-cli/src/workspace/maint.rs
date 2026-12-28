// SPDX-License-Identifier: GPL-3.0-or-later
//! Upkeep: `clean` removes generated output, `lock` records the tool versions a workspace
//! was checked with (and `lock --check` compares), `watch` runs `check` or `test` again
//! whenever a workspace file changes, and `completions` prints a shell completion script.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use lunarschem_engine::{Session, tools_status};
use lunarschem_script::LoadedWorkspace;
use lunarschem_script::folder::list_workspace_entries;
use lunarschem_script::workspace::LOCK_FILE_NAME;
use lunarschem_toolpaths::{Tool, probe_version};
use serde_json::Value;

use super::{COMMANDS, open};
use crate::flags::Flags;

pub(crate) fn run_clean(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &[], &["dry-run", "hdl-cache"])?;
    let (_, ws) = open()?;
    let root = PathBuf::from(&ws.root);
    let mut targets: Vec<PathBuf> = vec![root.join("simulation")];
    if let Some(dir) = &ws.merged.netlist.netlist_dir
        && let Ok(path) =
            lunarschem_toolpaths::expand_path(dir, Some(&root), &|v| std::env::var(v).ok())
    {
        targets.push(path);
    }
    if flags.has("hdl-cache") {
        targets.push(lunarschem_hdl::native::default_cache_dir());
    }
    let mut removed = 0usize;
    for target in targets {
        // Only generated folders inside the workspace, or the HDL cache when asked for.
        let inside = target.starts_with(&root) && target != root;
        let cache = flags.has("hdl-cache") && target == lunarschem_hdl::native::default_cache_dir();
        if !(inside || cache) || !target.is_dir() {
            continue;
        }
        if flags.has("dry-run") {
            println!("would remove {}", target.display());
        } else {
            std::fs::remove_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
            println!("removed {}", target.display());
        }
        removed += 1;
    }
    if removed == 0 {
        println!("nothing to clean");
    }
    Ok(())
}

pub(crate) fn run_lock(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &[], &["check"])?;
    let (_, ws) = open()?;
    let path = Path::new(&ws.root).join(LOCK_FILE_NAME);
    let text = lock_text(&ws.merged.pdk.name, &ws.merged.pdk.corner);
    if flags.has("check") {
        let old = std::fs::read_to_string(&path)
            .map_err(|_| format!("no {LOCK_FILE_NAME} yet; run `lunarschem-cli lock`"))?;
        let changes = diff_lines(&old, &text);
        if changes.is_empty() {
            println!("tools match {LOCK_FILE_NAME}");
            return Ok(());
        }
        for c in &changes {
            eprintln!("{c}");
        }
        return Err(format!(
            "{} difference(s) from {LOCK_FILE_NAME}",
            changes.len()
        ));
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("wrote {}", path.display());
    Ok(())
}

/// The lock file: each found tool's version, and the PDK. Paths are left out, since they
/// differ between machines; the versions are what must match.
fn lock_text(pdk: &Option<String>, corner: &Option<String>) -> String {
    let status = tools_status(true);
    let mut out = String::from(
        "# Written by `lunarschem-cli lock`: the tool versions this workspace was checked with.\n\
         # `lunarschem-cli lock --check` reports a machine whose tools differ.\n\n[pdk]\n",
    );
    out.push_str(&format!("name = {}\n", quote(pdk.as_deref().unwrap_or(""))));
    out.push_str(&format!(
        "corner = {}\n\n[tools]\n",
        quote(corner.as_deref().unwrap_or(""))
    ));
    for row in status["tools"].as_array().into_iter().flatten() {
        let Some(tool) = row["tool"].as_str() else {
            continue;
        };
        let version = match row["version"].as_str() {
            Some(version) => Some(version.to_owned()),
            None => patient_version(row),
        };
        if let Some(version) = version {
            out.push_str(&format!("{tool} = {}\n", quote(&version)));
        }
    }
    out
}

/// The version of a tool that is there but did not answer in the short time other commands give it, such
/// as a Yosys started for the first time. Without a line in the lock file it would count as missing.
fn patient_version(row: &Value) -> Option<String> {
    const LIMIT: Duration = Duration::from_secs(30);
    if row["found"].as_bool() != Some(true) {
        return None;
    }
    let label = row["label"].as_str().unwrap_or_default();
    let args = Tool::from_key(row["tool"].as_str()?)?.version_args()?;
    let version = probe_version(Path::new(row["path"].as_str()?), args, LIMIT);
    if version.is_none() {
        eprintln!("warning: {label} did not say its version, so it is not in {LOCK_FILE_NAME}");
    }
    version
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn diff_lines(old: &str, new: &str) -> Vec<String> {
    let keep = |l: &&str| !l.trim().is_empty() && !l.starts_with('#');
    let old_lines: Vec<&str> = old.lines().filter(keep).collect();
    let new_lines: Vec<&str> = new.lines().filter(keep).collect();
    let mut out: Vec<String> = old_lines
        .iter()
        .filter(|l| !new_lines.contains(l))
        .map(|l| format!("locked:  {l}"))
        .collect();
    out.extend(
        new_lines
            .iter()
            .filter(|l| !old_lines.contains(l))
            .map(|l| format!("now:     {l}")),
    );
    out
}

pub(crate) fn run_watch(args: &[String]) -> Result<ExitCode, String> {
    let flags = Flags::parse(args, &["interval"], &[])?;
    let what = match flags.positional.as_slice() {
        [] => "check".to_owned(),
        [w] if w == "check" || w == "test" => w.clone(),
        _ => return Err("usage: lunarschem-cli watch [check|test] [--interval <secs>]".into()),
    };
    let interval = flags
        .number("interval")?
        .filter(|n| *n >= 0.2)
        .map_or(Duration::from_secs(1), Duration::from_secs_f64);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut last = None;
    println!("watching the workspace; press Ctrl-C to stop");
    loop {
        let (session, ws) = open()?;
        let stamp = state_of(&watched_files(&session, &ws));
        if last != Some(stamp) {
            last = Some(stamp);
            let mut cmd = std::process::Command::new(&exe);
            if let Some(dir) = super::globals::workspace_dir() {
                cmd.arg("--workspace").arg(dir);
            }
            for tool in super::globals::tool_values() {
                cmd.arg("--tool").arg(tool);
            }
            let status = cmd.arg(&what).status().map_err(|e| e.to_string())?;
            println!("-- {what} finished ({status}); waiting for changes");
        }
        std::thread::sleep(interval);
    }
}

/// What a run depends on: the workspace's files, and every design, symbol, source and model file in it
/// and in its library folders. Results are left out, since a run writes them.
fn watched_files(session: &Session, ws: &LoadedWorkspace) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = [&ws.files.shared, &ws.files.local]
        .into_iter()
        .flatten()
        .map(|(p, _)| PathBuf::from(p))
        .collect();
    let root = Path::new(&ws.root);
    out.push(root.join("xschemrc"));
    let mut folders = vec![root.to_path_buf()];
    for dir in session.resolve_project_lib_dirs(root) {
        if !dir.starts_with(root) {
            folders.push(dir);
        }
    }
    for folder in folders {
        let (files, _) = list_workspace_entries(&folder);
        out.extend(files.iter().map(|file| folder.join(file)));
    }
    let is_result = |path: &PathBuf| {
        let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        ["raw", "vcd", "fst"]
            .iter()
            .any(|e| e.eq_ignore_ascii_case(ending))
    };
    out.retain(|path| !is_result(path));
    out
}

/// Changes when a file is written, made or removed.
fn state_of(files: &[PathBuf]) -> (usize, SystemTime) {
    let times = files
        .iter()
        .filter_map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok());
    times.fold((0, SystemTime::UNIX_EPOCH), |(count, newest), time| {
        (count + 1, newest.max(time))
    })
}

/// Every subcommand, for completion scripts.
fn all_commands() -> Vec<&'static str> {
    let mut out = vec![
        "render",
        "netlist",
        "erc",
        "export",
        "make-symbol",
        "exec",
        "mcp",
        "rpc",
        "connect",
        "sim",
        "serve",
        "sim-bridge",
        "layout",
        "lvs",
        "pex",
        "drc",
        "hdl",
        "lib",
        "help",
    ];
    out.extend(COMMANDS.iter().copied());
    out
}

pub(crate) fn run_completions(args: &[String]) -> Result<(), String> {
    let words = all_commands().join(" ");
    let script = match args.first().map(String::as_str) {
        Some("bash") => format!(
            "# bash completion for lunarschem-cli\n\
             _lunarschem_cli() {{\n  \
               local cur=\"${{COMP_WORDS[COMP_CWORD]}}\"\n  \
               if [ \"$COMP_CWORD\" -eq 1 ]; then\n    \
                 COMPREPLY=( $(compgen -W \"{words}\" -- \"$cur\") )\n  \
               else\n    \
                 COMPREPLY=( $(compgen -f -- \"$cur\") )\n  \
               fi\n\
             }}\n\
             complete -F _lunarschem_cli lunarschem-cli\n"
        ),
        Some("zsh") => format!(
            "#compdef lunarschem-cli\n\
             _arguments '1:command:({words})' '*:file:_files'\n"
        ),
        Some("fish") => format!(
            "# fish completion for lunarschem-cli\n\
             complete -c lunarschem-cli -n '__fish_use_subcommand' -f -a '{words}'\n"
        ),
        _ => return Err("usage: lunarschem-cli completions <bash|zsh|fish>".into()),
    };
    print!("{script}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A change in a subcircuit or a symbol used to go unseen.
    #[test]
    fn a_watch_sees_every_file_of_the_design() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("lunarschem_watch_{}", std::process::id()));
        std::fs::create_dir_all(root.join("cells"))?;
        for file in [
            "lunarschem.toml",
            "cells/amp.lsch",
            "cells/amp.lsym",
            "a.raw",
        ] {
            std::fs::write(root.join(file), "")?;
        }
        let (session, ws) = super::super::open_at(&root)?;
        let watched = watched_files(&session, &ws);
        let _ = std::fs::remove_dir_all(&root);
        let sees = |name: &str| watched.iter().any(|path| path.ends_with(name));
        assert!(sees("lunarschem.toml") && sees("amp.lsch") && sees("amp.lsym"));
        assert!(!sees("a.raw"));
        Ok(())
    }
}
