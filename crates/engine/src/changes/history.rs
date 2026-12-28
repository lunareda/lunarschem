// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded document-snapshot history unifying `edit.undo`, `edit.redo`,
//! non-destructive `edit.history.goto` timeline scrubbing, diffs, bookmarks,
//! non-destructive snapshot restore, and overwritten-branch recovery (ADR 0005).

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

use lunarschem_core::{Document, Schematic};
use serde_json::{Value, json};

use crate::diff::compute_document_diff;
use crate::selection::SelectionSet;
use crate::{EngineError, Session};

/// Default maximum number of history snapshots retained per sheet.
pub const MAX_HISTORY_ENTRIES: usize = 128;

/// Default total object budget across all retained snapshots per sheet.
pub const MAX_HISTORY_OBJECTS: usize = 200_000;

/// Maximum UTF-8 character length for a user-assigned history bookmark label.
const MAX_BOOKMARK_CHARS: usize = 64;

/// Names one history entry. A position in the timeline does not: it is used
/// again after a reset, a cut redo tail or an eviction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EntryId(u64);

impl EntryId {
    /// An id that no other entry of any history has.
    #[must_use]
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// Raw numeric identifier for UI/JSON serialization.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// The most recently overwritten redo tail kept for 1-click recovery when the
/// user edits while scrubbed back into an earlier snapshot.
#[derive(Debug, Clone)]
pub struct ArchivedBranch {
    pub parent_entry_id: EntryId,
    pub parent_label: String,
    pub entries: Vec<HistoryEntry>,
}

/// What one step did to a sheet or symbol of the project's library, besides the document itself.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryDelta {
    /// `None` when the step added it.
    pub before: Option<Document>,
    /// `None` when the step took it away.
    pub after: Option<Document>,
    /// Whether it had edits in no file before the step.
    pub was_unsaved: bool,
}

/// One immutable snapshot in a sheet's undo/history timeline.
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub id: EntryId,
    pub label: String,
    pub command_id: String,
    pub source: String,
    pub diff_summary: String,
    pub bookmark: Option<String>,
    pub is_group: bool,
    pub step_count: usize,
    pub document: Document,
    pub document_name: Option<String>,
    pub selection: SelectionSet,
    /// By library key.
    pub library_deltas: BTreeMap<String, LibraryDelta>,
}

/// Bounded snapshot stack supporting linear undo/redo, non-destructive timeline
/// scrubbing, and single-branch overwrite recovery.
#[derive(Debug, Clone)]
pub struct History {
    entries: VecDeque<HistoryEntry>,
    cursor: usize,
    max_entries: usize,
    max_objects: usize,
    archived_branch: Option<ArchivedBranch>,
}

impl History {
    #[must_use]
    pub fn new(initial: HistoryEntry) -> Self {
        Self::with_limits(initial, MAX_HISTORY_ENTRIES, MAX_HISTORY_OBJECTS)
    }

    #[must_use]
    pub fn with_limits(initial: HistoryEntry, max_entries: usize, max_objects: usize) -> Self {
        let mut entries = VecDeque::with_capacity(16);
        entries.push_back(initial);
        Self {
            entries,
            cursor: 0,
            max_entries: max_entries.max(1),
            max_objects: max_objects.max(1),
            archived_branch: None,
        }
    }

    pub fn reset(&mut self, initial: HistoryEntry) {
        self.entries.clear();
        self.entries.push_back(initial);
        self.cursor = 0;
        self.archived_branch = None;
    }

    /// The sheet is saved under another name. Every step has it then: undo changes the drawing, not the
    /// file it belongs to.
    pub(crate) fn rename_document(&mut self, name: Option<&str>) {
        let replaced = self.archived_branch.iter_mut();
        let replaced = replaced.flat_map(|branch| &mut branch.entries);
        for entry in self.entries.iter_mut().chain(replaced) {
            entry.document_name = name.map(str::to_owned);
        }
    }

    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    #[must_use]
    pub const fn max_entries(&self) -> usize {
        self.max_entries
    }

