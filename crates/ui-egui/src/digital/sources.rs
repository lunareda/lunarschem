// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL files in tabs of their own: opening, saving, closing, and what is kept for when
//! the app stops first.
//!
//! The text stays in [`crate::digital::state::DigitalUiState::files`], where checks and runs read it,
//! and a tab shows one of those files. Only a file in a tab can be edited, so whatever is unsaved has
//! a tab to ask about it. Saving goes through the host as for a layout
//! ([`crate::layout_checks::editing`]): a request with a `save_id`, then the answer.

use std::path::Path;

use lunarschem_engine::{FileStamp, text_fingerprint};
use serde::{Deserialize, Serialize};

use crate::app::LunarSchemUi;
use crate::app::file_tabs::{FileTab, FileTabKind};
use crate::app::saving::PendingReplace;
use crate::app::tabs::{PlatformRequest, file_name_from_path};
use crate::app::types::AppView;
use crate::components::panel::PanelId;
use crate::components::toast::Severity;
use crate::digital::actions::OpenedHdlFile;
use crate::digital::state::{DigitalFile, PendingSourceSave};
use crate::layout_checks::editing::SaveTo;

/// A source with changes that are in no file, for the host to keep in case the app stops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsavedSource {
    /// Its tab now. Another one shows it once it is recovered.
    #[serde(skip)]
    pub tab_id: u64,
    /// Its path in the project.
    pub path: String,
    pub disk_path: Option<String>,
    /// The file at `disk_path` as this text knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_disk: Option<FileStamp>,
    pub text: String,
}

/// What number `n` of the recovered copies of the file `path` is called, while the file itself is open
/// with other changes: `rtl/top (recovered).v`.
#[must_use]
pub fn recovered_name(path: &str, n: usize) -> String {
    let n = if n > 1 {
        format!(" {n}")
    } else {
        String::new()
    };
    with_stem_end(path, &format!(" (recovered{n})"))
}

/// `path` with `end` before its ending: `rtl/top` + `end` + `.v`.
pub(crate) fn with_stem_end(path: &str, end: &str) -> String {
    let name = file_name_from_path(path);
    let (stem, ending) = match name.rfind('.').filter(|&dot| dot > 0) {
        Some(dot) => path.split_at(path.len() - name.len() + dot),
        None => (path, ""),
    };
    format!("{stem}{end}{ending}")
}

impl LunarSchemUi {
    /// The source tab in use: the one in front, or the one beside it.
    #[must_use]
    pub fn front_source(&self) -> Option<u64> {
        // A panel drawn for another document has nothing to do with the tab in front.
        if self.loan.is_some() {
            return None;
        }
        self.file_in_use()
            .and_then(|id| self.file_tab(id))
            .filter(|tab| tab.source().is_some())
            .map(FileTab::id)
    }

    /// The file tab `id` shows, when it is a source.
    #[must_use]
    pub fn source_file(&self, id: u64) -> Option<&DigitalFile> {
        self.digital.file_by_id(self.file_tab(id)?.source()?)
    }

    pub(crate) fn source_file_mut(&mut self, id: u64) -> Option<&mut DigitalFile> {
        let file = self.file_tab(id)?.source()?;
        self.digital.file_by_id_mut(file)
    }

    fn stamp_of(&self, path: Option<&str>) -> Option<FileStamp> {
        self.layout_tool_host.0.as_ref()?.stamp(path?)
    }

    /// Put `files` among the sources, without a tab. Returns where each one is, first to last, and
    /// reports those that were refused.
    fn add_sources(&mut self, files: Vec<OpenedHdlFile>, in_project: bool) -> Vec<usize> {
        let mut added = Vec::new();
        let mut problems = Vec::new();
        for file in files {
            let on_disk = self.stamp_of(file.disk_path.as_deref());
            match self.digital.add_file(&file.path, file.text, file.disk_path) {
                Ok(index) => {
                    if in_project {
                        self.digital.give_path(index, &file.path);
                    }
                    if let Some(open) = self.digital.files.get_mut(index) {
                        open.in_project |= in_project;
                        open.elsewhere &= !in_project;
                        // Newer text that waits for Reload is not what this text knows.
                        if open.disk_text.is_none() {
                            open.on_disk = on_disk;
                        }
                    }
                    added.push(index);
                }
                Err(e) => problems.push(e),
            }
        }
        if !problems.is_empty() {
            self.report_error(problems.join("; "));
        }
        added
    }

