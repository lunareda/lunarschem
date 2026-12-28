// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli new <dir>` starts a workspace in a new folder; `lunarschem-cli init`
//! turns the current folder into one, converting an `xschemrc` found there.

use std::path::Path;

use lunarschem_engine::Session;
use lunarschem_script::starter::{Starter, WorkspaceKind, with_ignore_lines};
use lunarschem_script::{ProjectConfig, WorkspaceFormat, to_text};
use serde_json::json;

use crate::flags::Flags;

pub(crate) fn run_new(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(
        args,
        &["name", "pdk", "kind"],
        &["yaml", "no-ci", "no-hooks", "no-git"],
    )?;
    let [dir] = flags.positional.as_slice() else {
        return Err("usage: lunarschem-cli new <dir> [--name <name>] [--pdk <name>] [--kind analog|digital|mixed] [--yaml] [--no-ci] [--no-hooks] [--no-git]".into());
    };
    let dir = Path::new(dir);
    if dir.exists()
        && std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .next()
            .is_some()
    {
        return Err(format!(
            "{} already has files; use `lunarschem-cli init` inside it instead",
            dir.display()
        ));
    }
    let name = flags
        .one("name")
        .map(str::to_owned)
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "design".to_owned());
    let format = if flags.has("yaml") {
        WorkspaceFormat::Yaml
    } else {
        WorkspaceFormat::Toml
    };
    let kind = match flags.one("kind") {
        Some(id) => WorkspaceKind::from_id(id)
            .ok_or_else(|| format!("`--kind` is analog, digital or mixed, not `{id}`"))?,
        None => WorkspaceKind::Analog,
    };
    let starter = Starter {
        name,
        pdk: flags.one("pdk").map(str::to_owned),
        kind,
        format,
        designs_dir: true,
    };
    for (path, text) in starter.files()? {
        let path = dir.join(path);
        if let Some(parent) = path.parent() {
            mkdir(parent)?;
        }
        write_new(&path, &text)?;
    }
    add_ignore_lines(dir)?;
    if !flags.has("no-ci") {
        mkdir(&dir.join("ci"))?;
        write_script(&dir.join("ci").join("check.sh"), CI_SCRIPT)?;
    }
    if !flags.has("no-git") {
        init_git(dir, !flags.has("no-hooks"))?;
    }
    println!("created workspace `{}` in {}", starter.name, dir.display());
    match kind {
        WorkspaceKind::Digital => {
            println!(
                "next: add Verilog/VHDL sources in rtl/ and testbenches in tb/, then run `lunarschem-cli hdl test`"
            );
        }
        WorkspaceKind::Mixed => {
            println!(
                "next: put schematics in designs/, Verilog/VHDL in rtl/, and testbenches in tb/"
            );
        }
        WorkspaceKind::Analog => {
            println!(
                "next: put schematics in designs/ and testbenches in tb/, then run `lunarschem-cli check`"
            );
        }
    }
    Ok(())
}

pub(crate) fn run_init(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &["name"], &["yaml", "force"])?;
    let dir = match flags.positional.as_slice() {
        [] => std::env::current_dir().map_err(|e| e.to_string())?,
        [d] => d.into(),
        _ => {
            return Err(
                "usage: lunarschem-cli init [<dir>] [--name <name>] [--yaml] [--force]".into(),
            );
        }
    };
    if !dir.is_dir() {
        return Err(format!(
            "there is no folder {}; `lunarschem-cli new` makes one",
            dir.display()
        ));
    }
    let format = if flags.has("yaml") {
        WorkspaceFormat::Yaml
    } else {
        WorkspaceFormat::Toml
    };
    let existing = lunarschem_script::SHARED_FILE_NAMES
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file());
    if let Some(found) = &existing
        && !flags.has("force")
    {
        return Err(format!(
            "{} is already a workspace ({}); `--force` writes the file again",
            dir.display(),
            found.display()
        ));
    }
    let name = flags
        .one("name")
        .map(str::to_owned)
        .or_else(|| {
            lunarschem_files::real_path(&dir)
                .ok()
                .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
        })
        .unwrap_or_else(|| "design".to_owned());
    let rc = dir.join("xschemrc");
    let text = if rc.is_file() {
        let converted = convert_xschemrc(&rc, &name)?;
        println!(
            "converted {} (the xschemrc stays; the workspace file is read over it)",
            rc.display()
        );
        to_text(&converted, format)?
    } else {
        Starter {
            name,
            format,
            designs_dir: true,
            ..Starter::default()
        }
        .settings()?
    };
    let target = dir.join(format!("lunarschem.{}", format.extension()));
    if let Some(found) = existing
        && found != target
    {
        std::fs::remove_file(&found).map_err(|e| format!("{}: {e}", found.display()))?;
    }
    std::fs::write(&target, text).map_err(|e| format!("{}: {e}", target.display()))?;
    add_ignore_lines(&dir)?;
    println!("wrote {}", target.display());
    Ok(())
}

