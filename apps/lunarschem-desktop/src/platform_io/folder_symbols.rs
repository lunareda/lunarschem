// SPDX-License-Identifier: GPL-3.0-or-later
//! The component picker's view of the disk: the symbols in the workspace's folders and beside
//! the open sheet, and what becomes of a loaded one when its file is renamed or deleted.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lunarschem_ui_egui::LunarSchemUi;
use lunarschem_ui_egui::workspace::WorkspaceFileKind;

use super::design_files::{design_search_dirs, read_bounded_utf8};

/// Most symbol files read for the picker.
const MAX_FOLDER_SYMBOLS: usize = 500;

/// What the picker's list was read for: the tab, its file, and the listing of the workspace.
type Listed = (u64, Option<String>, u64);

/// Reads the symbols on disk when the component picker opens, and again when the design in
/// front or the workspace's files change while it is open.
#[derive(Debug, Default)]
pub(crate) struct FolderSymbols {
    listed: Option<Listed>,
}

impl FolderSymbols {
    /// Returns whether the picker's list was read, and has to be drawn again.
    pub(crate) fn update(&mut self, ui: &mut LunarSchemUi, lib_dirs: &[PathBuf]) -> bool {
        if !ui.component_picker.open {
            self.listed = None;
            return false;
        }
        let now = (
            ui.active_tab_id(),
            ui.source_path.clone(),
            ui.workspace_ui.files_revision,
        );
        if self.listed.as_ref() == Some(&now) {
            return false;
        }
        self.listed = Some(now);
        list(ui, lib_dirs);
        true
    }
}

fn list(ui: &mut LunarSchemUi, lib_dirs: &[PathBuf]) {
    let workspace = ui.workspace_ui.root.as_deref().map(Path::new);
    let Some(sheet) = ui
        .source_path
        .clone()
        .map(PathBuf::from)
        .or_else(|| Some(workspace?.join("unsaved")))
    else {
        return;
    };
    let search = design_search_dirs(ui, &sheet, lib_dirs);
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in search.dirs() {
        dirs.push(real(dir));
    }
    let mut symbols = BTreeMap::new();
    let mut read = 0;
    for file in symbol_files(ui, &sheet) {
        // The name a sheet here uses for the file, unless another file answers to it first.
        let name = dirs.iter().find_map(|dir| {
            let name = file.strip_prefix(dir).ok()?;
            let name = name.to_string_lossy().replace('\\', "/");
            (search.find(&name).map(|found| real(&found)).as_deref() == Some(file.as_path()))
                .then_some(name)
        });
        let Some(name) = name else {
            continue;
        };
        if read == MAX_FOLDER_SYMBOLS {
            break;
        }
        read += 1;
        if let Ok(text) = read_bounded_utf8(&file) {
            symbols.insert(name, text);
        }
    }
    ui.set_folder_symbols(&symbols);
}

/// The symbol files beside `sheet` and in the workspace's folders, each once.
fn symbol_files(ui: &LunarSchemUi, sheet: &Path) -> Vec<PathBuf> {
    let beside = sheet
        .parent()
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    let main = ui.workspace_ui.root.iter();
    let main = main.map(|root| (root, &ui.workspace_ui.files));
    let extra = ui.workspace_ui.extra_folders.iter();
    let inside = main
        .chain(extra.map(|folder| (&folder.root, &folder.files)))
        .flat_map(|(root, files)| files.iter().map(move |file| Path::new(root).join(file)));
    let mut seen = BTreeSet::new();
    beside
        .chain(inside)
        .filter(|path| {
            WorkspaceFileKind::classify(&path.to_string_lossy()) == WorkspaceFileKind::Symbol
                && path.is_file()
        })
        .map(|path| real(&path))
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

fn real(path: &Path) -> PathBuf {
    lunarschem_files::real_path(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Forget the loaded symbol of the file at `old`, or those of the folder at `old`, now that it
/// has another name or is gone. The picker finds a renamed one on disk.
pub(super) fn forget(ui: &mut LunarSchemUi, old: &Path, is_dir: bool) {
    if !is_dir && WorkspaceFileKind::classify(&old.to_string_lossy()) != WorkspaceFileKind::Symbol {
        return;
    }
    ui.forget_symbols(|name| names(old, is_dir, Path::new(name)));
}

/// Whether a sheet's `name` for a symbol can mean the file at `old`, or a file in the folder.
fn names(old: &Path, is_dir: bool, name: &Path) -> bool {
    if is_dir {
        let folders = name.ancestors().skip(1);
        folders
            .filter(|folder| !folder.as_os_str().is_empty())
            .any(|folder| old.ends_with(folder))
    } else {
        old.ends_with(name)
    }
}

#[cfg(test)]
mod tests;
