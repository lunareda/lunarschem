// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving in a browser that lets no page write a file (ADR 0008).
//!
//! Some browsers have no file dialog for a page to save with. There Save keeps the design, with every
//! subcircuit sheet of its own, in the browser's storage under its name, and **Download a Copy** hands it
//! out as a file. The host decides where it runs with [`LunarSchemUi::file_host`].

use serde_json::json;

use crate::app::LunarSchemUi;
use crate::app::saving::{PendingReplace, SheetFile};
use crate::app::tabs::{PlatformRequest, TabSlot, file_name_from_path};
use crate::app::workspace_ui::WorkspaceDialogState;
use crate::components::toast::Severity;

/// Where the host saves a design.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileHost {
    /// Files on a computer.
    #[default]
    Disk,
    /// Files, through a browser that lets a page write them.
    Browser,
    /// The browser's storage, because this browser lets no page write a file.
    BrowserStorage,
}

impl LunarSchemUi {
    /// Whether Save keeps a design in the browser's storage.
    #[must_use]
    pub fn saves_in_browser(&self) -> bool {
        self.file_host == FileHost::BrowserStorage
    }

    /// Whether the File menu has Download a Copy.
    #[must_use]
    pub(crate) fn offers_download(&self) -> bool {
        self.file_host != FileHost::Disk
    }

    /// Hand out the document in front as a file; with sheets of its own, as a zip of all of them. It stays
    /// as saved or changed as it was.
    pub fn download_copy(&mut self) {
        // A layout or source is a download already when it is saved.
        if self.front_editable_file().is_some() {
            self.request_save();
            return;
        }
        let tab_id = self.active_tab_id;
        let summaries = self.tab_summaries();
        let Some(tab) = summaries.iter().find(|tab| tab.id == tab_id) else {
            return;
        };
        let title = file_name_from_path(&tab.file_title);
        let name = if title.contains('.') {
            title.to_owned()
        } else {
            crate::app::tabs::current_native_name(title)
        };
        let format = crate::app::tabs::infer_export_format(&name).to_owned();
        let text = match self.export_tab_text(tab_id, &format) {
            Ok(text) => text,
            Err(err) => return self.report_error(err),
        };
        let sheets = self.sheets_of_tab(tab_id);
        let (name, bytes) = if sheets.is_empty() {
            (name, text.into_bytes())
        } else {
            let folder = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            let mut files = vec![(format!("{folder}/{name}"), text.as_bytes())];
            let sheets = sheets.iter();
            files.extend(sheets.map(|s| (format!("{folder}/{}", s.name), s.text.as_bytes())));
            match lunarschem_sim::extmodel::write_zip(&files) {
                Ok(zip) => (format!("{folder}.zip"), zip),
                Err(err) => return self.report_error(err.to_string()),
            }
        };
        self.toasts
            .push(Severity::Info, format!("Downloaded {name}."));
        self.platform_requests
            .push(PlatformRequest::DownloadCopy { name, bytes });
    }

    /// The subcircuit sheets and symbols that the design of `tab_id` has itself, as their files hold them.
    #[must_use]
    pub fn sheets_of_tab(&self, tab_id: u64) -> Vec<SheetFile> {
        let Some((session, _)) = self.tab_document(tab_id) else {
            return Vec::new();
        };
        let sheets = session.sheets_of_design().into_iter();
        sheets
            .map(|(name, format, text)| SheetFile {
                name,
                format: format.to_owned(),
                text,
            })
            .collect()
    }

    /// Give the design of `tab_id` the sheets that were stored with it.
    pub fn restore_sheets_of_tab(&mut self, tab_id: u64, sheets: &[SheetFile]) {
        if let Some(session) = self.tab_session_mut(tab_id) {
            for sheet in sheets {
                super::saving::register_sheet(session, sheet, false);
            }
        }
        self.sync_from_revision();
    }

    /// The host has `save_id` in the browser's storage under `name`. `first` says that it did not have
    /// this design there before.
    ///
    /// Returns `false`, changing nothing, when the answer no longer applies, as [`Self::finish_save`].
    pub fn finish_browser_save(
        &mut self,
        tab_id: u64,
        save_id: u64,
        name: &str,
        first: bool,
    ) -> bool {
        if !self.finish_save(tab_id, save_id, Some(name.to_owned())) {
            return false;
        }
        if let Some(entry) = self.recent_docs.iter_mut().find(|e| e.id == name) {
            entry.in_browser = true;
        }
        let note = if first {
            "Saved in this browser. The browser can delete it when you have not been here for a while: \
             File > Download a Copy gives you a file to keep."
        } else {
            "Saved in this browser."
        };
        self.toasts.push(Severity::Success, note);
        true
    }

    /// Ask for the name to keep save `save_id` under in the browser. A new save follows the answer.
    pub fn ask_browser_name(&mut self, tab_id: u64, save_id: u64, suggested_name: &str) {
        let Some((close, _)) = self.take_any_save(tab_id, save_id) else {
            return;
        };
        self.workspace_ui.dialog = Some(WorkspaceDialogState::SaveAs {
            root: String::new(),
            tab_id,
            close,
            dir: String::new(),
            name: suggested_name.to_owned(),
        });
    }

    /// The browser holds another design called `name`, and nothing was stored for save `save_id`: ask
    /// whether to replace that one.
    pub fn ask_to_replace_stored(&mut self, tab_id: u64, save_id: u64, name: &str) {
        self.ask_to_replace(
            tab_id,
            save_id,
            vec![name.to_owned()],
            true,
            Some(name.to_owned()),
        );
        if let Some(PendingReplace { stored, .. }) = &mut self.pending_replace {
            *stored = true;
        }
    }

    /// The design `name` is no longer in the browser's storage: a tab that holds it has unsaved work.
    pub fn stored_design_deleted(&mut self, name: &str) {
        self.remove_recent(name);
        let is_it = |path: Option<&str>| path == Some(name);
        let mut tabs = Vec::new();
        if is_it(self.source_path.as_deref()) {
            tabs.push(self.active_tab_id);
        }
        tabs.extend(self.tabs.iter().filter_map(|slot| match slot {
            TabSlot::Inactive(tab) if is_it(tab.source_path.as_deref()) => Some(tab.id),
            _ => None,
        }));
        for tab_id in tabs {
            self.mark_tab_changed(tab_id);
        }
    }

    /// Take a recent file off the list. One that is kept in the browser is deleted with it, so that is
    /// asked first.
    pub(crate) fn remove_recent_or_ask(&mut self, id: &str) {
        let stored = self.recent_docs.iter().find(|e| e.id == id && e.in_browser);
        if let Some(entry) = stored {
            self.workspace_ui.dialog = Some(WorkspaceDialogState::DeleteStored {
                id: entry.id.clone(),
                name: entry.name.clone(),
            });
        } else {
            self.remove_recent(id);
        }
    }
}

/// `name` with the ending of a design file, for one typed without.
pub(crate) fn with_design_ending(name: &str, is_symbol: bool) -> String {
    let lower = name.to_ascii_lowercase();
    let endings = [".lsch", ".sch", ".fsch", ".lsym", ".sym", ".fsym"];
    if endings.iter().any(|end| lower.ends_with(end)) {
        name.to_owned()
    } else if is_symbol {
        format!("{name}.lsym")
    } else {
        format!("{name}.lsch")
    }
}

/// The parameters of `lib.register_symbol` and `lib.register_schematic` for `sheet`.
pub(crate) fn sheet_params(sheet: &SheetFile, unsaved: bool) -> serde_json::Value {
    json!({ "name": sheet.name, "text": sheet.text, "unsaved": unsaved })
}
