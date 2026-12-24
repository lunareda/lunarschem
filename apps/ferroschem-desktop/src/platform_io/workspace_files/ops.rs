// SPDX-License-Identifier: GPL-3.0-or-later
//! File, folder, scaffold, and CLI-parity maintenance operations for desktop workspaces.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use ferroschem_engine::{Session, tools_status};
use ferroschem_files::write_file;
use ferroschem_script::workspace::LOCK_FILE_NAME;
use ferroschem_script::{ProjectConfig, WorkspaceFormat, to_text};
use ferroschem_ui_egui::{AppView, FerroSchemUi, HomeSection, ScriptLang, Severity};
use serde_json::json;

use super::{open_workspace, refresh_workspace_files, save_setting};
use crate::platform_io::{design_files, load_file_into_ui, open_any_file};

const IGNORE_LINES: &[&str] = &[
    "ferroschem.local.toml",
    "ferroschem.local.yaml",
    "ferroschem.local.yml",
    "/simulation/",
    "/netlist/",
];

/// Resolve `rel` safely inside `root`, rejecting empty names, absolute paths, `..`,
/// and any symlink ancestor that points outside `root`.
pub(crate) fn resolve_inside_root(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let canon_root = ferroschem_files::real_path(root)
        .map_err(|e| format!("invalid workspace root {}: {e}", root.display()))?;
    let trimmed = rel.trim().replace('\\', "/");
    let clean = trimmed.trim_start_matches("./").trim_end_matches('/');
    if clean.is_empty() {
        return Err("path cannot be empty".to_owned());
    }
    let rel_path = Path::new(clean);
    if rel_path.is_absolute() {
        return Err("path must be relative to the workspace".to_owned());
    }
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) => {}
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("path `{rel}` escapes workspace root"));
            }
        }
    }
    let target = canon_root.join(rel_path);
    if target.exists() {
        let canon_target = ferroschem_files::real_path(&target)
            .map_err(|e| format!("{}: {e}", target.display()))?;
        if !canon_target.starts_with(&canon_root) {
            return Err(format!("path `{rel}` points outside workspace root"));
        }
    } else if let Some(parent) = target.parent()
        && parent.exists()
    {
        let canon_parent = ferroschem_files::real_path(parent)
            .map_err(|e| format!("{}: {e}", parent.display()))?;
        if !canon_parent.starts_with(&canon_root) {
            return Err(format!("path `{rel}` points outside workspace root"));
        }
    }
    Ok(target)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_new_workspace(
    ui: &mut FerroSchemUi,
    parent_dir: &Path,
    name: &str,
    yaml: bool,
    pdk: Option<&str>,
    use_designs_dir: bool,
    init_git: bool,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    // An empty name makes `parent_dir` itself the workspace (issue #11).
    let (dir, clean_name) = if name.trim().is_empty() {
        let folder = parent_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "workspace".to_owned());
        (parent_dir.to_path_buf(), folder)
    } else {
        let clean =
            ferroschem_ui_egui::workspace::validate_entry_name(name).map_err(str::to_owned)?;
        (parent_dir.join(&clean), clean)
    };
    if dir.exists()
        && fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .next()
            .is_some()
    {
        return Err(format!(
            "{} is not empty. Choose an empty folder, or type a new subfolder name.",
            dir.display()
        ));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if use_designs_dir {
        let designs = dir.join("designs");
        fs::create_dir_all(&designs).map_err(|e| format!("{}: {e}", designs.display()))?;
        let keep = designs.join(".gitkeep");
        if !keep.exists() {
            write_file(&keep, b"").map_err(|e| format!("{}: {e}", keep.display()))?;
        }
    }
    let format = if yaml {
        WorkspaceFormat::Yaml
    } else {
        WorkspaceFormat::Toml
    };
    let text = starter_config_text(&clean_name, pdk, use_designs_dir, format)?;
    let cfg_path = dir.join(format!("ferroschem.{}", format.extension()));
    write_file(&cfg_path, text.as_bytes()).map_err(|e| format!("{}: {e}", cfg_path.display()))?;
    ensure_gitignore(&dir)?;
    if init_git {
        let _ = ferroschem_toolpaths::launch::without_window(&mut Command::new("git"))
            .args(["init", "--quiet"])
            .arg(&dir)
            .status();
    }
    open_workspace(ui, &dir, lib_dirs)?;
    ui.toasts.push(
        Severity::Success,
        format!("Created workspace `{clean_name}`"),
    );
    Ok(())
}

