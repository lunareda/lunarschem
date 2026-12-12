// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded document-snapshot history unifying `edit.undo`, `edit.redo`, and
//! non-destructive `edit.history.goto` timeline scrubbing (ADR 0005).

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

use ferroschem_core::{Document, Schematic};
use serde_json::{Value, json};

use crate::selection::SelectionSet;
use crate::{EngineError, Session};

/// Default maximum number of history snapshots retained per sheet.
pub const MAX_HISTORY_ENTRIES: usize = 128;

/// Default total object budget across all retained snapshots per sheet.
pub const MAX_HISTORY_OBJECTS: usize = 200_000;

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
}

/// One immutable snapshot in a sheet's undo/history timeline.
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub id: EntryId,
    pub label: String,
    pub command_id: String,
    pub is_group: bool,
    pub step_count: usize,
    pub document: Document,
    pub document_name: Option<String>,
    pub selection: SelectionSet,
    pub library_deltas: BTreeMap<String, (Schematic, Schematic)>,
}

/// Bounded snapshot stack supporting linear undo/redo and non-destructive timeline scrubbing.
#[derive(Debug, Clone)]
pub struct History {
    entries: VecDeque<HistoryEntry>,
    cursor: usize,
    /// The entry the timeline started from.
    origin: EntryId,
    max_entries: usize,
    max_objects: usize,
}

impl History {
    #[must_use]
    pub fn new(initial: HistoryEntry) -> Self {
        Self::with_limits(initial, MAX_HISTORY_ENTRIES, MAX_HISTORY_OBJECTS)
    }

    #[must_use]
    pub fn with_limits(initial: HistoryEntry, max_entries: usize, max_objects: usize) -> Self {
        let origin = initial.id;
        let mut entries = VecDeque::with_capacity(16);
        entries.push_back(initial);
        Self {
            entries,
            cursor: 0,
            origin,
            max_entries: max_entries.max(1),
            max_objects: max_objects.max(1),
        }
    }

    pub fn reset(&mut self, initial: HistoryEntry) {
        self.entries.clear();
        self.origin = initial.id;
        self.entries.push_back(initial);
        self.cursor = 0;
    }

    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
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

    /// Id of the current entry.
    #[must_use]
    pub fn current_id(&self) -> Option<EntryId> {
        self.current().map(|entry| entry.id)
    }

    /// True while the current entry is the one the timeline started from.
    #[must_use]
    pub(crate) fn is_at_origin(&self) -> bool {
        self.current_id() == Some(self.origin)
    }

    /// Push a new snapshot, truncating any redo tail beyond `cursor`, then evict oldest
    /// snapshots if entry or object caps are exceeded (always keeping at least the active one).
    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.truncate(self.cursor + 1);
        self.entries.push_back(entry);
        self.cursor = self.entries.len().saturating_sub(1);

        while self.entries.len() > 1
            && (self.entries.len() > self.max_entries || self.total_objects() > self.max_objects)
        {
            self.entries.pop_front();
            self.cursor = self.cursor.saturating_sub(1);
        }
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

    fn total_objects(&self) -> usize {
        self.entries
            .iter()
            .map(|e| doc_object_count(&e.document))
            .sum()
    }
}

