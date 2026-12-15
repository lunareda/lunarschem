// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli new <dir>` starts a workspace in a new folder; `ferroschem-cli init`
//! turns the current folder into one, converting an `xschemrc` found there.

use std::path::Path;

use ferroschem_engine::Session;
use ferroschem_script::{ProjectConfig, WorkspaceFormat, to_text};
use serde_json::json;

use crate::flags::Flags;

/// Lines added to `.gitignore` so the local file and generated output stay out of version
/// control.
const IGNORE_LINES: &[&str] = &[
    "ferroschem.local.toml",
    "ferroschem.local.yaml",
    "ferroschem.local.yml",
    "/simulation/",
    "/netlist/",
];

pub(crate) fn run_new(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(
        args,
        &["name", "pdk"],
        &["yaml", "no-ci", "no-hooks", "no-git"],
    )?;
    let [dir] = flags.positional.as_slice() else {
        return Err("usage: ferroschem-cli new <dir> [--name <name>] [--pdk <name>] [--yaml] [--no-ci] [--no-hooks] [--no-git]".into());
    };
    let dir = Path::new(dir);
    if dir.exists()
        && std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .next()
            .is_some()
    {
        return Err(format!(
            "{} already has files; use `ferroschem-cli init` inside it instead",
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
    mkdir(&dir.join("designs"))?;
    write_new(&dir.join("designs").join(".gitkeep"), "")?;
    let text = starter_text(&name, flags.one("pdk"), format)?;
    write_new(
        &dir.join(format!("ferroschem.{}", format.extension())),
        &text,
    )?;
    add_ignore_lines(dir)?;
    if !flags.has("no-ci") {
        mkdir(&dir.join("ci"))?;
        write_script(&dir.join("ci").join("check.sh"), CI_SCRIPT)?;
    }
    if !flags.has("no-git") {
        init_git(dir, !flags.has("no-hooks"))?;
    }
    println!("created workspace `{name}` in {}", dir.display());
    println!("next: put schematics in designs/, then run `ferroschem-cli check`");
    Ok(())
}

pub(crate) fn run_init(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &["name"], &["yaml", "force"])?;
    let dir = match flags.positional.as_slice() {
        [] => std::env::current_dir().map_err(|e| e.to_string())?,
        [d] => d.into(),
        _ => {
            return Err(
                "usage: ferroschem-cli init [<dir>] [--name <name>] [--yaml] [--force]".into(),
            );
        }
    };
    let format = if flags.has("yaml") {
        WorkspaceFormat::Yaml
    } else {
        WorkspaceFormat::Toml
    };
    let existing = ferroschem_script::SHARED_FILE_NAMES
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
            std::fs::canonicalize(&dir)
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
        starter_text(&name, None, format)?
    };
    let target = dir.join(format!("ferroschem.{}", format.extension()));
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
    config.workspace.schema = Some(ferroschem_script::WORKSPACE_SCHEMA);
    // Paths inside the folder are written relative to it, so the file works on any machine,
    // and the install folder the converter fills in is left to be found on each machine.
    let root = rc.parent().and_then(|p| std::fs::canonicalize(p).ok());
    if let Some(root) = &root {
        for dir in &mut config.libraries.search_paths {
            if let Ok(rel) = Path::new(dir.as_str()).strip_prefix(root) {
                let rel = rel.to_string_lossy();
                *dir = if rel.is_empty() {
                    ".".to_owned()
                } else {
                    rel.into_owned()
                };
            }
        }
    }
    config.pdk.vars.remove("XSCHEM_SHAREDIR");
    if config.project.name.is_none() {
        config.project.name = Some(name.to_owned());
    }
    Ok(config)
}

/// The starter file, with comments that show the other sections.
fn starter_text(name: &str, pdk: Option<&str>, format: WorkspaceFormat) -> Result<String, String> {
    let name_q = toml_quote(name);
    let pdk_line = pdk.map_or_else(
        || "# name = \"sky130A\"".to_owned(),
        |p| format!("name = {}", toml_quote(p)),
    );
    let toml_text = format!(
        "# FerroSchem workspace settings. Commit this file with the design.\n\
         # Paths for this machine only go in ferroschem.local.toml, which is not committed.\n\
         \n\
         [workspace]\n\
         schema = 1\n\
         \n\
         [project]\n\
         name = {name_q}\n\
         \n\
         [pdk]\n\
         {pdk_line}\n\
         # corner = \"tt\"\n\
         \n\
         [libraries]\n\
         search_paths = [\"designs\"]\n\
         \n\
         # [tools]\n\
         # Outside programs. Leave a tool out to have it found on PATH.\n\
         # ngspice = \"ngspice\"\n\
         \n\
         # [corners.tt]\n\
         # lib = \"tt\"\n\
         # temperature = 27\n\
         \n\
         # [testbenches.example]\n\
         # file = \"designs/tb_example.sch\"\n\
         # analysis = \"tran 1n 1u\"\n\
         # corners = [\"tt\"]\n\
         # limits = {{ \"v(out)\" = {{ min = 0, max = 1.8 }} }}\n"
    );
    match format {
        WorkspaceFormat::Toml => Ok(toml_text),
        WorkspaceFormat::Yaml => {
            let config = ProjectConfig::from_toml(&toml_text).map_err(|e| e.to_string())?;
            let body = to_text(&config, WorkspaceFormat::Yaml)?;
            Ok(format!(
                "# FerroSchem workspace settings. Commit this file with the design.\n\
                 # Paths for this machine only go in ferroschem.local.yaml, which is not committed.\n{body}"
            ))
        }
    }
}

fn toml_quote(text: &str) -> String {
    let escaped: String = text
        .chars()
        .flat_map(|c| match c {
            '"' => vec!['\\', '"'],
            '\\' => vec!['\\', '\\'],
            c if c.is_control() => vec![],
            c => vec![c],
        })
        .collect();
    format!("\"{escaped}\"")
}

fn add_ignore_lines(dir: &Path) -> Result<(), String> {
    let path = dir.join(".gitignore");
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    let missing: Vec<&str> = IGNORE_LINES
        .iter()
        .copied()
        .filter(|l| !text.lines().any(|have| have.trim() == *l))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if text.is_empty() {
        text.push_str("# FerroSchem: this machine's settings and generated files\n");
    }
    for line in missing {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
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
ferroschem-cli check\n\
ferroschem-cli test\n";

/// Stops a commit when the workspace file has a mistake.
const PRE_COMMIT_HOOK: &str = "#!/bin/sh\n\
# Stop the commit when the workspace settings have a mistake.\n\
if command -v ferroschem-cli >/dev/null 2>&1; then\n\
  ferroschem-cli check || exit 1\n\
fi\n";