pub(crate) fn init_workspace(ui: &mut FerroSchemUi, root: &str, yaml: bool) -> Result<(), String> {
    let dir = Path::new(root);
    let format = if yaml {
        WorkspaceFormat::Yaml
    } else {
        WorkspaceFormat::Toml
    };
    if ferroschem_script::SHARED_FILE_NAMES
        .iter()
        .any(|n| dir.join(n).is_file())
    {
        return Err("this folder already has a workspace settings file".to_owned());
    }
    let name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("design");
    let rc = dir.join("xschemrc");
    let text = if rc.is_file() {
        let rc_text = design_files::read_bounded_utf8(&rc)?;
        let mut session = Session::new();
        let out = session
            .execute(
                "project.migrate_xschemrc",
                &json!({ "path": rc.to_string_lossy(), "text": rc_text }),
            )
            .map_err(|e| format!("cannot migrate xschemrc: {e}"))?;
        let toml_text = out["toml"].as_str().unwrap_or_default();
        let mut config = ProjectConfig::from_toml(toml_text).map_err(|e| e.to_string())?;
        config.workspace.schema = Some(ferroschem_script::WORKSPACE_SCHEMA);
        if config.project.name.is_none() {
            config.project.name = Some(name.to_owned());
        }
        to_text(&config, format)?
    } else {
        starter_config_text(name, None, dir.join("designs").is_dir(), format)?
    };
    let target = dir.join(format!("ferroschem.{}", format.extension()));
    write_file(&target, text.as_bytes()).map_err(|e| format!("{}: {e}", target.display()))?;
    ensure_gitignore(dir)?;
    if ui.session.workspace().is_some_and(|w| w.root == root) {
        ui.session.open_workspace(dir).map_err(|e| e.to_string())?;
        ui.check_workspace_trust();
    }
    refresh_workspace_files(ui, Some(root));
    ui.toasts.push(
        Severity::Success,
        format!(
            "Initialized {}",
            target.file_name().unwrap_or_default().to_string_lossy()
        ),
    );
    Ok(())
}

