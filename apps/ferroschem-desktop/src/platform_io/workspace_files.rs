// SPDX-License-Identifier: GPL-3.0-or-later
//! File > Open Workspace, the workspace's file list, saving one setting into its files, and
//! the Preferences tool paths.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ferroschem_files::write_file;
use ferroschem_script::SessionState;
use ferroschem_toolpaths::{Layer, Tool};
use ferroschem_ui_egui::{FerroSchemUi, Severity};

/// Files the workspace page lists.
const DESIGN_EXTENSIONS: &[&str] = &["sch", "sym", "fsch", "fsym"];
/// Folders never listed: build output, caches and version control.
const SKIPPED_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "build",
    "simulations",
    "__pycache__",
];
const MAX_LISTED: usize = 4_000;
const MAX_DEPTH: usize = 10;

/// Open `dir` as the window's workspace. A tab holding a file from elsewhere is left alone:
/// the workspace opens in a new tab.
pub(crate) fn open_workspace(
    ui: &mut FerroSchemUi,
    dir: &Path,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    let root = fs::canonicalize(dir).map_err(|e| format!("cannot open {}: {e}", dir.display()))?;
    let elsewhere = ui
        .source_path
        .as_deref()
        .is_some_and(|p| !Path::new(p).starts_with(&root));
    if elsewhere {
        ui.open_new_tab();
    }
    ui.session
        .open_workspace(&root)
        .map_err(|e| e.to_string())?;
    let files = list_design_files(&root);
    ui.workspace_opened(&root.to_string_lossy(), files);
    reopen_saved_files(ui, lib_dirs);
    Ok(())
}

/// Open the files the workspace had open when it was last closed. A file that is gone is
/// skipped; one that fails to load is reported and the rest still open.
fn reopen_saved_files(ui: &mut FerroSchemUi, lib_dirs: &[PathBuf]) {
    let mut opened = false;
    for path in ui.workspace_saved_files() {
        let path = PathBuf::from(path);
        if !path.is_file() {
            continue;
        }
        match super::load_file_into_ui(ui, &path, lib_dirs, true) {
            Ok(()) => opened = true,
            Err(err) => ui.report_error(err),
        }
    }
    if opened {
        ui.view = ferroschem_ui_egui::AppView::Workspace;
    }
}

/// Open a recent workspace, forgetting it when its folder is gone.
pub(crate) fn open_recent_workspace(
    ui: &mut FerroSchemUi,
    root: &str,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    if !Path::new(root).is_dir() {
        ui.forget_recent_workspace(root);
        return Err(format!("the workspace folder {root} is gone"));
    }
    open_workspace(ui, Path::new(root), lib_dirs)
}

/// The design files under `root`, relative to it, sorted.
pub(crate) fn list_design_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    walk(root, root, 0, &mut out);
    out.sort();
    out
}

fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > MAX_DEPTH || out.len() >= MAX_LISTED {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(root, &path, depth + 1, out);
            }
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| DESIGN_EXTENSIONS.contains(&e))
            && let Ok(rel) = path.strip_prefix(root)
        {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.push(parts.join("/"));
            if out.len() >= MAX_LISTED {
                return;
            }
        }
    }
}

/// Write one setting into the workspace at `root`, then reopen it in the active tab so
/// the change applies. Changed tool paths are asked about again.
pub(crate) fn save_setting(
    ui: &mut FerroSchemUi,
    root: &str,
    key: &str,
    value: Option<&str>,
    local: bool,
) -> Result<(), String> {
    if key.is_empty() {
        return Err("type the setting's name, for example pdk.corner".to_owned());
    }
    let parsed = value.map(ferroschem_script::edit::parse_value);
    let file = write_setting(root, key, parsed.as_ref(), local)?;
    let same = ui.session.workspace().is_some_and(|w| w.root == root);
    if same {
        ui.session
            .open_workspace(Path::new(root))
            .map_err(|e| e.to_string())?;
        ui.check_workspace_trust();
    }
    let note = match value {
        Some(v) => format!("{key} = {v} saved in {}", file_name(&file)),
        None => format!("{key} removed from {}", file_name(&file)),
    };
    ui.toasts.push(Severity::Success, note);
    Ok(())
}

