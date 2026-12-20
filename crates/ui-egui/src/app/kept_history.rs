// SPDX-License-Identifier: GPL-3.0-or-later
//! Undo history kept between sessions and unsaved work recovered after a stop,
//! UI side (ADR 0035).
//!
//! Each tab remembers the fingerprint of the text its file held when it was
//! opened or last saved. A history is exported against that fingerprint, so
//! the engine only takes it back while the file is byte for byte the same.
//! The host decides where histories live: on desktop a store beside the
//! preferences, on web the tab records it autosaves.

use std::collections::BTreeMap;

use ferroschem_engine::text_fingerprint;
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::app::saving::SheetFile;
use crate::app::tabs::{PlatformRequest, infer_export_format};
use crate::components::toast::Severity;

/// The fingerprint of the text a tab's file held, for the document the tab
/// held then (a later `doc.load` in the same tab makes it stale).
#[derive(Debug, Clone)]
pub(crate) struct KeptFile {
    generation: u64,
    fingerprint: String,
}

/// The question asked at start-up when unsaved work from an app that stopped is
/// found, and its answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryOffer {
    /// The documents found, by name.
    pub names: Vec<String>,
    /// `None` until answered.
    pub answer: Option<RecoveryAnswer>,
}

/// What to do with unsaved work found at start-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAnswer {
    /// Open it in tabs, as unsaved.
    Recover,
    /// Delete it.
    Discard,
    /// Keep it and ask again at the next start.
    Later,
}

/// Per-window state for kept histories.
#[derive(Debug, Default)]
pub(crate) struct KeptHistoryState {
    /// The host keeps histories per file path (desktop).
    pub(crate) store_available: bool,
    pub(crate) files: BTreeMap<u64, KeptFile>,
    pub(crate) recovery: Option<RecoveryOffer>,
}

impl FerroSchemUi {
    /// The host keeps histories per file and answers
    /// [`PlatformRequest::LoadKeptHistory`] and [`PlatformRequest::KeepHistory`].
    pub fn set_history_store_available(&mut self, available: bool) {
        self.keeping.store_available = available;
    }

    /// Whether the host keeps histories per file.
    #[must_use]
    pub fn history_store_available(&self) -> bool {
        self.keeping.store_available
    }

    /// The host opened the active tab's document from its file, which holds
    /// `text`. Asks for the history kept for that file.
    pub fn note_file_opened(&mut self, text: &str) {
        let tab_id = self.active_tab_id;
        self.remember_file_text(tab_id, text);
        if self.keep_history
            && self.keeping.store_available
            && let Some(path) = self.source_path.clone()
        {
            self.platform_requests
                .push(PlatformRequest::LoadKeptHistory { tab_id, path });
        }
    }

    /// The host found the history kept for `tab_id`'s file. Returns whether it
    /// was taken: a file changed since, a tab edited since it was opened or a
    /// damaged history leave the tab as it is.
    pub fn deliver_kept_history(&mut self, tab_id: u64, history: Value) -> bool {
        if !self.keep_history {
            return false;
        }
        let Some(fingerprint) = self.file_fingerprint(tab_id) else {
            return false;
        };
        let Some(session) = self.tab_session_mut(tab_id) else {
            return false;
        };
        session
            .execute(
                "edit.history.import",
                &json!({ "history": history, "fingerprint": fingerprint }),
            )
            .is_ok()
    }

    /// What to keep for `tab_id`'s file: its path and its history, or `None`
    /// in place of the history when there is nothing beyond the file itself
    /// (the host then forgets what it kept). `None` overall when the tab has no
    /// file, has unsaved edits or keeping is off.
    pub fn kept_history(&mut self, tab_id: u64) -> Option<(String, Option<Value>)> {
        if !self.keep_history {
            return None;
        }
        let fingerprint = self.file_fingerprint(tab_id)?;
        let summary = self.tab_summaries().into_iter().find(|t| t.id == tab_id)?;
        if summary.dirty {
            return None;
        }
        let path = summary.source_path?;
        Some((path, self.export_history(tab_id, &fingerprint)))
    }

    /// [`Self::kept_history`] for every open tab, for when the app closes.
    pub fn kept_histories(&mut self) -> Vec<(String, Option<Value>)> {
        let ids: Vec<u64> = self.tab_summaries().iter().map(|t| t.id).collect();
        ids.into_iter()
            .filter_map(|id| self.kept_history(id))
            .collect()
    }

    /// `tab_id`'s history exported against `text`, the tab's document as it is
    /// written into a recovery file or browser storage. `None` when keeping is
    /// off or there is nothing beyond the current state.
    pub fn tab_history_for_text(&mut self, tab_id: u64, text: &str) -> Option<Value> {
        if !self.keep_history {
            return None;
        }
        self.export_history(tab_id, &text_fingerprint(text))
    }

