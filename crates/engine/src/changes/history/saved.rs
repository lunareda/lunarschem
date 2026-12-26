// SPDX-License-Identifier: GPL-3.0-or-later
//! Undo history kept between sessions (ADR 0035): `edit.history.export`,
//! `edit.history.import`, `edit.history.clear`, and the fingerprint that ties a
//! saved history to the exact file text it was exported against.
//!
//! Snapshots travel as native-format text, so a change to the in-memory types
//! never breaks a stored history; the engine never touches a file.

use std::collections::{BTreeMap, VecDeque};

use lunarschem_core::Document;
use serde_json::{Value, json};

use super::{
    EntryId, History, HistoryEntry, MAX_BOOKMARK_CHARS, MAX_HISTORY_ENTRIES, source_for_command,
};
use crate::selection::SelectionSet;
use crate::{EngineError, Session};

/// Tag naming a saved history, so other JSON is refused early.
const FORMAT_TAG: &str = "lunarschem-history";
/// The tag of a history saved by FerroSchem, which is still read.
const OLD_FORMAT_TAG: &str = "ferroschem-history";
/// Version of the saved history layout.
const FORMAT_VERSION: u64 = 1;
/// Snapshots kept by an export unless the caller asks for another number.
pub const DEFAULT_SAVED_ENTRIES: usize = 32;
/// Bytes of snapshot text kept by an export unless the caller asks otherwise.
pub const DEFAULT_SAVED_BYTES: usize = 8 * 1024 * 1024;
/// Most bytes of snapshot text one import reads.
const MAX_IMPORT_BYTES: usize = 64 * 1024 * 1024;
/// Longest label or command id kept from a saved history.
const MAX_LABEL_CHARS: usize = 256;
/// Largest step count kept from a saved history.
const MAX_STEP_COUNT: u64 = 1_000_000;

/// A fingerprint of `text` that is the same on every build and platform: FNV-1a
/// 64 over its bytes and its length. A saved history is imported only against
/// text with the fingerprint it was exported with.
#[must_use]
pub fn text_fingerprint(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a64:{hash:016x}:{}", text.len())
}

impl History {
    /// Put `entries` in place with `cursor` on the current one, then drop
    /// entries furthest from the cursor until the caps hold. Unlike
    /// [`History::push`], the cursor entry is never the one dropped.
    fn replace_entries(&mut self, entries: VecDeque<HistoryEntry>, cursor: usize) {
        self.entries = entries;
        self.cursor = cursor.min(self.entries.len().saturating_sub(1));
        self.archived_branch = None;
        while self.entries.len() > 1
            && (self.entries.len() > self.max_entries || self.total_objects() > self.max_objects)
        {
            if self.cursor > 0 {
                self.entries.pop_front();
                self.cursor -= 1;
            } else {
                self.entries.pop_back();
            }
        }
    }

    /// Drop every entry but the current one, which keeps its id so a saved
    /// mark naming it stays valid. Returns how many entries went.
    fn clear_to_current(&mut self) -> usize {
        let before = self.entries.len().saturating_add(
            self.archived_branch
                .as_ref()
                .map_or(0, |branch| branch.entries.len()),
        );
        if let Some(mut current) = self.current().cloned() {
            current.library_deltas.clear();
            self.reset(current);
        }
        before.saturating_sub(self.entries.len())
    }
}