#[must_use]
pub(crate) fn doc_object_count(doc: &Document) -> usize {
    let count = match doc {
        Document::Schematic(sch) => {
            sch.wires.len()
                + sch.instances.len()
                + sch.graphics.lines.len()
                + sch.graphics.rects.len()
                + sch.graphics.arcs.len()
                + sch.graphics.polygons.len()
                + sch.graphics.texts.len()
        }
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
        library_deltas: BTreeMap<String, (Schematic, Schematic)>,
    ) {
        self.history.push(HistoryEntry {
            id: EntryId::fresh(),
            label: label.into(),
            command_id: command_id.into(),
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
                    "label": entry.label,
                    "command_id": entry.command_id,
                    "is_group": entry.is_group,
                    "step_count": entry.step_count,
                    "active": index == cursor,
                })
            })
            .collect();

        json!({
            "cursor": cursor,
            "len": self.history.len(),
            "can_undo": self.history.can_undo(),
            "can_redo": self.history.can_redo(),
            "revision": self.revision(),
            "entries": entries,
        })
    }

    pub(crate) fn cmd_edit_history_goto(&mut self, params: &Value) -> Result<Value, EngineError> {
        let idx_u64 = params.get("index").and_then(Value::as_u64).ok_or_else(|| {
            EngineError::InvalidParams("missing integer parameter `index`".into())
        })?;
        let index = usize::try_from(idx_u64)
            .map_err(|_| EngineError::InvalidParams("history index overflow".into()))?;
        let old_cursor = self.history.cursor();
        let snap = self.history.goto(index).cloned().ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "history index {index} out of bounds (len {})",
                self.history.len()
            ))
        })?;
        let new_cursor = self.history.cursor();
        Ok(self.restore_from_history(old_cursor, new_cursor, snap))
    }

    fn restore_from_history(
        &mut self,
        old_cursor: usize,
        new_cursor: usize,
        snap: HistoryEntry,
    ) -> Value {
        if new_cursor < old_cursor {
            let mut restores = Vec::new();
            for idx in (new_cursor + 1..=old_cursor).rev() {
                if let Some(entry) = self.history.entries().get(idx) {
                    for (key, (before, _)) in &entry.library_deltas {
                        restores.push((key.clone(), before.clone()));
                    }
                }
            }
            for (key, sch) in restores {
                self.library.insert_schematic(key, sch);
            }
        } else if new_cursor > old_cursor {
            let mut restores = Vec::new();
            for idx in (old_cursor + 1)..=new_cursor {
                if let Some(entry) = self.history.entries().get(idx) {
                    for (key, (_, after)) in &entry.library_deltas {
                        restores.push((key.clone(), after.clone()));
                    }
                }
            }
            for (key, sch) in restores {
                self.library.insert_schematic(key, sch);
            }
        }
        self.document = snap.document;
        self.document_name = snap.document_name;
        self.selection = snap.selection;
        self.selection.sanitize(&self.document);
        self.bump_document_revision();
        json!({
            "cursor": self.history.cursor(),
            "len": self.history.len(),
            "label": snap.label,
            "command_id": snap.command_id,
            "is_group": snap.is_group,
            "step_count": snap.step_count,
            "can_undo": self.history.can_undo(),
            "can_redo": self.history.can_redo(),
            "revision": self.revision(),
        })
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{Point, Properties, Schematic, Wire};

    use super::*;

    fn entry_with_wires(label: &str, count: usize) -> HistoryEntry {
        let mut sch = Schematic::default();
        for i in 0..count {
            sch.wires.push(Wire {
                a: Point::new(0.0, i as f64 * 20.0),
                b: Point::new(40.0, i as f64 * 20.0),
                props: Properties::default(),
            });
        }
        HistoryEntry {
            id: EntryId::fresh(),
            label: label.to_owned(),
            command_id: "test.step".to_owned(),
            is_group: false,
            step_count: 1,
            document: Document::Schematic(sch),
            document_name: Some("test.sch".to_owned()),
            selection: SelectionSet::default(),
            library_deltas: BTreeMap::new(),
        }
    }

    #[test]
    fn undo_redo_goto_and_redo_truncation_behave_cleanly() -> Result<(), &'static str> {
        let mut hist = History::new(entry_with_wires("init", 0));
        hist.push(entry_with_wires("w1", 1));
        hist.push(entry_with_wires("w2", 2));
        assert_eq!(hist.len(), 3);
        assert_eq!(hist.cursor(), 2);

        // Non-destructive scrub to index 0 preserves future entries.
        let s0 = hist.goto(0).ok_or("expected entry 0")?;
        assert_eq!(s0.label, "init");
        assert_eq!(hist.len(), 3);
        assert!(hist.can_redo());

        // Redo moves forward along preserved tail.
        let s1 = hist.redo().ok_or("expected redo to 1")?;
        assert_eq!(s1.label, "w1");
        assert_eq!(hist.cursor(), 1);

        // Pushing from cursor 1 truncates entry 2 ("w2").
        hist.push(entry_with_wires("branch", 5));
        assert_eq!(hist.len(), 3);
        assert_eq!(hist.cursor(), 2);
        assert!(!hist.can_redo());
        assert_eq!(hist.undo().map(|e| e.label.as_str()), Some("w1"));
        assert_eq!(hist.undo().map(|e| e.label.as_str()), Some("init"));
        assert!(hist.undo().is_none());
        Ok(())
    }

    #[test]
    fn enforces_max_entries_and_max_objects_without_dropping_active_entry() {
        let mut hist = History::with_limits(entry_with_wires("s0", 1), 3, 100);
        hist.push(entry_with_wires("s1", 1));
        hist.push(entry_with_wires("s2", 1));
        hist.push(entry_with_wires("s3", 1));
        assert_eq!(hist.len(), 3);
        assert_eq!(hist.current().map(|e| e.label.as_str()), Some("s3"));

        // Pushing a huge snapshot exceeding max_objects still retains at least 1 active snapshot.
        hist.push(entry_with_wires("huge", 500));
        assert_eq!(hist.len(), 1);
        assert_eq!(hist.cursor(), 0);
        assert_eq!(hist.current().map(|e| e.label.as_str()), Some("huge"));
    }

    #[test]
    fn session_history_commands_restore_snapshots_and_reject_invalid_bounds()
    -> Result<(), EngineError> {
        let mut s = Session::new();
        s.execute(
            "doc.load",
            &json!({ "name": "top.sch", "text": "v {xschem version=3.4.8}\n" }),
        )?;
        let rev_after_load = s.revision();

        // Simulate one recorded edit step using record_history.
        if let Some(sch) = s.document.as_schematic_mut() {
            sch.wires.push(Wire {
                a: Point::new(0.0, 0.0),
                b: Point::new(40.0, 0.0),
                props: Properties::default(),
            });
        }
        s.selection.wires.insert(0);
        s.record_history("Add wire", "sch.wire.add", false, 1);

        let list = s.execute("edit.history.list", &Value::Null)?;
        assert_eq!(list["len"], json!(2));
        assert_eq!(list["cursor"], json!(1));
        assert_eq!(list["can_undo"], json!(true));
        assert!(s.revision() > rev_after_load);

        let undone = s.execute("edit.undo", &Value::Null)?;
        assert_eq!(undone["cursor"], json!(0));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert!(s.selection.is_empty());

        let redone = s.execute("edit.redo", &Value::Null)?;
        assert_eq!(redone["cursor"], json!(1));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
        assert_eq!(s.selection.wires, [0].into_iter().collect());

        let jumped = s.execute("edit.history.goto", &json!({ "index": 0 }))?;
        assert_eq!(jumped["cursor"], json!(0));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));

        assert!(matches!(
            s.execute("edit.undo", &Value::Null),
            Err(EngineError::InvalidParams(_))
        ));
        assert!(matches!(
            s.execute("edit.history.goto", &json!({ "index": 99 })),
            Err(EngineError::InvalidParams(_))
        ));
        Ok(())
    }
}

#[cfg(test)]
mod history_tests;
