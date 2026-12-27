// SPDX-License-Identifier: GPL-3.0-or-later
//! The symbol libraries of this computer, sent whole: the browser searches and draws them itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lunarschem_engine::{LibraryProvider, NativeLibraryProvider, Session, builtin_pdk_packs};
use serde_json::{Value, json};

use super::ServeState;
use super::workspace_api::shown;

/// Text of all libraries together, about ten times the SKY130 one.
const MAX_LIBRARY_BYTES: usize = 24 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// The libraries the desktop app shows for the workspace at `root`: the PDKs, the workspace's
/// library folders and `extra`.
pub(super) fn provider(root: &Path, extra: &[PathBuf]) -> NativeLibraryProvider {
    let mut dirs = extra.to_vec();
    let mut session = Session::new();
    let own = match session.open_workspace(root) {
        Ok(_) => session.resolve_project_lib_dirs(root),
        Err(_) => Vec::new(),
    };
    dirs.extend(if own.is_empty() {
        vec![root.to_path_buf()]
    } else {
        own
    });
    // The PDK packs that the desktop app downloaded.
    let prefs = lunarschem_toolpaths::desktop_prefs_path();
    if let Some(base) = prefs.as_deref().and_then(Path::parent) {
        let packs = builtin_pdk_packs().iter();
        dirs.extend(
            packs
                .map(|pack| (base.join("pdks").join(pack.id), pack.pdk_name))
                .filter(|(dir, pdk)| dir.join(pdk).is_dir())
                .map(|(dir, _)| dir),
        );
    }
    NativeLibraryProvider::discover_for(&dirs, session.project_config().pdk.name.as_deref())
}

/// The folders that hold the PDKs `provider` found.
pub(super) fn pdk_folders(provider: &NativeLibraryProvider) -> Vec<PathBuf> {
    let env = provider.pdk_environment();
    let mut folders: Vec<PathBuf> = env
        .vars
        .get("PDK_ROOT")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    for folder in env.other_roots.values().map(PathBuf::from) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// Every library with the text of its symbols and scripts. `workspace_only` leaves out the PDKs,
/// which do not change while the page is open.
pub(super) fn read(state: &ServeState, workspace_only: bool) -> Value {
    let provider = provider(&state.root, &state.lib_dirs);
    let mut left = MAX_LIBRARY_BYTES;
    let mut libraries = Vec::new();
    for library in provider.libraries() {
        let Some(root) = library.root_path.as_deref().map(Path::new) else {
            continue;
        };
        if workspace_only && !root.starts_with(&state.root) {
            continue;
        }
        let mut symbols = BTreeMap::new();
        for entry in provider.entries() {
            if entry.library == library.name
                && let Some(text) = read_file(&root.join(&entry.id), &mut left)
            {
                symbols.insert(entry.id.as_str(), text);
            }
        }
        let mut schematics = BTreeMap::new();
        for id in symbols.keys() {
            // The sheet of a cell, for looking inside it.
            let Some((stem, _)) = id.rsplit_once('.') else {
                continue;
            };
            for ending in ["sch", "lsch", "fsch"] {
                let id = format!("{stem}.{ending}");
                if let Some(text) = read_file(&root.join(&id), &mut left) {
                    schematics.insert(id, text);
                }
            }
        }
        libraries.push(json!({
            "name": library.name,
            "kind": library.kind,
            "symbols": symbols,
            "schematics": schematics,
        }));
    }
    let env = provider.pdk_environment();
    let vars: BTreeMap<_, _> = env
        .vars
        .iter()
        .map(|(name, value)| (name.clone(), shown(Path::new(value))))
        .collect();
    json!({
        "libraries": libraries,
        "pdk": { "vars": vars, "model_dirs": env.model_dirs, "other_roots": env.other_roots },
        "complete": left > 0,
    })
}

fn read_file(path: &Path, left: &mut usize) -> Option<String> {
    let size = std::fs::metadata(path).ok().filter(|m| m.is_file())?.len();
    if size > MAX_FILE_BYTES {
        return None;
    }
    if size as usize > *left {
        *left = 0;
        return None;
    }
    *left -= size as usize;
    std::fs::read_to_string(path).ok()
}