impl Session {
    /// `edit.history.export`: the root sheet's history as JSON for the host to keep.
    pub(crate) fn cmd_edit_history_export(&self, params: &Value) -> Result<Value, EngineError> {
        let fingerprint = required_str(params, "fingerprint")?;
        let max_entries = optional_usize(params, "max_entries")?
            .unwrap_or(DEFAULT_SAVED_ENTRIES)
            .clamp(1, MAX_HISTORY_ENTRIES);
        let max_bytes = optional_usize(params, "max_bytes")?
            .unwrap_or(DEFAULT_SAVED_BYTES)
            .max(1);
        // The tab's file holds the root sheet, also while a subcircuit is shown.
        let history = self
            .hierarchy_stack
            .first()
            .map_or(&self.history, |root| &root.history);
        let entries = history.entries();
        let cursor = history.cursor();
        let has_deltas = |i: usize| entries.get(i).is_some_and(|e| !e.library_deltas.is_empty());
        // Moving across a change to another sheet would need that sheet's file
        // to change too, so such a change bounds what is kept.
        let start = (1..=cursor).rev().find(|&i| has_deltas(i)).unwrap_or(0);
        let end = (cursor + 1..entries.len())
            .find(|&i| has_deltas(i))
            .map_or(entries.len().saturating_sub(1), |i| i - 1);

        let mut kept: VecDeque<(usize, String)> = (start..=end)
            .filter_map(|i| {
                entries
                    .get(i)
                    .map(|e| (i, lunarschem_format::native::write_document(&e.document)))
            })
            .collect();
        let mut bytes: usize = kept.iter().map(|(_, text)| text.len()).sum();
        while kept.len() > 1 && (kept.len() > max_entries || bytes > max_bytes) {
            // The oldest past entries go first, then the far end of the redo tail.
            let older = kept.front().is_some_and(|(i, _)| *i < cursor);
            let dropped = if older {
                kept.pop_front()
            } else {
                kept.pop_back()
            };
            let Some((_, text)) = dropped else { break };
            bytes = bytes.saturating_sub(text.len());
        }

        let first = kept.front().map_or(cursor, |(i, _)| *i);
        let count = kept.len();
        let saved: Vec<Value> = kept
            .into_iter()
            .filter_map(|(i, text)| {
                let entry = entries.get(i)?;
                Some(json!({
                    "label": entry.label,
                    "command_id": entry.command_id,
                    "diff_summary": entry.diff_summary,
                    "bookmark": entry.bookmark,
                    "is_group": entry.is_group,
                    "step_count": entry.step_count,
                    "document_name": entry.document_name,
                    "selection": serde_json::to_value(&entry.selection).unwrap_or(Value::Null),
                    "text": text,
                }))
            })
            .collect();
        Ok(json!({
            "history": {
                "format": FORMAT_TAG,
                "version": FORMAT_VERSION,
                "fingerprint": fingerprint,
                "cursor": cursor.saturating_sub(first),
                "entries": saved,
            },
            "entries": count,
            "bytes": bytes,
        }))
    }