    #[must_use]
    pub const fn max_objects(&self) -> usize {
        self.max_objects
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    #[must_use]
    pub fn current(&self) -> Option<&HistoryEntry> {
        self.entries.get(self.cursor)
    }

    #[must_use]
    pub const fn entries(&self) -> &VecDeque<HistoryEntry> {
        &self.entries
    }

    #[must_use]
    pub const fn archived_branch(&self) -> Option<&ArchivedBranch> {
        self.archived_branch.as_ref()
    }

    /// Id of the current entry.
    #[must_use]
    pub fn current_id(&self) -> Option<EntryId> {
        self.current().map(|entry| entry.id)
    }

    /// Push a new snapshot, archiving any overwritten redo tail for 1-click recovery,
    /// then evicting archived branch first and oldest live entries if caps are exceeded.
    pub fn push(&mut self, entry: HistoryEntry) {
        if self.cursor + 1 < self.entries.len() {
            let tail: Vec<HistoryEntry> = self.entries.drain(self.cursor + 1..).collect();
            if let Some(parent) = self.entries.get(self.cursor) {
                self.archived_branch = Some(ArchivedBranch {
                    parent_entry_id: parent.id,
                    parent_label: parent.label.clone(),
                    entries: tail,
                });
            }
        }
        self.entries.push_back(entry);
        self.cursor = self.entries.len().saturating_sub(1);
        self.enforce_caps();
    }

    /// Step one snapshot backward without truncating the future redo tail.
    pub fn undo(&mut self) -> Option<&HistoryEntry> {
        if !self.can_undo() {
            return None;
        }
        self.cursor -= 1;
        self.entries.get(self.cursor)
    }

    /// Step one snapshot forward along the redo tail.
    pub fn redo(&mut self) -> Option<&HistoryEntry> {
        if !self.can_redo() {
            return None;
        }
        self.cursor += 1;
        self.entries.get(self.cursor)
    }

    /// Non-destructively jump to snapshot `index` so the user can inspect prior states.
    pub fn goto(&mut self, index: usize) -> Option<&HistoryEntry> {
        if index >= self.entries.len() {
            return None;
        }
        self.cursor = index;
        self.entries.get(self.cursor)
    }

    /// Total object count across live snapshots and any archived branch.
    #[must_use]
    pub fn total_objects(&self) -> usize {
        let live: usize = self.entries.iter().map(entry_object_count).sum();
        let archived: usize = self
            .archived_branch
            .as_ref()
            .map_or(0, |b| b.entries.iter().map(entry_object_count).sum());
        live.saturating_add(archived)
    }

    /// Mutable access to an entry by timeline index (for metadata like bookmarks).
    pub(crate) fn entry_mut(&mut self, index: usize) -> Option<&mut HistoryEntry> {
        self.entries.get_mut(index)
    }

    fn enforce_caps(&mut self) {
        // Drop any archived branch before evicting live timeline entries.
        if self.total_objects() > self.max_objects {
            self.archived_branch = None;
        }
        while self.entries.len() > 1
            && (self.entries.len() > self.max_entries || self.total_objects() > self.max_objects)
        {
            self.entries.pop_front();
            self.cursor = self.cursor.saturating_sub(1);
        }
        if let Some(branch) = &self.archived_branch
            && !self.entries.iter().any(|e| e.id == branch.parent_entry_id)
        {
            self.archived_branch = None;
        }
    }
}

fn schematic_object_count(sch: &Schematic) -> usize {
    sch.wires.len()
        + sch.instances.len()
        + sch.graphics.lines.len()
        + sch.graphics.rects.len()
        + sch.graphics.arcs.len()
        + sch.graphics.polygons.len()
        + sch.graphics.texts.len()
}

#[must_use]
pub(crate) fn doc_object_count(doc: &Document) -> usize {
    let count = match doc {
        Document::Schematic(sch) => schematic_object_count(sch),
        Document::Symbol(sym) => {
            sym.pins.len()
                + sym.graphics.lines.len()
                + sym.graphics.rects.len()
                + sym.graphics.arcs.len()
                + sym.graphics.polygons.len()
                + sym.graphics.texts.len()
        }
    };
    count.max(1)
}

fn entry_object_count(entry: &HistoryEntry) -> usize {
    let doc_count = doc_object_count(&entry.document);
    let delta_count: usize = entry
        .library_deltas
        .values()
        .flat_map(|delta| [&delta.before, &delta.after])
        .flatten()
        .map(doc_object_count)
        .sum();
    doc_count.saturating_add(delta_count)
}

pub(crate) fn source_for_command(command_id: &str) -> String {
    match command_id {
        "ai.proposal.approve" => "ai",
        "script.eval" => "script",
        "edit.batch" => "batch",
        "doc.load" | "doc.new" | "hier.descend" | "session.init" => "system",
        _ => "user",
    }
    .to_owned()
}

impl Session {
    /// Capture the current document + selection as a new history entry and bump `revision`.
    pub(crate) fn record_history(
        &mut self,
        label: impl Into<String>,
        command_id: impl Into<String>,
        is_group: bool,
        step_count: usize,
    ) {
        self.record_history_with_library_deltas(
            label,
            command_id,
            is_group,
            step_count,
            BTreeMap::new(),
        );
    }