pub(crate) fn create_workspace_file(
    ui: &mut FerroSchemUi,
    root: &str,
    rel_path: &str,
    is_symbol: bool,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    let target = resolve_inside_root(Path::new(root), rel_path)?;
    if target.exists() {
        return Err(format!("`{rel_path}` already exists"));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let file_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(if is_symbol { "part.fsym" } else { "sheet.fsch" });
    let format = ferroschem_ui_egui::infer_export_format(file_name);
    let kind = if is_symbol { "symbol" } else { "schematic" };
    let mut session = Session::new();
    session
        .execute("doc.new", &json!({ "kind": kind, "name": file_name }))
        .map_err(|e| e.to_string())?;
    let exported = session
        .execute("doc.export", &json!({ "format": format }))
        .map_err(|e| e.to_string())?;
    let text = exported["text"]
        .as_str()
        .ok_or_else(|| "doc.export returned no text".to_owned())?;
    write_file(&target, text.as_bytes()).map_err(|e| format!("{}: {e}", target.display()))?;
    refresh_workspace_files(ui, Some(root));
    load_file_into_ui(ui, &target, lib_dirs, true)?;
    Ok(())
}

pub(crate) fn create_workspace_dir(
    ui: &mut FerroSchemUi,
    root: &str,
    rel_path: &str,
) -> Result<(), String> {
    let target = resolve_inside_root(Path::new(root), rel_path)?;
    if target.exists() {
        return Err(format!("`{rel_path}` already exists"));
    }
    fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    refresh_workspace_files(ui, Some(root));
    Ok(())
}

pub(crate) fn rename_workspace_entry(
    ui: &mut FerroSchemUi,
    root: &str,
    old_rel: &str,
    new_rel: &str,
) -> Result<(), String> {
    let old_path = resolve_inside_root(Path::new(root), old_rel)?;
    let new_path = resolve_inside_root(Path::new(root), new_rel)?;
    if !old_path.exists() {
        return Err(format!("`{old_rel}` no longer exists"));
    }
    if new_path.exists() {
        return Err(format!("`{new_rel}` already exists"));
    }
    if let Some(parent) = new_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::rename(&old_path, &new_path).map_err(|e| format!("rename failed: {e}"))?;
    let old_str = old_path.to_string_lossy().into_owned();
    let new_str = new_path.to_string_lossy().into_owned();
    ui.update_open_paths_after_rename(&old_str, &new_str);
    refresh_workspace_files(ui, Some(root));
    Ok(())
}

pub(crate) fn duplicate_workspace_file(
    ui: &mut FerroSchemUi,
    root: &str,
    src_rel: &str,
    dst_rel: &str,
) -> Result<(), String> {
    let src_path = resolve_inside_root(Path::new(root), src_rel)?;
    let dst_path = resolve_inside_root(Path::new(root), dst_rel)?;
    if !src_path.is_file() {
        return Err(format!("`{src_rel}` is not a file"));
    }
    if dst_path.exists() {
        return Err(format!("`{dst_rel}` already exists"));
    }
    if let Some(parent) = dst_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::copy(&src_path, &dst_path).map_err(|e| format!("duplicate failed: {e}"))?;
    refresh_workspace_files(ui, Some(root));
    Ok(())
}

pub(crate) fn delete_workspace_entry(
    ui: &mut FerroSchemUi,
    root: &str,
    rel_path: &str,
    is_dir: bool,
) -> Result<(), String> {
    let root_path = Path::new(root);
    let canon_root = ferroschem_files::real_path(root_path)
        .map_err(|e| format!("invalid workspace root {}: {e}", root_path.display()))?;
    let target = resolve_inside_root(&canon_root, rel_path)?;
    if target == canon_root {
        return Err("cannot delete the workspace root folder".to_owned());
    }
    if !target.exists() {
        refresh_workspace_files(ui, Some(root));
        return Ok(());
    }
    if is_dir {
        fs::remove_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    } else {
        fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    }
    refresh_workspace_files(ui, Some(root));
    Ok(())
}

pub(crate) fn open_workspace_file(
    ui: &mut FerroSchemUi,
    root: &str,
    rel_path: &str,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    let target = resolve_inside_root(Path::new(root), rel_path)?;
    if !target.is_file() {
        return Err(format!("file `{rel_path}` was not found"));
    }
    match ferroschem_ui_egui::workspace::WorkspaceFileKind::classify(rel_path) {
        ferroschem_ui_egui::workspace::WorkspaceFileKind::Schematic
        | ferroschem_ui_egui::workspace::WorkspaceFileKind::Symbol => {
            load_file_into_ui(ui, &target, lib_dirs, true)
        }
        ferroschem_ui_egui::workspace::WorkspaceFileKind::Hdl
        | ferroschem_ui_egui::workspace::WorkspaceFileKind::Layout
        | ferroschem_ui_egui::workspace::WorkspaceFileKind::Waveform => {
            open_any_file(ui, &target, lib_dirs)
        }
        ferroschem_ui_egui::workspace::WorkspaceFileKind::Script => open_script(ui, &target),
        ferroschem_ui_egui::workspace::WorkspaceFileKind::Config => {
            ui.view = AppView::Home;
            ui.home_section = HomeSection::Workspace;
            Ok(())
        }
        ferroschem_ui_egui::workspace::WorkspaceFileKind::Model
        | ferroschem_ui_egui::workspace::WorkspaceFileKind::Other => {
            ui.toasts.push(
                Severity::Info,
                format!("`{rel_path}` is in the workspace ({})", target.display()),
            );
            Ok(())
        }
    }
}

/// Show a script in the Script Console, ready to run.
pub(crate) fn open_script(ui: &mut FerroSchemUi, target: &Path) -> Result<(), String> {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = design_files::read_bounded_utf8(target)?;
    match ext.as_str() {
        "lua" => {
            ui.script_console.load_code(ScriptLang::Lua, text);
            ui.view = AppView::Workspace;
            ui.open_script_console();
        }
        "tcl" => {
            ui.script_console.load_code(ScriptLang::Tcl, text);
            ui.view = AppView::Workspace;
            ui.open_script_console();
        }
        _ => {
            ui.toasts.push(
                Severity::Info,
                format!("Python script `{name}` can be run from Script Console > Run .py..."),
            );
        }
    }
    Ok(())
}

pub(crate) fn clean_workspace(ui: &mut FerroSchemUi, root: &str) -> Result<(), String> {
    let root_path = Path::new(root);
    let canon_root = ferroschem_files::real_path(root_path)
        .map_err(|e| format!("invalid workspace root {}: {e}", root_path.display()))?;
    let mut targets = vec![canon_root.join("simulation"), canon_root.join("netlist")];
    if let Some(ws) = ui.session.workspace()
        && let Some(dir) = &ws.merged.netlist.netlist_dir
        && let Ok(expanded) =
            ferroschem_toolpaths::expand_path(dir, Some(&canon_root), &|v| std::env::var(v).ok())
        && !targets.contains(&expanded)
    {
        targets.push(expanded);
    }
    let mut removed = 0usize;
    for target in targets {
        if target.starts_with(&canon_root) && target != canon_root && target.is_dir() {
            fs::remove_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
            removed += 1;
        }
    }
    refresh_workspace_files(ui, Some(root));
    let msg = if removed == 0 {
        "Workspace clean: nothing to remove".to_owned()
    } else {
        format!("Workspace clean: removed {removed} generated folder(s)")
    };
    ui.workspace_ui.last_status_note = Some(msg.clone());
    ui.toasts.push(Severity::Success, msg);
    Ok(())
}

pub(crate) fn write_lock_file(ui: &mut FerroSchemUi, root: &str) -> Result<(), String> {
    let ws = ferroschem_script::load_workspace(root, &ferroschem_script::NativeVfs)
        .map_err(|e| e.to_string())?;
    let status = tools_status(true);
    let mut out = String::from(
        "# Written by FerroSchem: the tool versions this workspace was checked with.\n\n[pdk]\n",
    );
    out.push_str(&format!(
        "name = {}\n",
        toml_quote(ws.merged.pdk.name.as_deref().unwrap_or(""))
    ));
    out.push_str(&format!(
        "corner = {}\n\n[tools]\n",
        toml_quote(ws.merged.pdk.corner.as_deref().unwrap_or(""))
    ));
    for row in status["tools"].as_array().into_iter().flatten() {
        if let (Some(tool), Some(version)) = (row["tool"].as_str(), row["version"].as_str()) {
            out.push_str(&format!("{tool} = {}\n", toml_quote(version)));
        }
    }
    let path = Path::new(root).join(LOCK_FILE_NAME);
    write_file(&path, out.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    let msg = format!("Updated {LOCK_FILE_NAME}");
    ui.workspace_ui.last_status_note = Some(msg.clone());
    ui.toasts.push(Severity::Success, msg);
    Ok(())
}

pub(crate) fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if path.is_file() {
            cmd.arg("-R").arg(path);
        } else {
            cmd.arg(path);
        }
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to open Finder: {e}"))
    }
    #[cfg(target_os = "windows")]
    {
        let target = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        // Explorer opens another folder when the path has `/` in it.
        let target = ferroschem_files::real_path(target)
            .map_err(|e| format!("cannot open {}: {e}", target.display()))?;
        Command::new("explorer")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to open Explorer: {e}"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let target = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to open file manager: {e}"))
    }
}