/// Read `xschemrc` into a workspace config, as `project.migrate_xschemrc` does.
fn convert_xschemrc(rc: &Path, name: &str) -> Result<ProjectConfig, String> {
    // From the root: the script reads its own folder, and a path from the current one would go into
    // the workspace file.
    let full = lunarschem_files::real_path(rc).unwrap_or_else(|_| rc.to_path_buf());
    let rc = full.as_path();
    let text = std::fs::read_to_string(rc).map_err(|e| format!("{}: {e}", rc.display()))?;
    let mut session = Session::new();
    let out = session
        .execute(
            "project.migrate_xschemrc",
            &json!({ "path": rc.to_string_lossy(), "text": text }),
        )
        .map_err(|e| format!("cannot convert {}: {e}", rc.display()))?;
    let toml_text = out["toml"].as_str().unwrap_or_default();
    let mut config = ProjectConfig::from_toml(toml_text).map_err(|e| e.to_string())?;
    config.workspace.schema = Some(lunarschem_script::WORKSPACE_SCHEMA);
    // Paths inside the folder are written relative to it, so the file works on any machine,
    // and the install folder the converter fills in is left to be found on each machine.
    let root = rc
        .parent()
        .and_then(|p| lunarschem_files::real_path(p).ok());
    if let Some(root) = &root {
        for dir in &mut config.libraries.search_paths {
            if let Ok(rel) = Path::new(dir.as_str()).strip_prefix(root) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                *dir = if rel.is_empty() { ".".to_owned() } else { rel };
            }
        }
    }
    config.pdk.vars.remove("XSCHEM_SHAREDIR");
    if config.project.name.is_none() {
        config.project.name = Some(name.to_owned());
    }
    Ok(config)
}

fn add_ignore_lines(dir: &Path) -> Result<(), String> {
    let path = dir.join(".gitignore");
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    match with_ignore_lines(&have) {
        Some(text) => std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display())),
        None => Ok(()),
    }
}

fn init_git(dir: &Path, hooks: bool) -> Result<(), String> {
    let ok = std::process::Command::new("git")
        .arg("init")
        .arg("--quiet")
        .arg(dir)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("note: git was not found, so the folder is not a repository yet");
        return Ok(());
    }
    if hooks {
        mkdir(&dir.join(".githooks"))?;
        write_script(&dir.join(".githooks").join("pre-commit"), PRE_COMMIT_HOOK)?;
        let _ = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["config", "core.hooksPath", ".githooks"])
            .status();
    }
    Ok(())
}

fn mkdir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_new(path: &Path, text: &str) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_script(path: &Path, text: &str) -> Result<(), String> {
    write_new(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// A check any build service can run: the workspace must read, and its testbenches pass.
const CI_SCRIPT: &str = "#!/bin/sh\n\
# Run by a build service on every change: check the workspace, then run its testbenches.\n\
set -e\n\
cd \"$(dirname \"$0\")/..\"\n\
lunarschem-cli check\n\
lunarschem-cli test\n";

/// Stops a commit when the workspace file has a mistake.
const PRE_COMMIT_HOOK: &str = "#!/bin/sh\n\
# Stop the commit when the workspace settings have a mistake.\n\
if command -v lunarschem-cli >/dev/null 2>&1; then\n\
  lunarschem-cli check || exit 1\n\
fi\n";