    pub(crate) fn record_history_with_library_deltas(
        &mut self,
        label: impl Into<String>,
        command_id: impl Into<String>,
        is_group: bool,
        step_count: usize,
        library_deltas: BTreeMap<String, LibraryDelta>,
    ) {
        let cmd = command_id.into();
        let source = source_for_command(&cmd);
        let mut diff_summary = self
            .history
            .current()
            .map(|prev| compute_document_diff(&prev.document, &self.document).summary())
            .unwrap_or_else(|| "initial".to_owned());
        if !library_deltas.is_empty() {
            let is_sheet = |delta: &&LibraryDelta| {
                let either = delta.after.as_ref().or(delta.before.as_ref());
                matches!(either, Some(Document::Schematic(_)))
            };
            let sub_count = library_deltas.values().filter(is_sheet).count();
            let suffix = if sub_count == 1 {
                "1 subcircuit".to_owned()
            } else {
                format!("{sub_count} subcircuits")
            };
            if diff_summary == "no changes" {
                diff_summary = format!("~{suffix}");
            } else {
                diff_summary.push_str(&format!(", ~{suffix}"));
            }
        }
        self.history.push(HistoryEntry {
            id: EntryId::fresh(),
            label: label.into(),
            command_id: cmd,
            source,
            diff_summary,
            bookmark: None,
            is_group,
            step_count: step_count.max(1),
            document: self.document.clone(),
            document_name: self.document_name.clone(),
            selection: self.selection.clone(),
            library_deltas,
        });
        self.bump_document_revision();
    }

    pub(crate) fn cmd_edit_undo(&mut self) -> Result<Value, EngineError> {
        let old_cursor = self.history.cursor();
        let snap = self
            .history
            .undo()
            .cloned()
            .ok_or_else(|| EngineError::InvalidParams("nothing to undo".into()))?;
        let new_cursor = self.history.cursor();
        Ok(self.restore_from_history(old_cursor, new_cursor, snap))
    }

    pub(crate) fn cmd_edit_redo(&mut self) -> Result<Value, EngineError> {
        let old_cursor = self.history.cursor();
        let snap = self
            .history
            .redo()
            .cloned()
            .ok_or_else(|| EngineError::InvalidParams("nothing to redo".into()))?;
        let new_cursor = self.history.cursor();
        Ok(self.restore_from_history(old_cursor, new_cursor, snap))
    }