/// Write `key` into the workspace's shared or local file (created when missing) and return
/// the file's path.
fn write_setting(
    root: &str,
    key: &str,
    value: Option<&serde_json::Value>,
    local: bool,
) -> Result<String, String> {
    let ws = ferroschem_script::load_workspace(root, &ferroschem_script::NativeVfs)
        .map_err(|e| e.to_string())?;
    let (file, format, exists) = ws.settings_file(local);
    let text = if exists {
        fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?
    } else {
        String::new()
    };
    let out = ferroschem_script::edit::set_in_text(&text, format, &file, key, value)
        .map_err(|e| e.to_string())?;
    if exists && out == text {
        return Ok(file);
    }
    write_file(Path::new(&file), out.as_bytes()).map_err(|e| format!("{file}: {e}"))?;
    if local && !exists {
        ignore_local_file(Path::new(root), &file);
    }
    Ok(file)
}

/// Keep the workspace's open files in its local file, so they open with it next time.
/// Nothing is written when no file of the workspace is open and none was saved before.
pub(crate) fn save_session(root: &str, state: &SessionState) -> Result<(), String> {
    let Ok(ws) = ferroschem_script::load_workspace(root, &ferroschem_script::NativeVfs) else {
        // The folder is gone or its file no longer reads: nothing to keep.
        return Ok(());
    };
    if ws.local.session == *state {
        return Ok(());
    }
    if state.open.is_empty() {
        if ws.local.session != SessionState::default() {
            write_setting(root, "session", None, true)?;
        }
        return Ok(());
    }
    let value = serde_json::json!({ "open": state.open, "active": state.active });
    write_setting(root, "session", Some(&value), true).map(|_| ())
}

/// When the app closes: keep the window's workspace's open files.
pub(crate) fn save_session_on_exit(ui: &FerroSchemUi) -> Result<(), String> {
    match ui.workspace_open_files() {
        Some((root, state)) => save_session(&root, &state),
        None => Ok(()),
    }
}

/// Most bytes read from one file when searching.
const MAX_SEARCH_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Search inside the workspace's design files and its settings files.
pub(crate) fn search_workspace(ui: &mut FerroSchemUi, root: &str, query: &str) {
    let base = Path::new(root);
    let mut names = list_design_files(base);
    for extra in [
        "ferroschem.toml",
        "ferroschem.yaml",
        "ferroschem.yml",
        "xschemrc",
    ] {
        if base.join(extra).is_file() {
            names.push(extra.to_owned());
        }
    }
    let texts: Vec<(String, String)> = names
        .into_iter()
        .filter_map(|rel| {
            let path = base.join(&rel);
            let small = fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_SEARCH_FILE_BYTES);
            let text = small.then(|| fs::read_to_string(&path).ok()).flatten()?;
            Some((rel, text))
        })
        .collect();
    let found = ferroschem_ui_egui::search_texts(
        query,
        texts
            .iter()
            .map(|(rel, text)| (rel.as_str(), text.as_str())),
    );
    ui.set_workspace_search(found);
}

/// A new local file is for this computer only: add it to the folder's `.gitignore` when
/// the folder has one and does not list it yet.
fn ignore_local_file(root: &Path, file: &str) {
    let ignore = root.join(".gitignore");
    let Ok(text) = fs::read_to_string(&ignore) else {
        return;
    };
    let name = file_name(file);
    if text.lines().any(|l| l.trim() == name) {
        return;
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(name);
    out.push('\n');
    // The setting is saved either way; a .gitignore we cannot update is left as it was.
    let _ = write_file(&ignore, out.as_bytes());
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Put the paths from Preferences > Tools into the lookup.
pub(crate) fn apply_tool_overrides(ui: &FerroSchemUi) {
    let layer: BTreeMap<Tool, String> = ui
        .workspace_ui
        .prefs
        .tool_overrides
        .iter()
        .filter_map(|(k, v)| Some((Tool::from_key(k)?, v.clone())))
        .collect();
    ferroschem_toolpaths::set_layer(Layer::Preferences, layer);
}

/// The picked program or folder for the tool named `key`.
pub(crate) fn browse_tool_path(
    ui: &mut FerroSchemUi,
    key: &str,
    pick: impl FnOnce(Tool) -> Option<PathBuf>,
) -> Result<(), String> {
    let tool = Tool::from_key(key).ok_or_else(|| format!("unknown tool `{key}`"))?;
    if let Some(path) = pick(tool) {
        ui.set_tool_override(key, Some(path.to_string_lossy().into_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
