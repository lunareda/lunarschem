// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving a document through the host, and closing its tab once that worked.
//!
//! A save is a request and, later, an answer. Each request has a `save_id`, and
//! the host answers it with [`LunarSchemUi::finish_save`] (written) or
//! [`LunarSchemUi::abandon_save`] (cancelled or failed). Only the newest save of
//! a document counts, and only a written one can close its tab. A host that
//! never answers leaves the tab open and changed. A browser download, which
//! nothing confirms, is answered with [`LunarSchemUi::finish_download`]. A host
//! that finds a file changed by another program since it was read or written here
//! writes nothing and asks with [`LunarSchemUi::ask_to_replace`].
//!
//! A tab's file holds its top sheet. Each subcircuit sheet edited by descending
//! is saved to its own file, as xschem does: a save carries those sheets in
//! `sheets`, and once the host has written them all they read as saved too.

use lunarschem_core::Document;
use lunarschem_engine::{FileStamp, Session};
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::browser_saves::{sheet_params, with_design_ending};
use crate::app::tabs::{
    PlatformRequest, TabSlot, current_native_name, file_name_from_path, infer_export_format,
};
use crate::app::workspace_ui::WorkspaceDialogState;
use crate::components::toast::Severity;
use crate::layout_checks::editing::SaveTo;
use crate::workspace::NewFileKind;

/// One edited subcircuit sheet to save to its own file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetFile {
    /// The name the hierarchy refers to the sheet by, such as `subcell.sch`. The
    /// host saves it to the file it was loaded from, found by this name.
    pub name: String,
    /// `xschem` or `native`, by the name's extension.
    pub format: String,
    pub text: String,
}

/// The newest save of one document still waiting for the host's answer.
#[derive(Debug, Clone)]
pub(crate) struct PendingSave {
    save_id: u64,
    /// Which document the tab held, and in which state, when Save was pressed.
    generation: u64,
    revision: u64,
    /// The subcircuit sheets the save carries.
    sheets: Vec<String>,
    /// Close the tab once this save is written.
    pub(crate) close: bool,
    /// The file picked by Save As, when the save had to wait for an answer after that.
    picked: Option<String>,
}

/// The question whether to save over files that another program changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingReplace {
    pub tab_id: u64,
    /// The names of the changed files.
    pub files: Vec<String>,
    /// Close the tab once it is saved.
    pub close: bool,
    /// Another file can be picked instead. A subcircuit sheet has only its own.
    pub save_as: bool,
    /// The file already picked by Save As for the design itself.
    pub picked: Option<String>,
    /// The file is a design kept in the browser that only has the same name.
    pub stored: bool,
}

/// Put a sheet or symbol into `session`; `unsaved` says that its edits are in no file.
pub(crate) fn register_sheet(session: &mut Session, sheet: &SheetFile, unsaved: bool) {
    let lower = sheet.name.to_ascii_lowercase();
    let command = if [".sym", ".lsym", ".fsym"]
        .iter()
        .any(|e| lower.ends_with(e))
    {
        "lib.register_symbol"
    } else {
        "lib.register_schematic"
    };
    let _ = session.execute(command, &sheet_params(sheet, unsaved));
}

impl LunarSchemUi {
    /// Session and source path of `tab_id`, active or not.
    pub(crate) fn tab_document(&self, tab_id: u64) -> Option<(&Session, Option<&str>)> {
        if self.active_tab_id == tab_id {
            return Some((&self.session, self.source_path.as_deref()));
        }
        self.tabs.iter().find_map(|slot| match slot {
            TabSlot::Inactive(tab) if tab.id == tab_id => {
                Some((&tab.session, tab.source_path.as_deref()))
            }
            _ => None,
        })
    }

    /// The document in front and its state: it changes with every edit, another sheet and another tab.
    pub(crate) const fn document_shown(&self) -> (u64, u64, u64) {
        let session = &self.session;
        (
            self.active_tab_id,
            session.document_generation(),
            session.document_revision(),
        )
    }

    /// Session of `tab_id`, active or not, to change.
    pub(crate) fn tab_session_mut(&mut self, tab_id: u64) -> Option<&mut Session> {
        if self.active_tab_id == tab_id {
            return Some(&mut self.session);
        }
        self.tabs.iter_mut().find_map(|slot| match slot {
            TabSlot::Inactive(tab) if tab.id == tab_id => Some(&mut tab.session),
            _ => None,
        })
    }