    /// `edit.history.import`: put back a history from `edit.history.export`,
    /// only when it was exported against text with `fingerprint` and the
    /// document has not been edited since it was loaded.
    pub(crate) fn cmd_edit_history_import(&mut self, params: &Value) -> Result<Value, EngineError> {
        let fingerprint = required_str(params, "fingerprint")?;
        let blob = params
            .get("history")
            .filter(|v| v.is_object())
            .ok_or_else(|| invalid("missing object parameter `history`"))?;
        if !self.hierarchy_stack.is_empty() {
            return Err(invalid("go back to the top sheet before importing history"));
        }
        if self.history.len() != 1 {
            return Err(invalid(
                "the document was edited since it was opened; its saved history no longer applies",
            ));
        }
        let tag = blob.get("format").and_then(Value::as_str);
        if !matches!(tag, Some(FORMAT_TAG | OLD_FORMAT_TAG)) {
            return Err(invalid("`history` is not a saved LunarSchem history"));
        }
        let version = blob.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version != FORMAT_VERSION {
            return Err(invalid(&format!(
                "saved history version {version} is not supported"
            )));
        }
        if blob.get("fingerprint").and_then(Value::as_str) != Some(fingerprint) {
            return Err(invalid(
                "the saved history belongs to a different version of this file",
            ));
        }
        let raw = blob
            .get("entries")
            .and_then(Value::as_array)
            .filter(|list| !list.is_empty() && list.len() <= MAX_HISTORY_ENTRIES)
            .ok_or_else(|| invalid("saved history has no entries or too many"))?;
        let cursor = blob
            .get("cursor")
            .and_then(Value::as_u64)
            .and_then(|c| usize::try_from(c).ok())
            .filter(|c| *c < raw.len())
            .ok_or_else(|| invalid("saved history cursor is out of range"))?;
        let loaded = self
            .history
            .current()
            .cloned()
            .ok_or_else(|| invalid("history is empty"))?;
        let is_symbol = matches!(self.document, Document::Symbol(_));

        let mut bytes = 0usize;
        let mut entries = VecDeque::with_capacity(raw.len());
        for (index, item) in raw.iter().enumerate() {
            let meta = SavedMeta::read(item);
            if index == cursor {
                // The loaded document is the text the fingerprint vouches for.
                // Its entry keeps its id, so the host's saved mark stays valid.
                let mut entry = loaded.clone();
                meta.apply_labels(&mut entry);
                entries.push_back(entry);
                continue;
            }
            let text = item
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(&format!("saved history entry {index} has no text")))?;
            bytes = bytes.saturating_add(text.len());
            if bytes > MAX_IMPORT_BYTES {
                return Err(invalid("saved history is too large"));
            }
            let document = lunarschem_format::native::parse_document(text).map_err(|err| {
                invalid(&format!("saved history entry {index} does not read: {err}"))
            })?;
            if matches!(document, Document::Symbol(_)) != is_symbol {
                return Err(invalid("saved history is for a different kind of document"));
            }
            let mut selection: SelectionSet = item
                .get("selection")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            selection.sanitize(&document);
            let mut entry = HistoryEntry {
                id: EntryId::fresh(),
                label: String::new(),
                command_id: String::new(),
                source: String::new(),
                diff_summary: String::new(),
                bookmark: None,
                is_group: false,
                step_count: 1,
                document_name: meta.document_name.clone(),
                document,
                selection,
                library_deltas: BTreeMap::new(),
            };
            meta.apply_labels(&mut entry);
            entries.push_back(entry);
        }
        self.history.replace_entries(entries, cursor);
        self.bump_revision();
        Ok(json!({
            "entries": self.history.len(),
            "cursor": self.history.cursor(),
            "revision": self.revision(),
        }))
    }

    /// `edit.history.clear`: drop every snapshot but the current one, on every
    /// sheet of the tab. The document does not change.
    pub(crate) fn cmd_edit_history_clear(&mut self) -> Value {
        let mut dropped = self.history.clear_to_current();
        for level in &mut self.hierarchy_stack {
            dropped = dropped.saturating_add(level.history.clear_to_current());
        }
        self.bump_revision();
        json!({ "dropped": dropped, "revision": self.revision() })
    }

    /// Whether `edit.history.clear` has anything to drop.
    pub(crate) fn history_clearable(&self) -> bool {
        let busy = |h: &History| h.len() > 1 || h.archived_branch().is_some();
        busy(&self.history)
            || self
                .hierarchy_stack
                .iter()
                .any(|level| busy(&level.history))
    }
}

/// The labels of one saved entry, cut to size.
struct SavedMeta {
    label: String,
    command_id: String,
    diff_summary: String,
    bookmark: Option<String>,
    is_group: bool,
    step_count: usize,
    document_name: Option<String>,
}

impl SavedMeta {
    fn read(item: &Value) -> Self {
        let text = |key: &str| {
            item.get(key)
                .and_then(Value::as_str)
                .map(|s| s.chars().take(MAX_LABEL_CHARS).collect::<String>())
        };
        let step_count = item
            .get("step_count")
            .and_then(Value::as_u64)
            .map_or(1, |n| n.clamp(1, MAX_STEP_COUNT));
        Self {
            label: text("label").unwrap_or_default(),
            command_id: text("command_id").unwrap_or_default(),
            diff_summary: text("diff_summary").unwrap_or_default(),
            bookmark: item
                .get("bookmark")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(MAX_BOOKMARK_CHARS).collect()),
            is_group: item
                .get("is_group")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            step_count: usize::try_from(step_count).unwrap_or(1),
            document_name: text("document_name"),
        }
    }

    fn apply_labels(&self, entry: &mut HistoryEntry) {
        entry.label.clone_from(&self.label);
        entry.source = source_for_command(&self.command_id);
        entry.command_id.clone_from(&self.command_id);
        entry.diff_summary.clone_from(&self.diff_summary);
        entry.bookmark.clone_from(&self.bookmark);
        entry.is_group = self.is_group;
        entry.step_count = self.step_count;
    }
}

fn invalid(message: &str) -> EngineError {
    EngineError::InvalidParams(message.to_owned())
}

fn required_str<'a>(params: &'a Value, key: &str) -> Result<&'a str, EngineError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(&format!("missing string parameter `{key}`")))
}

fn optional_usize(params: &Value, key: &str) -> Result<Option<usize>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| invalid(&format!("`{key}` must be a non-negative integer"))),
    }
}