    /// Open the files the host read, each in a tab of its own, and show the first.
    pub fn deliver_hdl_files(&mut self, files: Vec<OpenedHdlFile>) {
        let added = self.add_sources(files, false);
        for &index in added.iter().rev() {
            self.open_source(index);
        }
        if let Some((path, line)) = self.digital.pending_reveal.take() {
            self.show_source_line(&path, line);
        }
        self.load_project_beside();
    }

    /// The host read the project's sources. They are listed in the Digital panel, and open in a tab
    /// when they are picked there.
    pub fn deliver_hdl_project(&mut self, files: Vec<OpenedHdlFile>) {
        let active = self.digital.active;
        let added = self.add_sources(files, true);
        if let Some(run) = self.digital.run_when_read {
            self.digital.active = active;
            if run.tab_id == self.active_tab_id {
                self.lend_sources();
                if run.corners {
                    self.trigger_run_corners();
                } else {
                    self.trigger_run_sim_direct();
                }
            }
            self.digital.run_when_read = None;
            return;
        }
        if std::mem::take(&mut self.digital.project_beside) {
            self.digital.active = active;
            return;
        }
        if let Some(&first) = added.first() {
            self.digital.active = first;
        }
        self.view = AppView::Workspace;
        self.open_panel(PanelId::Digital);
        if let Some((path, line)) = self.digital.pending_reveal.take() {
            self.show_source_line(&path, line);
        }
    }

    /// Show the source at `index` in its tab, which is opened when it has none.
    pub fn open_source(&mut self, index: usize) {
        let Some(file) = self.digital.files.get(index) else {
            return;
        };
        if self.has_source_tab(file.id) || self.room_for_file_tab() {
            self.open_changed_source(index);
        }
    }

    fn has_source_tab(&self, file: u64) -> bool {
        self.file_tabs.iter().any(|tab| tab.source() == Some(file))
    }

    /// Show the source at `index` in a tab, also when no more tabs could be opened by hand: its text was
    /// changed, and changes without a tab could not be saved.
    pub(crate) fn open_changed_source(&mut self, index: usize) {
        let Some(file) = self.digital.files.get(index) else {
            return;
        };
        let (id, name, path) = (file.id, file.file_name().to_owned(), file.disk_path.clone());
        let open = self.file_tabs.iter().find(|tab| tab.source() == Some(id));
        let tab = match open.map(FileTab::id) {
            Some(tab) => tab,
            None => self.add_file_tab(name, path, FileTabKind::Source(id)),
        };
        self.show_file_tab(tab);
    }

    /// Start a new Verilog testbench in a tab.
    pub fn new_hdl_file(&mut self) {
        match self.digital.new_file() {
            Ok(index) => self.open_source(index),
            Err(e) => self.report_error(e),
        }
    }

    /// Show `line` (from 1) of the source `path` names. `false` when it is not among the sources.
    pub fn show_source_line(&mut self, path: &str, line: u32) -> bool {
        let Some(index) = self.digital.find_file(path) else {
            return false;
        };
        // First, as the place in the text belongs to the side that is in use then.
        self.open_source(index);
        self.digital.reveal_line(path, line)
    }

    /// The file at `disk_path` changed on disk. `false` when it is not among the sources.
    pub fn source_changed_on_disk(&mut self, disk_path: &str, text: String) -> bool {
        let on_disk = self.stamp_of(Some(disk_path));
        if !self.digital.changed_on_disk(disk_path, text) {
            return false;
        }
        let files = &mut self.digital.files;
        for file in files
            .iter_mut()
            .filter(|f| f.disk_path.as_deref() == Some(disk_path) && f.disk_text.is_none())
        {
            file.on_disk = on_disk;
        }
        true
    }

    /// Take the disk's newer text of source `id`, dropping its edits.
    pub(crate) fn reload_source(&mut self, id: u64) {
        let on_disk = self.stamp_of(self.source_file(id).and_then(|f| f.disk_path.as_deref()));
        if let Some(file) = self.source_file_mut(id)
            && let Some(text) = file.disk_text.take()
        {
            file.text.clone_from(&text);
            file.saved = text;
            file.on_disk = on_disk;
        }
    }

