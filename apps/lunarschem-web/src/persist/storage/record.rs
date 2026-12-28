// SPDX-License-Identifier: GPL-3.0-or-later
//! What goes into the workspace record: the open tabs, edits in no file yet, and undo history.
//!
//! A record that is larger than what is read back would be lost whole, so its texts share one [`Room`]
//! and unsaved work comes first.

use lunarschem_ui_egui::{LunarSchemUi, TabSummary, infer_export_format};
use serde_json::Value;

use super::{
    CachedHistory, KEY_WORKSPACE, MAX_PERSISTED_TABS, PersistedSavedDoc, PersistedSheet,
    PersistedTab, PersistedWorkspace, STORAGE_SCHEMA_VERSION, WebStorageHost, doc_storage_key,
};
use crate::file_io::MAX_WEB_FILE_BYTES;
use crate::persist::designs::persisted;
use crate::storage_schema::MAX_TEXTS_RECORD_BYTES;

/// Most text in a record, as JSON. The rest is for names and the recent list.
const MAX_TEXT_BYTES: usize = MAX_TEXTS_RECORD_BYTES - 2 * 1024 * 1024;
/// Undo history is left out once a record holds more than this, to keep auto-save quick.
const MAX_BYTES_WITH_HISTORY: usize = MAX_WEB_FILE_BYTES / 2;

/// The room that is taken in a record.
#[derive(Default)]
pub(super) struct Room {
    used: usize,
}

impl Room {
    /// Whether all of `texts` fit, which then take their room.
    pub(super) fn take(&mut self, texts: &[&str]) -> bool {
        let texts = texts.iter().map(|text| json_len(text));
        self.take_bytes(texts.sum(), MAX_TEXT_BYTES)
    }

    fn take_bytes(&mut self, bytes: usize, limit: usize) -> bool {
        let after = self.used.saturating_add(bytes);
        let fits = after <= limit;
        if fits {
            self.used = after;
        }
        fits
    }
}

/// How long `text` is as a JSON string.
fn json_len(text: &str) -> usize {
    let escaped = |byte: u8| match byte {
        b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 2,
        0..=31 => 6,
        _ => 1,
    };
    text.bytes().map(escaped).sum::<usize>().saturating_add(2)
}

/// A tab with its text, and what of it is in no file.
struct Kept {
    summary: TabSummary,
    format: String,
    text: String,
    /// Sheets with edits in no file.
    unsaved: Vec<PersistedSheet>,
    sheets: Vec<PersistedSheet>,
}

impl WebStorageHost {
    /// Store the open tabs and what of them is in no file, and each document for `Recent`.
    pub(super) fn persist_workspace_and_docs(&mut self, ui: &mut LunarSchemUi) {
        let mut room = Room::default();
        let mut left_out = Vec::new();

        // Those with unsaved changes first, for the room.
        let mut order: Vec<(usize, TabSummary)> =
            ui.tab_summaries().into_iter().enumerate().collect();
        order.sort_by_key(|(_, tab)| !tab.dirty);
        let mut kept: Vec<(usize, Kept)> = Vec::new();
        for (index, summary) in order {
            let title = summary.file_title.clone();
            let has_edits = summary.dirty;
            let tab = if kept.len() < MAX_PERSISTED_TABS {
                self.keep_tab(ui, summary, &mut room, &mut left_out)
            } else {
                None
            };
            match tab {
                Some(tab) => kept.push((index, tab)),
                None if has_edits => left_out.push(title),
                None => {}
            }
        }
        let mut sources = ui.unsaved_sources();
        sources.retain(|source| {
            let fits = room.take(&[&source.path, &source.text]);
            if !fits {
                left_out.push(source.path.clone());
            }
            fits
        });
        kept.sort_by_key(|(index, _)| *index);

        // Histories go last, while the record stays small.
        let active = ui.active_tab_index();
        let active = kept.iter().take_while(|(index, _)| *index < active).count();
        let mut tabs = Vec::with_capacity(kept.len());
        for (_, tab) in kept {
            let summary = tab.summary;
            let history = self
                .tab_history(ui, summary.id, summary.revision, &tab.text)
                .filter(|(_, len)| room.take_bytes(*len, MAX_BYTES_WITH_HISTORY));
            tabs.push(PersistedTab {
                title: summary.file_title,
                source_path: summary.source_path,
                format: tab.format,
                text: tab.text,
                dirty: summary.dirty,
                unsaved_sheets: tab.unsaved,
                sheets: tab.sheets,
                in_browser: self.designs.holds(summary.id),
                history: history.map(|(history, _)| history),
            });
        }
        let open: Vec<u64> = ui.tab_summaries().iter().map(|t| t.id).collect();
        self.history_cache.retain(|id, _| open.contains(id));
        self.designs.forget_closed(&open);

        let workspace = PersistedWorkspace {
            schema_version: STORAGE_SCHEMA_VERSION,
            active_tab: active.min(tabs.len().saturating_sub(1)),
            tabs,
            recent: ui.recent_docs.clone(),
            saved_doc_ids: self.saved_doc_ids.clone(),
            sources,
        };
        if let Ok(json) = serde_json::to_string(&workspace) {
            self.backend
                .put_json(KEY_WORKSPACE.to_owned(), json, self.channel.clone());
        }
        self.left_out = left_out;
    }

