// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving a document through the host, and closing its tab once that worked.
//!
//! A save is a request and, later, an answer. Each request has a `save_id`, and
//! the host answers it with [`FerroSchemUi::finish_save`] (written) or
//! [`FerroSchemUi::abandon_save`] (cancelled or failed). Only the newest save of
//! a document counts, and only a written one can close its tab. A host that
//! never answers leaves the tab open and changed. A browser download, which
//! nothing confirms, is answered with [`FerroSchemUi::finish_download`].

use ferroschem_core::Document;
use ferroschem_engine::Session;

use crate::app::FerroSchemUi;
use crate::app::tabs::{PlatformRequest, TabSlot, file_name_from_path, infer_export_format};
use crate::components::toast::Severity;

/// The newest save of one document still waiting for the host's answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingSave {
    save_id: u64,
    /// Which document the tab held, and in which state, when Save was pressed.
    generation: u64,
    revision: u64,
    /// Close the tab once this save is written.
    pub(crate) close: bool,
}

impl FerroSchemUi {
    /// Session and source path of `tab_id`, active or not.
    fn tab_document(&self, tab_id: u64) -> Option<(&Session, Option<&str>)> {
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

    /// Mark `tab_id` as cleanly saved (optionally updating its path and display filename).
    pub fn mark_tab_saved(&mut self, tab_id: u64, path: Option<String>) -> bool {
        if self.active_tab_id == tab_id {
            self.saved_entry = self.session.top_history_id();
            if let Some(p) = path {
                let name = file_name_from_path(&p).to_owned();
                self.session.document_name = Some(name.clone());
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
                    tab.session.document_name = Some(name.clone());
                    tab.source_path = Some(p.clone());
                    self.record_recent(p, name);
                }
                return true;
            }
        }
        false
    }

    /// Save the active tab to its existing `source_path`, or fall back to [`Self::request_save_as`].
    pub fn request_save(&mut self) {
        self.save_tab(self.active_tab_id, false);
    }

    /// Enqueue [`PlatformRequest::SaveFileAsDialog`] for the active tab.
    pub fn request_save_as(&mut self) {
        self.save_tab_as(self.active_tab_id, false);
    }

    /// Save `tab_id` without switching to it, and close it if `close` and the
    /// host reports that the file was written.
    pub(crate) fn save_tab(&mut self, tab_id: u64, close: bool) {
        if self.refuse_save_below_top(tab_id) {
            return;
        }
        let Some((_, source_path)) = self.tab_document(tab_id) else {
            return;
        };
        let Some(path) = source_path.map(str::to_owned) else {
            self.save_tab_as(tab_id, close);
            return;
        };
        let format = infer_export_format(&path).to_owned();
        match self.export_tab_text(tab_id, &format) {
            Ok(text) => {
                if let Some(save_id) = self.begin_save(tab_id, close) {
                    self.platform_requests.push(PlatformRequest::SaveFile {
                        save_id,
                        tab_id,
                        path,
                        format,
                        text,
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
        if self.refuse_save_below_top(tab_id) {
            return;
        }
        let Some((session, _)) = self.tab_document(tab_id) else {
            return;
        };
        let is_symbol = matches!(session.document, Document::Symbol(_));
        let default_name = if is_symbol {
            "Untitled.fsym"
        } else {
            "Untitled.fsch"
        };
        let suggested_name = session
            .document_name
            .clone()
            .unwrap_or_else(|| default_name.to_owned());
        if let Some(save_id) = self.begin_save(tab_id, close) {
            self.platform_requests
                .push(PlatformRequest::SaveFileAsDialog {
                    save_id,
                    tab_id,
                    suggested_name,
                    is_symbol,
                });
        }
    }

    /// Refuse to save `tab_id` while it shows a subcircuit, and say why.
    ///
    /// Saving there wrote the child sheet over the parent's file. Until each
    /// sheet is saved to its own file, saving works only on the top sheet.
    fn refuse_save_below_top(&mut self, tab_id: u64) -> bool {
        let below_top = self
            .tab_document(tab_id)
            .is_some_and(|(session, _)| !session.hier_path().is_empty());
        if below_top {
            // An older save must not close a document that was not saved now.
            self.pending_saves.remove(&tab_id);
            self.toasts.push(
                Severity::Warning,
                "Go up to the top sheet to save this document.",
            );
        }
        below_top
    }

    /// Record a new save of `tab_id`, replacing any earlier one.
    fn begin_save(&mut self, tab_id: u64, close: bool) -> Option<u64> {
        let (session, _) = self.tab_document(tab_id)?;
        let pending = PendingSave {
            save_id: self.next_save_id,
            generation: session.document_generation(),
            revision: session.document_revision(),
            close,
        };
        self.next_save_id = self.next_save_id.saturating_add(1);
        self.pending_saves.insert(tab_id, pending);
        Some(pending.save_id)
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
        // Inside a subcircuit only that sheet was written, not its parents.
        let at_top = session.hier_path().is_empty();
        self.mark_tab_saved(tab_id, path);
        if !unchanged {
            self.mark_tab_changed(tab_id);
        } else if pending.close
            && at_top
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
        let notice = format!(
            "Downloaded {}. Check the file, then close the tab.",
            file_name_from_path(&name)
        );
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

    /// No history entry matches the file, so the tab reads as changed.
    fn mark_tab_changed(&mut self, tab_id: u64) {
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