    /// Save source `id` to its file, or to one the user picks when it has none.
    pub(crate) fn save_source(&mut self, id: u64, close: bool, to: SaveTo) {
        let Some(file) = self.source_file(id) else {
            return;
        };
        let path = file.disk_path.clone().filter(|_| to != SaveTo::Picked);
        let now = self.stamp_of(path.as_deref());
        let changed = file.disk_text.is_some() || (file.on_disk.is_some() && now != file.on_disk);
        if path.is_some() && changed && to == SaveTo::Its {
            self.pending_replace = Some(PendingReplace {
                tab_id: id,
                files: vec![file.file_name().to_owned()],
                close,
                save_as: true,
                picked: None,
                stored: false,
            });
            return;
        }
        let (suggested_name, text) = (file.file_name().to_owned(), file.text.clone());
        self.write_source(id, close, path, suggested_name, text);
    }

    /// Save source `id` to the file `path`, which the user named.
    pub(crate) fn save_source_at(&mut self, id: u64, close: bool, path: String) {
        let Some(text) = self.source_file(id).map(|file| file.text.clone()) else {
            return;
        };
        let name = file_name_from_path(&path).to_owned();
        self.write_source(id, close, Some(path), name, text);
    }

    fn write_source(
        &mut self,
        id: u64,
        close: bool,
        path: Option<String>,
        suggested_name: String,
        text: String,
    ) {
        let save_id = self.next_save_id;
        self.next_save_id = self.next_save_id.saturating_add(1);
        self.digital.saves.insert(
            id,
            PendingSourceSave {
                save_id,
                close,
                text: text.clone(),
            },
        );
        self.platform_requests.push(PlatformRequest::SaveSource {
            save_id,
            tab_id: id,
            path,
            suggested_name,
            text,
        });
    }

    /// The host wrote `save_id` to `disk_path`, which is `path` in the project. Changes made since
    /// stay unsaved, and keep the tab open.
    pub fn finish_source_save(&mut self, tab_id: u64, save_id: u64, path: &str, disk_path: &str) {
        let on_disk = self.stamp_of(Some(disk_path));
        let Some(saved) = self.take_source_save(tab_id, save_id) else {
            return;
        };
        let Some(id) = self.file_tab(tab_id).and_then(FileTab::source) else {
            return;
        };
        // The file it replaced, if that was among the sources too, is this one now. One of another project
        // can have the same path there, and is another file.
        let replaced: Vec<u64> = self
            .digital
            .files
            .iter()
            .filter(|f| f.id != id && f.disk_path.as_deref() == Some(disk_path))
            .map(|f| f.id)
            .collect();
        for other in replaced {
            let tab = self.file_tabs.iter().find(|t| t.source() == Some(other));
            if let Some(tab) = tab.map(FileTab::id) {
                self.close_file_tab(tab);
            }
            self.digital.remove_file(other);
        }
        let root = self.workspace_ui.root.as_deref();
        let in_use = root.is_none_or(|root| Path::new(disk_path).strip_prefix(root).is_ok());
        let Some(index) = self.digital.files.iter().position(|f| f.id == id) else {
            return;
        };
        // One from outside the project does not take a name from it.
        let longer = (!in_use)
            .then(|| {
                self.digital
                    .name_with_folder(path, Some(disk_path), Some(id))
            })
            .flatten();
        let path = longer.unwrap_or_else(|| path.to_owned());
        self.digital.give_path(index, &path);
        let Some(file) = self.digital.files.get_mut(index) else {
            return;
        };
        file.disk_path = Some(disk_path.to_owned());
        file.on_disk = on_disk;
        file.disk_text = None;
        file.saved = saved.text;
        let modified = file.is_dirty();
        if let Some(tab) = self.file_tab_mut(tab_id) {
            tab.path = Some(disk_path.to_owned());
            file_name_from_path(disk_path).clone_into(&mut tab.name);
        }
        if saved.close && !modified {
            self.close_file_tab(tab_id);
        }
    }

    /// The browser was handed `save_id` as a download called `name`. It does not say whether the
    /// file arrived, so the tab stays open.
    pub fn finish_source_download(&mut self, tab_id: u64, save_id: u64, name: &str) {
        let Some(saved) = self.take_source_save(tab_id, save_id) else {
            return;
        };
        if let Some(file) = self.source_file_mut(tab_id) {
            file.saved = saved.text;
            let note = if saved.close {
                format!("Downloaded {name}. Check the file, then close the tab.")
            } else {
                format!("Downloaded {name}")
            };
            self.toasts.push(Severity::Info, note);
        }
    }

