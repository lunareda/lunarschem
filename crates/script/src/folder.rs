// SPDX-License-Identifier: GPL-3.0-or-later
//! The files of a workspace folder: listing them, changing them without leaving the folder, and
//! writing its settings. The desktop app and `lunarschem-cli serve` share it, so both show and do
//! the same.

use serde::{Deserialize, Serialize};

/// Folders the explorer never lists: build output, caches and version control.
pub const SKIPPED_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "build",
    "simulations",
    "simulation",
    "netlist",
    "__pycache__",
];

/// Most search hits kept; the list says when there were more.
pub const MAX_SEARCH_HITS: usize = 300;
/// Longest line shown for a hit, in characters.
const MAX_HIT_CHARS: usize = 160;

/// One line that matched a search inside the workspace's files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    /// The file, relative to the workspace.
    pub file: String,
    /// The line number, from 1.
    pub line: usize,
    pub text: String,
}

/// The result of searching inside the workspace's files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSearch {
    pub query: String,
    pub hits: Vec<SearchHit>,
    /// Files read.
    pub searched: usize,
    /// More lines matched than are kept.
    pub truncated: bool,
}

/// Search `files` (relative name and text) for `query`, ignoring case.
#[must_use]
pub fn search_texts<'a>(
    query: &str,
    files: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> WorkspaceSearch {
    let needle = query.trim().to_lowercase();
    let mut out = WorkspaceSearch {
        query: query.trim().to_owned(),
        ..WorkspaceSearch::default()
    };
    if needle.is_empty() {
        return out;
    }
    for (file, text) in files {
        out.searched += 1;
        for (index, line) in text.lines().enumerate() {
            if !line.to_lowercase().contains(&needle) {
                continue;
            }
            if out.hits.len() == MAX_SEARCH_HITS {
                out.truncated = true;
                return out;
            }
            let trimmed = line.trim();
            let text = if trimmed.chars().count() > MAX_HIT_CHARS {
                let cut: String = trimmed.chars().take(MAX_HIT_CHARS).collect();
                format!("{cut}\u{2026}")
            } else {
                trimmed.to_owned()
            };
            out.hits.push(SearchHit {
                file: file.to_owned(),
                line: index + 1,
                text,
            });
        }
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::fs;
    use std::path::{Component, Path, PathBuf};

    use lunarschem_files::write_file;

    use super::SKIPPED_DIRS;
    use crate::SessionState;

    /// Files the workspace explorer lists (designs, HDL, layouts, results, scripts, and SPICE/models).
    const WORKSPACE_EXTENSIONS: &[&str] = &[
        "sch", "sym", "lsch", "lsym", "fsch", "fsym", "v", "sv", "vh", "svh", "vhd", "vhdl", "gds",
        "gds2", "gdsii", "mag", "def", "lef", "tlef", "raw", "vcd", "fst", "lua", "tcl", "py",
        "cir", "sp", "spice", "lib", "va",
    ];
    const MAX_LISTED: usize = 4_000;
    const MAX_DEPTH: usize = 10;

    /// Resolve `rel` safely inside `root`, rejecting empty names, absolute paths, `..`,
    /// and any symlink ancestor that points outside `root`.
    pub fn resolve_inside_root(root: &Path, rel: &str) -> Result<PathBuf, String> {
        let canon_root = lunarschem_files::real_path(root)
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
        // The nearest part that is there says where the new folders and the file would be made.
        let there = target
            .ancestors()
            .find(|path| path.symlink_metadata().is_ok());
        let there = there.unwrap_or(&canon_root);
        let canon =
            lunarschem_files::real_path(there).map_err(|e| format!("{}: {e}", there.display()))?;
        if !canon.starts_with(&canon_root) {
            return Err(format!("path `{rel}` points outside workspace root"));
        }
        Ok(target)
    }

    /// All workspace files and subdirectories (including empty ones) under `root`, relative and sorted.
    pub fn list_workspace_entries(root: &Path) -> (Vec<String>, Vec<String>) {
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        walk(root, root, 0, &mut files, &mut dirs);
        files.sort();
        dirs.sort();
        (files, dirs)
    }

    fn walk(
        root: &Path,
        dir: &Path,
        depth: usize,
        files: &mut Vec<String>,
        dirs: &mut Vec<String>,
    ) {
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
                && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    WORKSPACE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())
                })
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

    /// Make the folder `rel` in `root`.
    pub fn create_dir(root: &Path, rel: &str) -> Result<(), String> {
        let target = resolve_inside_root(root, rel)?;
        if target.exists() {
            return Err(format!("`{rel}` already exists"));
        }
        fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))
    }

    /// Rename or move `old_rel` to `new_rel`. Returns both full paths.
    pub fn rename_entry(
        root: &Path,
        old_rel: &str,
        new_rel: &str,
    ) -> Result<(PathBuf, PathBuf), String> {
        let old_path = resolve_inside_root(root, old_rel)?;
        let new_path = resolve_inside_root(root, new_rel)?;
        if !old_path.exists() {
            return Err(format!("`{old_rel}` no longer exists"));
        }
        if new_path.exists() {
            return Err(format!("`{new_rel}` already exists"));
        }
        make_parent(&new_path)?;
        fs::rename(&old_path, &new_path).map_err(|e| format!("rename failed: {e}"))?;
        Ok((old_path, new_path))
    }

    /// Copy the file `src_rel` to `dst_rel`.
    pub fn duplicate_file(root: &Path, src_rel: &str, dst_rel: &str) -> Result<(), String> {
        let src_path = resolve_inside_root(root, src_rel)?;
        let dst_path = resolve_inside_root(root, dst_rel)?;
        if !src_path.is_file() {
            return Err(format!("`{src_rel}` is not a file"));
        }
        if dst_path.exists() {
            return Err(format!("`{dst_rel}` already exists"));
        }
        make_parent(&dst_path)?;
        fs::copy(&src_path, &dst_path).map_err(|e| format!("duplicate failed: {e}"))?;
        Ok(())
    }

    /// Delete the file or folder `rel`. One that is gone already is no error.
    pub fn delete_entry(root: &Path, rel: &str, is_dir: bool) -> Result<(), String> {
        let canon_root = lunarschem_files::real_path(root)
            .map_err(|e| format!("invalid workspace root {}: {e}", root.display()))?;
        let target = resolve_inside_root(&canon_root, rel)?;
        if target == canon_root {
            return Err("cannot delete the workspace root folder".to_owned());
        }
        if !target.exists() {
            return Ok(());
        }
        let deleted = if is_dir {
            fs::remove_dir_all(&target)
        } else {
            fs::remove_file(&target)
        };
        deleted.map_err(|e| format!("{}: {e}", target.display()))
    }

    /// Make the folder that `path` goes in.
    pub fn make_parent(path: &Path) -> Result<(), String> {
        match path.parent() {
            Some(parent) => {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))
            }
            None => Ok(()),
        }
    }

    /// Write `key` into the workspace's shared or local file (created when missing) and return
    /// the file's path.
    pub fn write_setting(
        root: &str,
        key: &str,
        value: Option<&serde_json::Value>,
        local: bool,
    ) -> Result<String, String> {
        let ws = crate::load_workspace(root, &crate::NativeVfs).map_err(|e| e.to_string())?;
        let (file, format, exists) = ws.settings_file(local);
        let text = if exists {
            fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?
        } else {
            String::new()
        };
        let out = crate::edit::set_in_text(&text, format, &file, key, value)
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
    pub fn save_session(root: &str, state: &SessionState) -> Result<(), String> {
        let Ok(ws) = crate::load_workspace(root, &crate::NativeVfs) else {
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

    /// Most bytes read from one file when searching.
    const MAX_SEARCH_FILE_BYTES: u64 = 4 * 1024 * 1024;

    /// The files a search of the workspace reads: those it lists, and its settings files.
    #[must_use]
    pub fn searched_files(root: &Path) -> Vec<String> {
        let mut names = list_workspace_entries(root).0;
        for extra in [
            "lunarschem.toml",
            "lunarschem.yaml",
            "lunarschem.yml",
            "ferroschem.toml",
            "xschemrc",
        ] {
            if root.join(extra).is_file() {
                names.push(extra.to_owned());
            }
        }
        names
    }

    /// The text of a file to search, unless it is not text or too large.
    #[must_use]
    pub fn read_searched(path: &Path) -> Option<String> {
        let small = fs::metadata(path).is_ok_and(|m| m.len() <= MAX_SEARCH_FILE_BYTES);
        small.then(|| fs::read_to_string(path).ok()).flatten()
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
}
