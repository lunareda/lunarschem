// SPDX-License-Identifier: GPL-3.0-or-later
//! File > Open Workspace, the workspace's file list, saving one setting into its files, and
//! the Preferences tool paths.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ferroschem_files::write_file;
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
pub(crate) fn open_workspace(ui: &mut FerroSchemUi, dir: &Path) -> Result<(), String> {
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
    Ok(())
}

/// Open a recent workspace, forgetting it when its folder is gone.
pub(crate) fn open_recent_workspace(ui: &mut FerroSchemUi, root: &str) -> Result<(), String> {
    if !Path::new(root).is_dir() {
        ui.forget_recent_workspace(root);
        return Err(format!("the workspace folder {root} is gone"));
    }
    open_workspace(ui, Path::new(root))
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
    let ws = ferroschem_script::load_workspace(root, &ferroschem_script::NativeVfs)
        .map_err(|e| e.to_string())?;
    let (file, format, exists) = ws.settings_file(local);
    let text = if exists {
        fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?
    } else {
        String::new()
    };
    let parsed = value.map(ferroschem_script::edit::parse_value);
    let out = ferroschem_script::edit::set_in_text(&text, format, &file, key, parsed.as_ref())
        .map_err(|e| e.to_string())?;
    write_file(Path::new(&file), out.as_bytes()).map_err(|e| format!("{file}: {e}"))?;
    if local && !exists {
        ignore_local_file(Path::new(root), &file);
    }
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