    pub(crate) fn cmd_edit_history_list(&self) -> Value {
        let cursor = self.history.cursor();
        let entries: Vec<Value> = self
            .history
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                json!({
                    "index": index,
                    "id": entry.id.0,
                    "label": entry.label,
                    "command_id": entry.command_id,
                    "source": entry.source,
                    "diff_summary": entry.diff_summary,
                    "bookmark": entry.bookmark,
                    "has_library_deltas": !entry.library_deltas.is_empty(),
                    "is_group": entry.is_group,
                    "step_count": entry.step_count,
                    "active": index == cursor,
                })
            })
            .collect();

        let archived_branch = self.history.archived_branch().map(|branch| {
            let parent_index = self
                .history
                .entries()
                .iter()
                .position(|e| e.id == branch.parent_entry_id);
            let tip_label = branch
                .entries
                .last()
                .map(|e| e.label.as_str())
                .unwrap_or("");
            json!({
                "parent_id": branch.parent_entry_id.0,
                "parent_index": parent_index,
                "parent_label": branch.parent_label,
                "len": branch.entries.len(),
                "tip_label": tip_label,
            })
        });

        json!({
            "cursor": cursor,
            "len": self.history.len(),
            "can_undo": self.history.can_undo(),
            "can_redo": self.history.can_redo(),
            "hier_path": self.hier_path(),
            "sheet_name": self.document_name,
            "max_entries": self.history.max_entries(),
            "object_count": self.history.total_objects(),
            "max_objects": self.history.max_objects(),
            "archived_branch": archived_branch,
            "revision": self.revision(),
            "entries": entries,
        })
    }

    pub(crate) fn cmd_edit_history_goto(&mut self, params: &Value) -> Result<Value, EngineError> {
        let index = parse_history_index(params, "index", self.history.len())?;
        let old_cursor = self.history.cursor();
        if index == old_cursor {
            let snap = self
                .history
                .current()
                .ok_or_else(|| EngineError::InvalidParams("history is empty".into()))?;
            return Ok(self.history_entry_payload(snap));
        }
        let snap = self.history.goto(index).cloned().ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "history index {index} out of bounds (len {})",
                self.history.len()
            ))
        })?;
        let new_cursor = self.history.cursor();
        Ok(self.restore_from_history(old_cursor, new_cursor, snap))
    }

    pub(crate) fn cmd_edit_history_diff(&self, params: &Value) -> Result<Value, EngineError> {
        let len = self.history.len();
        let to = parse_optional_history_index(params, "to", len)?
            .unwrap_or_else(|| self.history.cursor());
        let from = parse_optional_history_index(params, "from", len)?
            .unwrap_or_else(|| to.saturating_sub(1));
        let from_entry = self
            .history
            .entries()
            .get(from)
            .ok_or_else(|| EngineError::InvalidParams("`from` index out of bounds".into()))?;
        let to_entry = self
            .history
            .entries()
            .get(to)
            .ok_or_else(|| EngineError::InvalidParams("`to` index out of bounds".into()))?;
        let diff = compute_document_diff(&from_entry.document, &to_entry.document);
        Ok(json!({
            "from": from,
            "to": to,
            "from_label": from_entry.label,
            "to_label": to_entry.label,
            "summary": diff.summary(),
            "is_empty": diff.is_empty(),
            "diff": diff,
        }))
    }

    pub(crate) fn cmd_edit_history_bookmark(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let index = parse_history_index(params, "index", self.history.len())?;
        let bookmark = match params.get("name") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`name` must be a string or null".into())
                })?;
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.chars().take(MAX_BOOKMARK_CHARS).collect::<String>())
                }
            }
        };
        let entry = self
            .history
            .entry_mut(index)
            .ok_or_else(|| EngineError::InvalidParams("history index out of bounds".into()))?;
        entry.bookmark = bookmark.clone();
        self.bump_revision();
        Ok(json!({
            "index": index,
            "bookmark": bookmark,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_edit_history_restore(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        if self.history.len() <= 1 {
            return Err(EngineError::InvalidParams(
                "no earlier snapshot available to restore".into(),
            ));
        }
        let index = parse_history_index(params, "index", self.history.len())?;
        let tip_idx = self.history.len().saturating_sub(1);
        let old_cursor = self.history.cursor();
        let target_snap = self
            .history
            .entries()
            .get(index)
            .cloned()
            .ok_or_else(|| EngineError::InvalidParams("history index out of bounds".into()))?;

        // Advance library/unsaved_sheets to tip first so restoring from `index`
        // appends cleanly after `tip_idx` without dropping intermediate steps.
        self.apply_library_deltas_between(old_cursor, tip_idx);

        let mut target_library: BTreeMap<String, (Option<Document>, bool)> = BTreeMap::new();
        for idx in (index + 1..=tip_idx).rev() {
            if let Some(entry) = self.history.entries().get(idx) {
                for (key, delta) in &entry.library_deltas {
                    let state = (delta.before.clone(), delta.was_unsaved);
                    target_library.insert(key.clone(), state);
                }
            }
        }
        let mut restore_deltas = BTreeMap::new();
        for (key, (target, target_unsaved)) in target_library {
            let delta = LibraryDelta {
                before: self.library_document(&key),
                after: target.clone(),
                was_unsaved: self.unsaved_sheets.contains(&key),
            };
            self.set_library_document(&key, target, target_unsaved);
            restore_deltas.insert(key, delta);
        }

        let _ = self.history.goto(tip_idx);
        self.document = target_snap.document;
        self.document_name = target_snap.document_name;
        self.selection = target_snap.selection;
        self.selection.sanitize(&self.document);
        let label = format!("Restore #{}: {}", index + 1, target_snap.label);
        self.record_history_with_library_deltas(
            label,
            "edit.history.restore",
            false,
            1,
            restore_deltas,
        );
        let new_snap = self
            .history
            .current()
            .cloned()
            .ok_or_else(|| EngineError::InvalidParams("missing restored entry".into()))?;
        Ok(self.history_entry_payload(&new_snap))
    }

    pub(crate) fn cmd_edit_history_restore_branch(&mut self) -> Result<Value, EngineError> {
        let Some(branch) = self.history.archived_branch.take() else {
            return Err(EngineError::InvalidParams(
                "no overwritten history branch to recover".into(),
            ));
        };
        let Some(parent_idx) = self
            .history
            .entries
            .iter()
            .position(|e| e.id == branch.parent_entry_id)
        else {
            return Err(EngineError::InvalidParams(
                "archived branch parent is no longer in history".into(),
            ));
        };

        let old_cursor = self.history.cursor();
        self.apply_library_deltas_between(old_cursor, parent_idx);

        let replaced_tail: Vec<HistoryEntry> =
            self.history.entries.drain(parent_idx + 1..).collect();
        for entry in branch.entries {
            self.history.entries.push_back(entry);
        }
        if !replaced_tail.is_empty() {
            self.history.archived_branch = Some(ArchivedBranch {
                parent_entry_id: branch.parent_entry_id,
                parent_label: branch.parent_label,
                entries: replaced_tail,
            });
        }
        self.history.cursor = self.history.entries.len().saturating_sub(1);
        // Before the oldest entries go, which the parent can be among.
        self.apply_library_deltas_between(parent_idx, self.history.cursor());
        self.history.enforce_caps();

        let snap = self
            .history
            .current()
            .cloned()
            .ok_or_else(|| EngineError::InvalidParams("missing restored branch tip".into()))?;
        self.document = snap.document.clone();
        self.document_name = snap.document_name.clone();
        self.selection = snap.selection.clone();
        self.selection.sanitize(&self.document);
        self.bump_document_revision();
        Ok(self.history_entry_payload(&snap))
    }

    /// The sheet or symbol the project's library holds under `key` itself.
    pub(crate) fn library_document(&self, key: &str) -> Option<Document> {
        let sheet = self.library.schematics().find(|(k, _)| *k == key);
        let symbol = || self.library.symbols().find(|(k, _)| *k == key);
        sheet
            .map(|(_, sch)| Document::Schematic(sch.clone()))
            .or_else(|| symbol().map(|(_, sym)| Document::Symbol(sym.clone())))
    }

    /// Put `document` into the project's library, or take what is there away.
    pub(crate) fn set_library_document(
        &mut self,
        key: &str,
        document: Option<Document>,
        unsaved: bool,
    ) {
        match document {
            Some(Document::Schematic(sch)) => self.library.insert_schematic(key, sch),
            Some(Document::Symbol(sym)) => self.library.insert_symbol(key, sym),
            None => {
                self.library.remove_schematic(key);
                self.library.remove_symbol(key);
            }
        }
        if unsaved {
            self.unsaved_sheets.insert(key.to_owned());
        } else {
            self.unsaved_sheets.remove(key);
        }
    }

    fn apply_library_deltas_between(&mut self, from_cursor: usize, to_cursor: usize) {
        let entries = self.history.entries();
        let deltas = |idx: usize| entries.get(idx).into_iter().flat_map(|e| &e.library_deltas);
        let states: Vec<(String, Option<Document>, bool)> = if to_cursor < from_cursor {
            let steps = (to_cursor + 1..=from_cursor).rev();
            let before =
                |(key, d): (&String, &LibraryDelta)| (key.clone(), d.before.clone(), d.was_unsaved);
            steps.flat_map(deltas).map(before).collect()
        } else {
            let steps = from_cursor + 1..=to_cursor;
            // What a step took away has nothing left to save.
            let after = |(key, d): (&String, &LibraryDelta)| {
                (key.clone(), d.after.clone(), d.after.is_some())
            };
            steps.flat_map(deltas).map(after).collect()
        };
        for (key, document, unsaved) in states {
            self.set_library_document(&key, document, unsaved);
        }
    }

    fn restore_from_history(
        &mut self,
        old_cursor: usize,
        new_cursor: usize,
        snap: HistoryEntry,
    ) -> Value {
        self.apply_library_deltas_between(old_cursor, new_cursor);
        self.document = snap.document.clone();
        self.document_name = snap.document_name.clone();
        self.selection = snap.selection.clone();
        self.selection.sanitize(&self.document);
        self.bump_document_revision();
        self.history_entry_payload(&snap)
    }

    fn history_entry_payload(&self, snap: &HistoryEntry) -> Value {
        json!({
            "cursor": self.history.cursor(),
            "len": self.history.len(),
            "id": snap.id.0,
            "label": snap.label,
            "command_id": snap.command_id,
            "source": snap.source,
            "diff_summary": snap.diff_summary,
            "bookmark": snap.bookmark,
            "is_group": snap.is_group,
            "step_count": snap.step_count,
            "can_undo": self.history.can_undo(),
            "can_redo": self.history.can_redo(),
            "revision": self.revision(),
        })
    }
}

fn parse_history_index(params: &Value, key: &str, len: usize) -> Result<usize, EngineError> {
    let idx_u64 = params
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| EngineError::InvalidParams(format!("missing integer parameter `{key}`")))?;
    let index = usize::try_from(idx_u64)
        .map_err(|_| EngineError::InvalidParams("history index overflow".into()))?;
    if index >= len {
        return Err(EngineError::InvalidParams(format!(
            "history index {index} out of bounds (len {len})"
        )));
    }
    Ok(index)
}

fn parse_optional_history_index(
    params: &Value,
    key: &str,
    len: usize,
) -> Result<Option<usize>, EngineError> {
    let Some(raw) = params.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let idx_u64 = raw.as_u64().ok_or_else(|| {
        EngineError::InvalidParams(format!("`{key}` must be a non-negative integer"))
    })?;
    let index = usize::try_from(idx_u64)
        .map_err(|_| EngineError::InvalidParams("history index overflow".into()))?;
    if index >= len {
        return Err(EngineError::InvalidParams(format!(
            "history `{key}` index {index} out of bounds (len {len})"
        )));
    }
    Ok(Some(index))
}

mod saved;
pub use saved::{DEFAULT_SAVED_BYTES, DEFAULT_SAVED_ENTRIES, text_fingerprint};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod history_tests;