    /// Save `save_id` was cancelled or failed. The source stays open and changed.
    pub fn abandon_source_save(&mut self, tab_id: u64, save_id: u64) {
        let _ = self.take_source_save(tab_id, save_id);
    }

    pub(crate) fn take_source_save(
        &mut self,
        tab_id: u64,
        save_id: u64,
    ) -> Option<PendingSourceSave> {
        let saves = &mut self.digital.saves;
        if saves.get(&tab_id)?.save_id != save_id {
            return None;
        }
        saves.remove(&tab_id)
    }

    /// The tab of source `file` was closed: its unsaved edits are given up. A project's source stays
    /// in the list; one that was only opened goes.
    pub(crate) fn source_tab_closed(&mut self, tab_id: u64, file: u64) {
        self.digital.saves.remove(&tab_id);
        let Some(open) = self.digital.file_by_id_mut(file) else {
            return;
        };
        if !open.in_project || open.elsewhere {
            self.digital.remove_file(file);
            return;
        }
        if let Some(text) = open.disk_text.take() {
            open.saved = text;
        }
        open.text.clone_from(&open.saved);
    }

    /// The sources with changes that are in no file.
    #[must_use]
    pub fn unsaved_sources(&self) -> Vec<UnsavedSource> {
        self.file_tabs
            .iter()
            .filter_map(|tab| Some((tab, self.source_file(tab.id())?)))
            .filter(|(_, file)| file.is_dirty())
            .map(|(tab, file)| UnsavedSource {
                tab_id: tab.id(),
                path: file.path.clone(),
                disk_path: file.disk_path.clone(),
                on_disk: file.on_disk,
                text: file.text.clone(),
            })
            .collect()
    }

    /// Changes with every edit of a source that is not saved.
    #[must_use]
    pub fn unsaved_sources_key(&self) -> Vec<(u64, String)> {
        let sources = self.unsaved_sources().into_iter();
        sources
            .map(|source| (source.tab_id, text_fingerprint(&source.text)))
            .collect()
    }

    /// Open what was kept of an unsaved source, as unsaved, over `saved`, what its file holds now. When the
    /// file is open with other changes, it opens beside it as a file of its own.
    ///
    /// # Errors
    /// When it cannot be among the sources.
    pub fn recover_source(
        &mut self,
        kept: UnsavedSource,
        saved: Option<String>,
    ) -> Result<(), String> {
        let files = &self.digital.files;
        let open = files
            .iter()
            .find(|f| match (&f.disk_path, &kept.disk_path) {
                (Some(open), Some(kept)) => open == kept,
                _ => f.path == kept.path,
            });
        if open.is_some_and(|f| f.is_dirty() && f.text == kept.text) {
            return Ok(());
        }
        let copy = open.is_some_and(DigitalFile::is_dirty).then(|| {
            let mut names = (1..).map(|n| recovered_name(&kept.path, n));
            names.find(|name| files.iter().all(|f| f.path != *name))
        });
        let index = match copy.flatten() {
            Some(name) => self.digital.add_file(&name, String::new(), None)?,
            None => {
                let saved = saved.unwrap_or_default();
                let disk_path = kept.disk_path.clone();
                self.digital.add_file(&kept.path, saved, disk_path)?
            }
        };
        if let Some(file) = self.digital.files.get_mut(index) {
            file.text = kept.text;
            // What the file was when the work on it began: saving asks if it changed since.
            file.on_disk = kept.on_disk.filter(|_| file.disk_path.is_some());
        }
        self.open_changed_source(index);
        self.load_project_beside();
        Ok(())
    }

    /// Save the file tab `id`, a layout or a source.
    pub(crate) fn save_file_tab(&mut self, id: u64, close: bool, to: SaveTo) {
        if self.source_file(id).is_some() {
            self.save_source(id, close, to);
        } else {
            self.save_layout(id, close, to);
        }
    }

    /// The layout or source in front, which Save acts on instead of the document behind it.
    pub(crate) fn front_editable_file(&self) -> Option<u64> {
        self.front_layout().or_else(|| self.front_source())
    }
}