pub(crate) fn open_in_terminal(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", "Terminal"])
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to open Terminal: {e}"))
    }
    #[cfg(target_os = "windows")]
    {
        ferroschem_toolpaths::launch::without_window(&mut Command::new("cmd"))
            .args(["/c", "start", "cmd", "/k"])
            .current_dir(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to open terminal: {e}"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let term = std::env::var("TERMINAL").ok();
        let candidates = term.iter().map(String::as_str).chain([
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "xterm",
        ]);
        for bin in candidates {
            if Command::new(bin).current_dir(dir).spawn().is_ok() {
                return Ok(());
            }
        }
        Err("no terminal emulator found".to_owned())
    }
}

pub(crate) fn open_workspace_in_new_window(dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate app binary: {e}"))?;
    Command::new(exe)
        .arg("--workspace")
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to launch new window: {e}"))
}

pub(crate) fn browse_workspace_folder_setting(
    ui: &mut FerroSchemUi,
    root: &str,
    key: &str,
    local: bool,
    picked: &Path,
) -> Result<(), String> {
    let canon_root = ferroschem_files::real_path(root).unwrap_or_else(|_| PathBuf::from(root));
    let canon_pick = ferroschem_files::real_path(picked).unwrap_or_else(|_| picked.to_path_buf());
    let entry_str = if let Ok(rel) = canon_pick.strip_prefix(&canon_root) {
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.is_empty() {
            ".".to_owned()
        } else {
            parts.join("/")
        }
    } else {
        canon_pick.to_string_lossy().into_owned()
    };

    if key == "libraries.search_paths" {
        let mut paths = ui
            .session
            .workspace()
            .map(|ws| ws.merged.libraries.search_paths.clone())
            .unwrap_or_default();
        if !paths.contains(&entry_str) {
            paths.push(entry_str);
            let json_val = serde_json::to_string(&paths).map_err(|e| e.to_string())?;
            save_setting(ui, root, key, Some(&json_val), local)?;
        }
        Ok(())
    } else {
        save_setting(ui, root, key, Some(&entry_str), local)
    }
}

fn starter_config_text(
    name: &str,
    pdk: Option<&str>,
    use_designs_dir: bool,
    format: WorkspaceFormat,
) -> Result<String, String> {
    let name_q = toml_quote(name);
    let pdk_line = pdk.map_or_else(
        || "# name = \"sky130\"".to_owned(),
        |p| format!("name = {}", toml_quote(p)),
    );
    let search_paths = if use_designs_dir {
        "search_paths = [\"designs\"]"
    } else {
        "search_paths = [\".\"]"
    };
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
         {search_paths}\n"
    );
    match format {
        WorkspaceFormat::Toml => Ok(toml_text),
        WorkspaceFormat::Yaml => {
            let config = ProjectConfig::from_toml(&toml_text).map_err(|e| e.to_string())?;
            to_text(&config, WorkspaceFormat::Yaml)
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

fn ensure_gitignore(dir: &Path) -> Result<(), String> {
    let path = dir.join(".gitignore");
    let mut text = fs::read_to_string(&path).unwrap_or_default();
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
    write_file(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}