    /// The subcircuit sheets of `tab_id` whose edits are in no file.
    ///
    /// # Errors
    /// The tab is gone, or the session's answer is not the expected list.
    pub fn unsaved_sheets(&mut self, tab_id: u64) -> Result<Vec<SheetFile>, String> {
        let session = self
            .tab_session_mut(tab_id)
            .ok_or_else(|| format!("tab {tab_id} no longer exists"))?;
        let list = session
            .execute("doc.sheets.unsaved", &Value::Null)
            .map_err(|e| e.to_string())?;
        let field = |sheet: &Value, key: &str| {
            sheet
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("doc.sheets.unsaved returned a sheet without `{key}`"))
        };
        list.as_array()
            .ok_or_else(|| "doc.sheets.unsaved returned no list".to_owned())?
            .iter()
            .map(|sheet| {
                Ok(SheetFile {
                    name: field(sheet, "name")?,
                    format: field(sheet, "format")?,
                    text: field(sheet, "text")?,
                })
            })
            .collect()
    }

    /// Mark `tab_id` as cleanly saved (optionally updating its path and display filename).
    pub fn mark_tab_saved(&mut self, tab_id: u64, path: Option<String>) -> bool {
        if self.active_tab_id == tab_id {
            self.saved_entry = self.session.top_history_id();
            if let Some(p) = path {
                let name = file_name_from_path(&p).to_owned();
                // The file holds the top sheet: a child shown keeps its name.
                self.session.set_top_document_name(Some(name.clone()));
                self.source_path = Some(p.clone());
                self.record_recent(p, name);
            }
            return true;
        }
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot
                && tab.id == tab_id
            {
                tab.saved_entry = tab.session.top_history_id();
                if let Some(p) = path {
                    let name = file_name_from_path(&p).to_owned();
                    tab.session.set_top_document_name(Some(name.clone()));
                    tab.source_path = Some(p.clone());
                    self.record_recent(p, name);
                }
                return true;
            }
        }
        false
    }

    /// Save the active tab to its existing `source_path`, or fall back to [`Self::request_save_as`].
    ///
    /// A layout or source tab in front is saved instead ([`Self::save_file_tab`]).
    pub fn request_save(&mut self) {
        if let Some(id) = self.front_editable_file() {
            self.save_file_tab(id, false, SaveTo::Its);
            return;
        }
        self.save_tab(self.active_tab_id, false);
    }

    /// Enqueue [`PlatformRequest::SaveFileAsDialog`] for the active tab.
    pub fn request_save_as(&mut self) {
        if let Some(id) = self.front_editable_file() {
            self.save_file_tab(id, false, SaveTo::Picked);
            return;
        }
        self.save_tab_as(self.active_tab_id, false);
    }

    /// Save `tab_id` without switching to it, and close it if `close` and the
    /// host reports that the file was written.
    ///
    /// Works at any level of the hierarchy: the top sheet goes to the tab's
    /// file and each edited subcircuit sheet to its own.
    pub(crate) fn save_tab(&mut self, tab_id: u64, close: bool) {
        if self.file_tab(tab_id).is_some() {
            self.save_file_tab(tab_id, close, SaveTo::Its);
            return;
        }
        self.write_tab(tab_id, close, None, false);
    }

    /// Save the document of `tab_id` to the file `picked`, or to its own. `replace` writes over
    /// files that another program changed.
    fn write_tab(&mut self, tab_id: u64, close: bool, picked: Option<String>, replace: bool) {
        let Some((_, source_path)) = self.tab_document(tab_id) else {
            return;
        };
        let Some(path) = picked.clone().or_else(|| source_path.map(str::to_owned)) else {
            self.save_tab_as(tab_id, close);
            return;
        };
        let format = infer_export_format(&path).to_owned();
        let exported = self
            .export_tab_text(tab_id, &format)
            .and_then(|text| Ok((text, self.unsaved_sheets(tab_id)?)));
        match exported {
            Ok((text, sheets)) => {
                if let Some(save_id) = self.begin_save(tab_id, close, picked, &sheets) {
                    self.platform_requests.push(PlatformRequest::SaveFile {
                        save_id,
                        tab_id,
                        path,
                        format,
                        text,
                        sheets,
                        replace,
                    });
                }
            }
            Err(err) => {
                // An older save must not close a document that just failed to save.
                self.pending_saves.remove(&tab_id);
                self.report_error(err);
            }
        }
    }

    fn save_tab_as(&mut self, tab_id: u64, close: bool) {
        if self.refuse_save_as_below_top(tab_id) {
            return;
        }
        let sheets = match self.unsaved_sheets(tab_id) {
            Ok(sheets) => sheets,
            Err(err) => {
                self.pending_saves.remove(&tab_id);
                self.report_error(err);
                return;
            }
        };
        let Some((session, _)) = self.tab_document(tab_id) else {
            return;
        };
        let is_symbol = matches!(session.document, Document::Symbol(_));
        let default_name = if is_symbol {
            "Untitled.lsym"
        } else {
            "Untitled.lsch"
        };
        let suggested_name =
            current_native_name(session.document_name.as_deref().unwrap_or(default_name));
        if let Some(save_id) = self.begin_save(tab_id, close, None, &sheets) {
            self.platform_requests
                .push(PlatformRequest::SaveFileAsDialog {
                    save_id,
                    tab_id,
                    suggested_name,
                    is_symbol,
                    sheets,
                });
        }
    }

    /// Refuse Save As for `tab_id` while it shows a subcircuit, and say why.
    ///
    /// Save As names the tab's file, which holds the top sheet; asked inside a
    /// child it would read as naming the child. Plain Save works there.
    fn refuse_save_as_below_top(&mut self, tab_id: u64) -> bool {
        let below_top = self
            .tab_document(tab_id)
            .is_some_and(|(session, _)| !session.hier_path().is_empty());
        if below_top {
            // An older save must not close a document that was not saved now.
            self.pending_saves.remove(&tab_id);
            self.toasts.push(
                Severity::Warning,
                "Go up to the top sheet to choose where to save this document.",
            );
        }
        below_top
    }

    /// Record a new save of `tab_id`, replacing any earlier one.
    fn begin_save(
        &mut self,
        tab_id: u64,
        close: bool,
        picked: Option<String>,
        sheets: &[SheetFile],
    ) -> Option<u64> {
        let (session, _) = self.tab_document(tab_id)?;
        let save_id = self.next_save_id;
        let pending = PendingSave {
            save_id,
            generation: session.document_generation(),
            revision: session.document_revision(),
            sheets: sheets.iter().map(|sheet| sheet.name.clone()).collect(),
            close,
            picked,
        };
        self.next_save_id = self.next_save_id.saturating_add(1);
        self.pending_saves.insert(tab_id, pending);
        Some(save_id)
    }

    /// Take the record of `save_id`, if it is still the newest save of `tab_id`.
    fn take_save(&mut self, tab_id: u64, save_id: u64) -> Option<PendingSave> {
        if self.pending_saves.get(&tab_id)?.save_id != save_id {
            return None;
        }
        self.pending_saves.remove(&tab_id)
    }

    /// The host wrote `save_id`; `path` is the file chosen by Save As.
    ///
    /// Returns `false`, changing nothing, when the answer no longer applies: a
    /// newer save was requested, or the document was closed or replaced. A
    /// document edited since Save was pressed stays open and changed.
    pub fn finish_save(&mut self, tab_id: u64, save_id: u64, path: Option<String>) -> bool {
        let Some(pending) = self.take_save(tab_id, save_id) else {
            return false;
        };
        let Some((session, _)) = self.tab_document(tab_id) else {
            return false;
        };
        if session.document_generation() != pending.generation {
            return false;
        }
        let unchanged = session.document_revision() == pending.revision;
        self.mark_tab_saved(tab_id, path.or(pending.picked));
        if !unchanged {
            self.mark_tab_changed(tab_id);
            return true;
        }
        if let Some(session) = self.tab_session_mut(tab_id)
            && let Err(err) =
                session.execute("doc.sheets.mark_saved", &json!({ "names": pending.sheets }))
        {
            self.report_error(err.to_string());
        }
        self.file_saved(tab_id);
        // Only a tab whose every sheet is in a file closes.
        let saved = self
            .tab_summaries()
            .iter()
            .any(|tab| tab.id == tab_id && !tab.dirty);
        if pending.close
            && saved
            && let Some(index) = self.find_tab_index_by_id(tab_id)
        {
            self.close_tab(index);
        }
        true
    }

    /// The host handed `save_id` to the browser as a download called `name`.
    ///
    /// The tab counts as saved, as for [`Self::finish_save`], but stays open:
    /// the browser does not say whether the file arrived.
    pub fn finish_download(&mut self, tab_id: u64, save_id: u64, name: String) -> bool {
        if let Some(pending) = self.pending_saves.get_mut(&tab_id)
            && pending.save_id == save_id
        {
            pending.close = false;
        }
        let children = self
            .pending_saves
            .get(&tab_id)
            .filter(|p| p.save_id == save_id)
            .map(|p| p.sheets.clone())
            .unwrap_or_default();
        let notice = if children.is_empty() {
            format!(
                "Downloaded {}. Check the file, then close the tab.",
                file_name_from_path(&name)
            )
        } else {
            format!(
                "Downloaded {} with {}. Check the files, then close the tab.",
                file_name_from_path(&name),
                children.join(", ")
            )
        };
        let applied = self.finish_save(tab_id, save_id, Some(name));
        if applied {
            self.toasts.push(Severity::Info, notice);
        }
        applied
    }

    /// The save `save_id` was cancelled or failed: the tab stays as it is. The
    /// host reports the error, if there was one.
    pub fn abandon_save(&mut self, tab_id: u64, save_id: u64) {
        let _ = self.take_save(tab_id, save_id);
    }

    /// Save `save_id` would replace files that another program changed, and wrote nothing: ask
    /// the user first. `files` are their names. `picked` is the file chosen by Save As, if that is
    /// where the design goes; `save_as` offers to choose one.
    pub fn ask_to_replace(
        &mut self,
        tab_id: u64,
        save_id: u64,
        files: Vec<String>,
        save_as: bool,
        picked: Option<String>,
    ) {
        let Some((close, known)) = self.take_any_save(tab_id, save_id) else {
            return;
        };
        // One question at a time: closing the next tab is asked about after this one.
        if let Some(next) = self.pending_tab_close.take() {
            self.tab_close_queue.insert(0, next.tab_id);
        }
        self.pending_replace = Some(PendingReplace {
            tab_id,
            files,
            close,
            save_as,
            picked: picked.or(known),
            stored: false,
        });
    }

    /// Take the record of `save_id` of a document, source or layout, if it is still the newest:
    /// whether it closes the tab, and the file picked for it.
    pub(crate) fn take_any_save(
        &mut self,
        tab_id: u64,
        save_id: u64,
    ) -> Option<(bool, Option<String>)> {
        if let Some(save) = self.take_save(tab_id, save_id) {
            return Some((save.close, save.picked));
        }
        if let Some(save) = self.take_source_save(tab_id, save_id) {
            return Some((save.close, None));
        }
        let close = self.take_layout_save(tab_id, save_id)?;
        Some((close, None))
    }

    /// Ask for the folder and name in the workspace for save `save_id`, which has no file yet.
    /// The host calls it when it has no file dialog of its own; a new save follows the answer.
    pub fn ask_save_name(&mut self, tab_id: u64, save_id: u64, suggested_name: &str) {
        let Some(root) = self.workspace_ui.root.clone() else {
            return;
        };
        let Some((close, _)) = self.take_any_save(tab_id, save_id) else {
            return;
        };
        let kind = if self.source_file(tab_id).is_some() {
            NewFileKind::Verilog
        } else {
            NewFileKind::Schematic
        };
        // Beside the file it has now, when that is in the workspace.
        let now = match self.file_tab(tab_id) {
            Some(tab) => tab.path.clone(),
            None => self
                .tab_document(tab_id)
                .and_then(|(_, path)| path.map(str::to_owned)),
        };
        let beside = now.as_deref().and_then(|path| {
            let rel = path.strip_prefix(root.as_str())?.strip_prefix('/')?;
            Some(rel.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned())
        });
        let dir = match beside {
            Some(dir) => dir,
            None if self.file_tab(tab_id).is_some_and(|t| t.layout().is_some()) => String::new(),
            None => crate::workspace::panel::default_subdir(self, kind),
        };
        self.workspace_ui.dialog = Some(WorkspaceDialogState::SaveAs {
            root,
            tab_id,
            close,
            dir,
            name: suggested_name.to_owned(),
        });
    }

    /// Save `tab_id` to the file `path` that the user named in the dialog.
    pub(crate) fn save_named(&mut self, tab_id: u64, close: bool, path: String) {
        if self.source_file(tab_id).is_some() {
            self.save_source_at(tab_id, close, path);
        } else if self.file_tab(tab_id).is_some() {
            self.save_layout_at(tab_id, close, path);
        } else {
            let path = if self.saves_in_browser() {
                let symbol = self
                    .tab_document(tab_id)
                    .is_some_and(|(session, _)| matches!(session.document, Document::Symbol(_)));
                with_design_ending(&path, symbol)
            } else {
                path
            };
            self.write_tab(tab_id, close, Some(path), false);
        }
    }

    /// Whether the user is asked if a save may write over files that changed.
    #[must_use]
    pub const fn asks_to_replace(&self) -> bool {
        self.pending_replace.is_some()
    }

    /// Carry on with the save that waited for an answer about changed files.
    pub(crate) fn save_after_question(&mut self, pending: PendingReplace, to: SaveTo) {
        let PendingReplace { tab_id, close, .. } = pending;
        if self.file_tab(tab_id).is_some() {
            self.save_file_tab(tab_id, close, to);
        } else if to == SaveTo::Picked {
            self.save_tab_as(tab_id, close);
        } else {
            self.write_tab(tab_id, close, pending.picked, to == SaveTo::Over);
        }
    }

    /// The file the subcircuit sheet `name` of `tab_id` was loaded from.
    #[must_use]
    pub fn sheet_source(&self, tab_id: u64, name: &str) -> Option<&str> {
        let (session, _) = self.tab_document(tab_id)?;
        session.sheet_sources.get(name).map(String::as_str)
    }

    /// What the file at `path` looked like when `tab_id` last read or wrote it.
    #[must_use]
    pub fn known_file(&self, tab_id: u64, path: &str) -> Option<FileStamp> {
        let (session, _) = self.tab_document(tab_id)?;
        session.known_files.get(path).copied()
    }

    /// The document of `tab_id` goes with the file at `path` as it was at `stamp`.
    pub fn note_file(&mut self, tab_id: u64, path: &str, stamp: Option<FileStamp>) {
        if let Some(session) = self.tab_session_mut(tab_id) {
            match stamp {
                Some(stamp) => session.known_files.insert(path.to_owned(), stamp),
                None => session.known_files.remove(path),
            };
        }
    }

    /// The host wrote `text` to the file at `path` for `tab_id`: it was as `before` and is as
    /// `now`. Other tabs that use the sheet as a subcircuit take it over, so that a testbench
    /// runs with the circuit just saved in the tab beside it. `is_path` says whether a tab's
    /// name for a file is this one.
    pub fn note_sheet_written(
        &mut self,
        tab_id: u64,
        path: &str,
        text: &str,
        (before, now): (Option<FileStamp>, Option<FileStamp>),
        is_path: impl Fn(&str) -> bool,
    ) {
        let others: Vec<u64> = self
            .tab_summaries()
            .iter()
            .map(|tab| tab.id)
            .filter(|&id| id != tab_id)
            .collect();
        for id in others {
            let Some(session) = self.tab_session_mut(id) else {
                continue;
            };
            let sheets: Vec<(String, String)> = session
                .sheet_sources
                .iter()
                .filter(|(_, source)| is_path(source))
                .map(|(name, source)| (name.clone(), source.clone()))
                .collect();
            for (name, source) in sheets {
                // A tab with work of its own on the sheet keeps it, and is asked when it is
                // saved. So is the tab that has the file itself open.
                if before.is_none()
                    || session.known_files.get(&source).copied() != before
                    || session.is_sheet_in_use(&name)
                {
                    continue;
                }
                let registered = session.execute(
                    "lib.register_schematic",
                    &json!({ "name": name, "text": text }),
                );
                if registered.is_ok()
                    && let Some(now) = now
                {
                    session.known_files.insert(source, now);
                }
            }
        }
        self.note_file(tab_id, path, now);
    }

    /// No history entry matches the file, so the tab reads as changed.
    pub(crate) fn mark_tab_changed(&mut self, tab_id: u64) {
        if self.active_tab_id == tab_id {
            self.saved_entry = None;
            return;
        }
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot
                && tab.id == tab_id
            {
                tab.saved_entry = None;
            }
        }
    }
}
