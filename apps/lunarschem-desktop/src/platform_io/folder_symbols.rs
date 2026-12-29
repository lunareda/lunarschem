// SPDX-License-Identifier: GPL-3.0-or-later
//! The component picker's view of the disk: the symbols in the workspace's folders and beside
//! the open sheet, and what becomes of a loaded one when its file is renamed or deleted.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use lunarschem_files::AssetSearch;
use lunarschem_ui_egui::LunarSchemUi;
use lunarschem_ui_egui::workspace::WorkspaceFileKind;

use super::design_files::{design_search_dirs, read_bounded_utf8};

/// Most symbol files read for the picker.
const MAX_FOLDER_SYMBOLS: usize = 500;

/// What the picker's list was read for: the tab, its file, and the listing of the workspace.
type Listed = (u64, Option<String>, u64);

/// The text of each symbol file, by the name a sheet uses for it.
type Files = BTreeMap<String, String>;

/// Reads the symbols on disk when the component picker opens, and again when the design in
/// front or the workspace's files change while it is open. The files are read in a thread: a
/// slow disk or a virus scanner can take seconds for a large project.
#[derive(Debug, Default)]
pub(crate) struct FolderSymbols {
    listed: Option<Listed>,
    reading: Option<Receiver<Files>>,
}

impl FolderSymbols {
    /// Returns whether the picker got a new list, and has to be drawn again. `wake` is called
    /// from the thread when there is one to collect.
    pub(crate) fn update(
        &mut self,
        ui: &mut LunarSchemUi,
        lib_dirs: &[PathBuf],
        wake: impl FnOnce() + Send + 'static,
    ) -> bool {
        if !ui.component_picker.open {
            *self = Self::default();
            return false;
        }
        let now = (
            ui.active_tab_id(),
            ui.source_path.clone(),
            ui.workspace_ui.files_revision,
        );
        if self.listed.as_ref() != Some(&now) {
            self.listed = Some(now);
            // An answer for what was in front before is not collected any more.
            self.reading = Places::of(ui, lib_dirs).and_then(|places| places.start(wake));
        }
        let Some(files) = self.reading.as_ref().map(Receiver::try_recv) else {
            return false;
        };
        if matches!(files, Err(TryRecvError::Empty)) {
            return false;
        }
        self.reading = None;
        let Ok(files) = files else {
            return false;
        };
        ui.set_folder_symbols(&files);
        true
    }
}

/// Where the symbols are looked for.
struct Places {
    /// The open sheet, or where a new one would be.
    sheet: PathBuf,
    search: AssetSearch,
    /// The files the workspace lists.
    listed: Vec<PathBuf>,
}

impl Places {
    fn of(ui: &LunarSchemUi, lib_dirs: &[PathBuf]) -> Option<Self> {
        let workspace = &ui.workspace_ui;
        let sheet = ui
            .source_path
            .as_ref()
            .map(PathBuf::from)
            .or_else(|| Some(Path::new(workspace.root.as_deref()?).join("unsaved")))?;
        let main = workspace.root.iter().map(|root| (root, &workspace.files));
        let extra = workspace.extra_folders.iter();
        let listed = main
            .chain(extra.map(|folder| (&folder.root, &folder.files)))
            .flat_map(|(root, files)| files.iter().map(move |file| Path::new(root).join(file)))
            .filter(|path| is_symbol(path))
            .collect();
        Some(Self {
            search: design_search_dirs(ui, &sheet, lib_dirs),
            sheet,
            listed,
        })
    }

    fn start(self, wake: impl FnOnce() + Send + 'static) -> Option<Receiver<Files>> {
        let (send, receive) = channel();
        let read = move || {
            if send.send(self.read()).is_ok() {
                wake();
            }
        };
        let thread = std::thread::Builder::new().name("folder-symbols".to_owned());
        thread.spawn(read).ok().map(|_| receive)
    }

    fn read(&self) -> Files {
        let dirs: Vec<PathBuf> = self.search.dirs().into_iter().map(real).collect();
        let mut symbols = Files::new();
        for file in self.files() {
            if symbols.len() == MAX_FOLDER_SYMBOLS {
                break;
            }
            // The name a sheet here uses for the file, unless another file answers to it first.
            let name = dirs.iter().find_map(|dir| {
                let name = file.strip_prefix(dir).ok()?;
                let name = name.to_string_lossy().replace('\\', "/");
                let found = self.search.find(&name).map(|found| real(&found));
                (found.as_deref() == Some(file.as_path())).then_some(name)
            });
            if let Some(name) = name
                && let Ok(text) = read_bounded_utf8(&file)
            {
                symbols.insert(name, text);
            }
        }
        symbols
    }

    /// The symbol files beside the sheet and in the workspace's folders, each once.
    fn files(&self) -> Vec<PathBuf> {
        let beside = self
            .sheet
            .parent()
            .and_then(|dir| std::fs::read_dir(dir).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| is_symbol(path));
        let mut seen = BTreeSet::new();
        beside
            .chain(self.listed.iter().cloned())
            .filter(|path| path.is_file())
            .map(|path| real(&path))
            .filter(|path| seen.insert(path.clone()))
            .collect()
    }
}

fn is_symbol(path: &Path) -> bool {
    WorkspaceFileKind::classify(&path.to_string_lossy()) == WorkspaceFileKind::Symbol
}

fn real(path: &Path) -> PathBuf {
    lunarschem_files::real_path(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Forget the loaded symbol of the file at `old`, or those of the folder at `old`, now that it
/// has another name or is gone. The picker finds a renamed one on disk.
pub(super) fn forget(ui: &mut LunarSchemUi, old: &Path, is_dir: bool) {
    if !is_dir && !is_symbol(old) {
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