    /// The tab as its file would hold it, or `None` when there is no room.
    ///
    /// That is the top sheet, also while a subcircuit is shown: `export_tab_text` exports that sheet, and
    /// `file_title` names it. Subcircuit sheets with edits in no file go with the tab, so a reload keeps
    /// them (ADR 0015).
    fn keep_tab(
        &mut self,
        ui: &mut LunarSchemUi,
        summary: TabSummary,
        room: &mut Room,
        left_out: &mut Vec<String>,
    ) -> Option<Kept> {
        let name = summary.source_path.as_deref();
        let name = name.unwrap_or(&summary.file_title);
        let format = infer_export_format(name).to_owned();
        let text = ui.export_tab_text(summary.id, &format).ok()?;
        if text.len() > MAX_WEB_FILE_BYTES || !room.take(&[&text]) {
            return None;
        }
        self.keep_document(&summary, &format, &text);
        let mut unsaved = Vec::new();
        for sheet in ui.unsaved_sheets(summary.id).unwrap_or_default() {
            if room.take(&[&sheet.name, &sheet.text]) {
                unsaved.push(persisted(sheet));
            } else {
                left_out.push(sheet.name);
            }
        }
        // Those are in a file or in the browser's storage, so leaving one out loses nothing.
        let sheets = ui.sheets_of_tab(summary.id).into_iter();
        let sheets = sheets
            .filter(|sheet| {
                !unsaved
                    .iter()
                    .any(|u: &PersistedSheet| u.name == sheet.name)
            })
            .filter(|sheet| room.take(&[&sheet.name, &sheet.text]))
            .map(persisted)
            .collect();
        Some(Kept {
            summary,
            format,
            text,
            unsaved,
            sheets,
        })
    }

    /// Store the document by itself, so that `Recent` can open it after its tab is closed.
    fn keep_document(&mut self, summary: &TabSummary, format: &str, text: &str) {
        let id = summary.source_path.as_deref();
        let id = id.filter(|id| !id.trim().is_empty());
        let id = id.unwrap_or(&summary.file_title).to_owned();
        if id.trim().is_empty() {
            return;
        }
        let key = doc_storage_key(&id);
        let saved = PersistedSavedDoc {
            schema_version: STORAGE_SCHEMA_VERSION,
            id,
            name: summary.file_title.clone(),
            format: format.to_owned(),
            text: text.to_owned(),
        };
        if let Ok(json) = serde_json::to_string(&saved) {
            self.record_saved_doc_id(&saved.id);
            self.backend.put_json(key, json, self.channel.clone());
        }
    }

    /// `tab_id`'s history exported against `text`, with its JSON size; taken
    /// from the cache while the tab's revision and text are unchanged.
    fn tab_history(
        &mut self,
        ui: &mut LunarSchemUi,
        tab_id: u64,
        revision: u64,
        text: &str,
    ) -> Option<(Value, usize)> {
        if !ui.keep_history {
            return None;
        }
        let fingerprint = lunarschem_engine::text_fingerprint(text);
        if let Some(cached) = self.history_cache.get(&tab_id)
            && cached.revision == revision
            && cached.fingerprint == fingerprint
        {
            return cached.history.clone();
        }
        let history = ui.tab_history_for_text(tab_id, text).and_then(|history| {
            let len = serde_json::to_string(&history).ok()?.len();
            Some((history, len))
        });
        self.history_cache.insert(
            tab_id,
            CachedHistory {
                revision,
                fingerprint,
                history: history.clone(),
            },
        );
        history
    }
}
