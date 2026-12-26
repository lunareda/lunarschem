// SPDX-License-Identifier: GPL-3.0-or-later
//! File > Open Workspace, the workspace's file list, saving one setting into its files, and
//! the Preferences tool paths.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use lunarschem_files::write_file;
use lunarschem_script::SessionState;
use lunarschem_toolpaths::{Layer, Tool};
use lunarschem_ui_egui::workspace::WorkspaceFileKind;
use lunarschem_ui_egui::{LunarSchemUi, Severity};

pub(crate) mod ops;

/// Files the workspace explorer lists (designs, HDL, layouts, results, scripts, and SPICE/models).
const WORKSPACE_EXTENSIONS: &[&str] = &[
    "sch", "sym", "lsch", "lsym", "fsch", "fsym", "v", "sv", "vh", "svh", "vhd", "vhdl", "gds",
    "gds2", "gdsii", "mag", "def", "lef", "tlef", "raw", "vcd", "fst", "lua", "tcl", "py", "cir",
    "sp", "spice", "lib", "va",
];
/// Folders never listed: build output, caches and version control.
const SKIPPED_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "build",
    "simulations",
    "simulation",
    "netlist",
    "__pycache__",
];
const MAX_LISTED: usize = 4_000;
const MAX_DEPTH: usize = 10;

/// Open `dir` as the window's workspace. A tab holding a file from elsewhere is left alone:
/// the workspace opens in a new tab.
pub(crate) fn open_workspace(
    ui: &mut LunarSchemUi,
    dir: &Path,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    let root = lunarschem_files::real_path(dir)
        .map_err(|e| format!("cannot open {}: {e}", dir.display()))?;
    let root_str = lunarschem_script::normalize_dir(&root.to_string_lossy());
    if let Some((prev_root, state)) = ui.workspace_open_files()
        && prev_root != root_str
    {
        let _ = save_session(&prev_root, &state);
    }
    let elsewhere = ui
        .source_path
        .as_deref()
        .map(|p| lunarschem_files::real_path(p).unwrap_or_else(|_| PathBuf::from(p)))
        .is_some_and(|p| !p.starts_with(&root));
    if elsewhere {
        ui.open_new_tab();
    }
    ui.session
        .open_workspace(&root)
        .map_err(|e| e.to_string())?;
    let (files, dirs) = list_workspace_entries(&root);
    ui.workspace_opened_with_dirs(&root_str, files, dirs);
    for extra in ui.saved_extra_folders() {
        let extra_path = PathBuf::from(&extra);
        if extra_path.is_dir() {
            let _ = add_workspace_folder(ui, &extra_path);
        }
    }
    reopen_saved_files(ui, lib_dirs);
    Ok(())
}

/// Attach an additional workspace/project folder to the multi-root explorer.
pub(crate) fn add_workspace_folder(ui: &mut LunarSchemUi, dir: &Path) -> Result<(), String> {
    let canon = lunarschem_files::real_path(dir)
        .map_err(|e| format!("cannot open {}: {e}", dir.display()))?;
    if !canon.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    let (files, dirs) = list_workspace_entries(&canon);
    let root = lunarschem_script::normalize_dir(&canon.to_string_lossy());
    ui.attach_workspace_folder(root, files, dirs);
    Ok(())
}

/// Re-scan `root` (or the primary + all attached folders when `None`).
pub(crate) fn refresh_workspace_files(ui: &mut LunarSchemUi, root: Option<&str>) {
    let targets: Vec<String> = match root {
        Some(r) => vec![r.to_owned()],
        None => {
            let mut list: Vec<String> = ui.workspace_ui.root.iter().cloned().collect();
            list.extend(ui.workspace_ui.extra_folders.iter().map(|e| e.root.clone()));
            list
        }
    };
    for r in targets {
        let path = Path::new(&r);
        if path.is_dir() {
            let (files, dirs) = list_workspace_entries(path);
            ui.refresh_workspace_files(&r, files, dirs);
        }
    }
}

/// Re-scan whichever open workspace root contains `saved_path`.
pub(crate) fn refresh_if_inside_workspace(ui: &mut LunarSchemUi, saved_path: &Path) {
    let canon_saved =
        lunarschem_files::real_path(saved_path).unwrap_or_else(|_| saved_path.to_path_buf());
    let mut roots: Vec<String> = ui.workspace_ui.root.iter().cloned().collect();
    roots.extend(ui.workspace_ui.extra_folders.iter().map(|e| e.root.clone()));
    for root in roots {
        let canon_root =
            lunarschem_files::real_path(&root).unwrap_or_else(|_| PathBuf::from(&root));
        if canon_saved.starts_with(&canon_root) {
            let (files, dirs) = list_workspace_entries(&canon_root);
            ui.refresh_workspace_files(&root, files, dirs);
        }
    }
}