    /// Finish recovering the active tab, just opened from `text`, the unsaved
    /// text kept for it: put back its unsaved subcircuit sheets and its history,
    /// and mark it as having unsaved edits.
    pub fn finish_recovered_tab(
        &mut self,
        text: &str,
        unsaved_sheets: &[SheetFile],
        history: Option<&Value>,
    ) {
        let tab_id = self.active_tab_id;
        for sheet in unsaved_sheets {
            let _ = self.session.execute(
                "lib.register_schematic",
                &json!({ "name": sheet.name, "text": sheet.text, "unsaved": true }),
            );
        }
        if self.keep_history
            && let Some(history) = history
        {
            let _ = self.session.execute(
                "edit.history.import",
                &json!({ "history": history, "fingerprint": text_fingerprint(text) }),
            );
        }
        // The recovered text is not what the file holds.
        self.keeping.files.remove(&tab_id);
        self.saved_entry = None;
    }

    /// Ask whether to recover unsaved work found at start-up, naming its documents.
    pub fn offer_recovery(&mut self, names: Vec<String>) {
        self.keeping.recovery = Some(RecoveryOffer {
            names,
            answer: None,
        });
    }

    /// The question about unsaved work found at start-up, while it is open.
    #[must_use]
    pub fn recovery_offer(&self) -> Option<&RecoveryOffer> {
        self.keeping.recovery.as_ref()
    }

    /// Answer the question about unsaved work.
    pub fn answer_recovery(&mut self, answer: RecoveryAnswer) {
        if let Some(offer) = self.keeping.recovery.as_mut() {
            offer.answer = Some(answer);
        }
    }

    /// The answer to the question about unsaved work, once given; the question
    /// closes.
    pub fn take_recovery_answer(&mut self) -> Option<RecoveryAnswer> {
        let answer = self.keeping.recovery.as_ref()?.answer?;
        self.keeping.recovery = None;
        Some(answer)
    }

    /// The file of `tab_id` now holds exactly its document (`finish_save`).
    pub(crate) fn file_saved(&mut self, tab_id: u64) {
        let Some(path) = self
            .tab_document(tab_id)
            .and_then(|(_, path)| path.map(str::to_owned))
        else {
            return;
        };
        let Ok(text) = self.export_tab_text(tab_id, infer_export_format(&path)) else {
            return;
        };
        self.remember_file_text(tab_id, &text);
        self.request_keep_history(tab_id);
    }

    /// `tab_id` is about to close (`close_tab`).
    pub(crate) fn tab_closing(&mut self, tab_id: u64) {
        self.request_keep_history(tab_id);
        self.keeping.files.remove(&tab_id);
    }

    /// The active tab's history was cleared: the host forgets its kept copy now,
    /// not only when the tab closes.
    pub(crate) fn forget_kept_history_of_active(&mut self) {
        if self.keeping.store_available
            && let Some(path) = self.source_path.clone()
        {
            self.platform_requests.push(PlatformRequest::KeepHistory {
                path,
                history: None,
            });
        }
    }

    /// Delete every kept history, here and in the host's store.
    pub fn forget_kept_histories(&mut self) {
        self.platform_requests
            .push(PlatformRequest::ForgetKeptHistories);
    }

    /// The host deleted `count` kept histories.
    pub fn note_kept_histories_forgotten(&mut self, count: usize) {
        let message = match count {
            0 => "No kept histories to delete.".to_owned(),
            1 => "Deleted 1 kept history.".to_owned(),
            n => format!("Deleted {n} kept histories."),
        };
        self.toasts.push(Severity::Info, message);
    }

    fn request_keep_history(&mut self, tab_id: u64) {
        if self.keeping.store_available
            && let Some((path, history)) = self.kept_history(tab_id)
        {
            self.platform_requests
                .push(PlatformRequest::KeepHistory { path, history });
        }
    }

    fn remember_file_text(&mut self, tab_id: u64, text: &str) {
        let Some((session, _)) = self.tab_document(tab_id) else {
            return;
        };
        let kept = KeptFile {
            generation: session.document_generation(),
            fingerprint: text_fingerprint(text),
        };
        self.keeping.files.insert(tab_id, kept);
    }

    /// The fingerprint of `tab_id`'s file, while the tab holds the document
    /// read from or saved to it.
    fn file_fingerprint(&self, tab_id: u64) -> Option<String> {
        let kept = self.keeping.files.get(&tab_id)?;
        let (session, _) = self.tab_document(tab_id)?;
        (session.document_generation() == kept.generation).then(|| kept.fingerprint.clone())
    }

    /// The history of `tab_id`, when it holds more than the current state.
    fn export_history(&mut self, tab_id: u64, fingerprint: &str) -> Option<Value> {
        let session = self.tab_session_mut(tab_id)?;
        let out = session
            .execute(
                "edit.history.export",
                &json!({ "fingerprint": fingerprint }),
            )
            .ok()?;
        if out.get("entries").and_then(Value::as_u64)? > 1 {
            out.get("history").cloned()
        } else {
            None
        }
    }
}