/// Open the files the workspace had open when it was last closed. A file that is gone is
/// skipped; one that fails to load is reported and the rest still open.
fn reopen_saved_files(ui: &mut LunarSchemUi, lib_dirs: &[PathBuf]) {
    let mut opened = false;
    for path in ui.workspace_saved_files() {
        let path = PathBuf::from(path);
        if !path.is_file() {
            continue;
        }
        let kind = WorkspaceFileKind::classify(&path.to_string_lossy());
        let result = if kind == WorkspaceFileKind::Model {
            // As the workspace opens it, not to import it.
            super::hdl_files::open_picked(ui, &[path])
        } else {
            super::open_any_file(ui, &path, lib_dirs)
        };
        match result {
            Ok(()) => opened = true,
            Err(err) => ui.report_error(err),
        }
    }
    if opened {
        ui.view = lunarschem_ui_egui::AppView::Workspace;
    }
}

/// Open a recent workspace, forgetting it when its folder is gone.
pub(crate) fn open_recent_workspace(
    ui: &mut LunarSchemUi,
    root: &str,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    if !Path::new(root).is_dir() {
        ui.forget_recent_workspace(root);
        return Err(format!("the workspace folder {root} is gone"));
    }
    open_workspace(ui, Path::new(root), lib_dirs)
}

/// All workspace files and subdirectories (including empty ones) under `root`, relative and sorted.
pub(crate) fn list_workspace_entries(root: &Path) -> (Vec<String>, Vec<String>) {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    walk(root, root, 0, &mut files, &mut dirs);
    files.sort();
    dirs.sort();
    (files, dirs)
}

fn walk(root: &Path, dir: &Path, depth: usize, files: &mut Vec<String>, dirs: &mut Vec<String>) {
    if depth > MAX_DEPTH || files.len() >= MAX_LISTED {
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
                if let Ok(rel) = path.strip_prefix(root) {
                    let parts: Vec<String> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    if !parts.is_empty() && dirs.len() < MAX_LISTED {
                        dirs.push(parts.join("/"));
                    }
                }
                walk(root, &path, depth + 1, files, dirs);
            }
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| WORKSPACE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
            && let Ok(rel) = path.strip_prefix(root)
        {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            files.push(parts.join("/"));
            if files.len() >= MAX_LISTED {
                return;
            }
        }
    }
}

/// Write one setting into the workspace at `root`, then reopen it in the active tab so
/// the change applies. Changed tool paths are asked about again.
pub(crate) fn save_setting(
    ui: &mut LunarSchemUi,
    root: &str,
    key: &str,
    value: Option<&str>,
    local: bool,
) -> Result<(), String> {
    if key.is_empty() {
        return Err("type the setting's name, for example pdk.corner".to_owned());
    }
    let parsed = value.map(lunarschem_script::edit::parse_value);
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
    let ws = lunarschem_script::load_workspace(root, &lunarschem_script::NativeVfs)
        .map_err(|e| e.to_string())?;
    let (file, format, exists) = ws.settings_file(local);
    let text = if exists {
        fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?
    } else {
        String::new()
    };
    let out = lunarschem_script::edit::set_in_text(&text, format, &file, key, value)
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
    let Ok(ws) = lunarschem_script::load_workspace(root, &lunarschem_script::NativeVfs) else {
        // The folder is gone or its file no longer reads: nothing to keep.
        return Ok(());
    };
    if ws.local.session == *state {
        return Ok(());
    }
    if state.is_empty() {
        if ws.local.session != SessionState::default() {
            write_setting(root, "session", None, true)?;
        }
        return Ok(());
    }
    let mut value = serde_json::json!({ "open": state.open, "active": state.active });
    if !state.runs.is_empty()
        && let Some(obj) = value.as_object_mut()
    {
        obj.insert("runs".to_owned(), serde_json::json!(state.runs));
    }
    write_setting(root, "session", Some(&value), true).map(|_| ())
}

/// When the app closes: keep the window's workspace's open files.
pub(crate) fn save_session_on_exit(ui: &LunarSchemUi) -> Result<(), String> {
    match ui.workspace_open_files() {
        Some((root, state)) => save_session(&root, &state),
        None => Ok(()),
    }
}

/// Most bytes read from one file when searching.
const MAX_SEARCH_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Search inside the workspace's design files and its settings files.
pub(crate) fn search_workspace(ui: &mut LunarSchemUi, root: &str, query: &str) {
    let base = Path::new(root);
    let mut names = list_workspace_entries(base).0;
    for extra in [
        "lunarschem.toml",
        "lunarschem.yaml",
        "lunarschem.yml",
        "ferroschem.toml",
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
            // A source is searched as it is on screen.
            let mut open = ui.digital.files.iter();
            let open = open.find(|f| f.disk_path.as_deref().map(Path::new) == Some(&path));
            if let Some(open) = open {
                return Some((rel, open.text.clone()));
            }
            let small = fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_SEARCH_FILE_BYTES);
            let text = small.then(|| fs::read_to_string(&path).ok()).flatten()?;
            Some((rel, text))
        })
        .collect();
    let found = lunarschem_ui_egui::search_texts(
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
pub(crate) fn apply_tool_overrides(ui: &LunarSchemUi) {
    let layer: BTreeMap<Tool, String> = ui
        .workspace_ui
        .prefs
        .tool_overrides
        .iter()
        .filter_map(|(k, v)| Some((Tool::from_key(k)?, v.clone())))
        .collect();
    lunarschem_toolpaths::set_layer(Layer::Preferences, layer);
}

/// The picked program or folder for the tool named `key`.
pub(crate) fn browse_tool_path(
    ui: &mut LunarSchemUi,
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
