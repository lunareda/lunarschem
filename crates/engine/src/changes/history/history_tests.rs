// SPDX-License-Identifier: GPL-3.0-or-later
//! The saved mark, engine side (slice 2d). An entry id names a saved state; a
//! position in the timeline does not. These tests cover the entry cap, the
//! object cap, id reuse, the saved entry after undo / redo / goto, and the
//! `cursor` JSON of `edit.history.list`.

use std::collections::HashSet;

use ferroschem_core::{Document, Point, Properties, Wire};
use serde_json::{Value, json};

use super::{EntryId, History, HistoryEntry, MAX_HISTORY_ENTRIES};
use crate::selection::SelectionSet;
use crate::{EngineError, Session};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A session holding an empty schematic, as `doc.load` leaves it.
fn loaded() -> Result<Session, EngineError> {
    let mut s = Session::new();
    s.execute(
        "doc.load",
        &json!({ "name": "top.sch", "text": "v {xschem version=3.4.8}\n" }),
    )?;
    Ok(s)
}

/// One recorded edit: a wire is added and the change is a history step.
fn add_wire(s: &mut Session, label: &str) {
    if let Some(sch) = s.document.as_schematic_mut() {
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(40.0, 0.0),
            props: Properties::default(),
        });
    }
    s.record_history(label, "sch.wire.add", false, 1);
}

/// The id of the entry the session is at.
fn current(s: &Session) -> Result<EntryId, &'static str> {
    s.history().current_id().ok_or("no current entry")
}

/// A history entry with a fresh id, recorded in `seen`, which must not repeat one.
fn blank(seen: &mut HashSet<EntryId>, label: &str) -> Result<HistoryEntry, String> {
    let entry = HistoryEntry {
        id: EntryId::fresh(),
        label: label.to_owned(),
        command_id: "test.step".to_owned(),
        is_group: false,
        step_count: 1,
        document: Document::Schematic(ferroschem_core::Schematic::default()),
        document_name: None,
        selection: SelectionSet::default(),
        library_deltas: std::collections::BTreeMap::new(),
    };
    if seen.insert(entry.id) {
        Ok(entry)
    } else {
        Err(format!("entry id {:?} was reused", entry.id))
    }
}

#[test]
fn a_save_at_the_entry_cap_reads_changed_after_one_more_edit() -> TestResult {
    let mut s = loaded()?;
    // The loaded entry plus 127 edits fill the history to its cap.
    for n in 0..127 {
        add_wire(&mut s, &format!("Wire {n}"));
    }
    assert_eq!(s.history().len(), MAX_HISTORY_ENTRIES);
    let saved = current(&s)?;
    assert!(s.matches_history_entry(saved), "just saved");

    add_wire(&mut s, "one more");
    assert_eq!(s.history().len(), MAX_HISTORY_ENTRIES, "still at the cap");
    assert!(
        !s.matches_history_entry(saved),
        "the oldest entry went, the saved one is not current"
    );
    Ok(())
}

#[test]
fn a_save_then_200_edits_reads_changed_and_undoing_never_reads_saved() -> TestResult {
    let mut s = loaded()?;
    for n in 0..127 {
        add_wire(&mut s, &format!("Wire {n}"));
    }
    let saved = current(&s)?;
    for n in 0..200 {
        add_wire(&mut s, &format!("Later {n}"));
        assert!(!s.matches_history_entry(saved), "edit {n} reads as saved");
    }
    assert_eq!(s.history().len(), MAX_HISTORY_ENTRIES);
    assert!(!s.history().entries().iter().any(|e| e.id == saved));

    // Undo as far as the history goes: the saved entry was evicted, so no step reads saved.
    let mut undone = 0_usize;
    while s.execute("edit.undo", &Value::Null).is_ok() {
        undone += 1;
        assert!(
            !s.matches_history_entry(saved),
            "undo {undone} reads as saved"
        );
    }
    assert_eq!(undone, MAX_HISTORY_ENTRIES - 1);
    Ok(())
}

#[test]
fn the_object_cap_evicts_the_saved_entry_and_reads_changed() -> TestResult {
    let mut s = loaded()?;
    // A budget of 100 objects: a few growing snapshots exceed it.
    let initial = s.history().current().cloned().ok_or("no current entry")?;
    s.history = History::with_limits(initial, MAX_HISTORY_ENTRIES, 100);
    let saved = current(&s)?;
    assert!(s.matches_history_entry(saved));

    for n in 0..20 {
        add_wire(&mut s, &format!("Wire {n}"));
    }
    assert!(
        s.history().len() < 21,
        "the object cap evicted entries: {}",
        s.history().len()
    );
    assert!(!s.history().entries().iter().any(|e| e.id == saved));
    assert!(!s.matches_history_entry(saved));
    Ok(())
}

#[test]
fn saving_edit_then_undo_reads_unchanged() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "A");
    let saved = current(&s)?;
    add_wire(&mut s, "B");
    assert!(!s.matches_history_entry(saved), "after the edit");
    s.execute("edit.undo", &Value::Null)?;
    assert!(s.matches_history_entry(saved), "undo back to the save");
    Ok(())
}

#[test]
fn saving_then_undo_then_redo_reads_unchanged() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "A");
    let saved = current(&s)?;
    s.execute("edit.undo", &Value::Null)?;
    assert!(!s.matches_history_entry(saved), "after the undo");
    s.execute("edit.redo", &Value::Null)?;
    assert!(s.matches_history_entry(saved), "redo back to the save");
    Ok(())
}

#[test]
fn saving_then_undo_then_a_different_edit_reads_changed() -> TestResult {
    // The redo tail is cut, so the cursor is back at the saved position.
    let mut s = loaded()?;
    add_wire(&mut s, "A");
    let saved = current(&s)?;
    s.execute("edit.undo", &Value::Null)?;
    add_wire(&mut s, "C");
    assert_eq!(s.history().cursor(), 1, "same position as the save");
    assert!(!s.matches_history_entry(saved));
    Ok(())
}

#[test]
fn goto_the_saved_entry_reads_unchanged() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "A");
    let saved = current(&s)?;
    let saved_index = s
        .history()
        .entries()
        .iter()
        .position(|e| e.id == saved)
        .ok_or("saved entry missing")?;
    add_wire(&mut s, "B");
    add_wire(&mut s, "C");
    assert!(!s.matches_history_entry(saved));
    s.execute("edit.history.goto", &json!({ "index": saved_index }))?;
    assert!(s.matches_history_entry(saved), "goto the save reads saved");
    Ok(())
}

#[test]
fn doc_load_and_doc_new_after_a_save_read_changed() -> TestResult {
    let mut s = loaded()?;
    let saved = current(&s)?;
    assert_eq!(s.history().cursor(), 0);
    s.execute(
        "doc.load",
        &json!({ "name": "top.sch", "text": "v {xschem version=3.4.8}\n" }),
    )?;
    assert!(
        !s.matches_history_entry(saved),
        "doc.load replaced the document"
    );

    let saved = current(&s)?;
    s.execute("doc.new", &json!({ "name": "other.sch" }))?;
    assert!(
        !s.matches_history_entry(saved),
        "doc.new replaced the document"
    );
    Ok(())
}

#[test]
fn entry_ids_are_never_reused_across_push_reset_undo_and_eviction() -> TestResult {
    let mut seen = HashSet::new();
    let first = blank(&mut seen, "init")?;
    let mut hist = History::with_limits(first, 3, 1000);
    hist.push(blank(&mut seen, "s1")?);
    hist.push(blank(&mut seen, "s2")?);
    hist.push(blank(&mut seen, "s3")?); // evicts "init"
    hist.undo();
    hist.undo(); // cursor on "s1"
    hist.push(blank(&mut seen, "b1")?); // cuts "s2" and "s3"
    hist.push(blank(&mut seen, "b2")?);
    hist.push(blank(&mut seen, "b3")?); // evicts "s1"
    let before_reset = hist.current_id();
    hist.reset(blank(&mut seen, "reset")?);
    assert_ne!(hist.current_id(), before_reset);
    hist.push(blank(&mut seen, "after reset")?);
    let last = hist.current_id().ok_or("no current entry")?;
    assert_eq!(seen.len(), 9, "every entry got its own id");
    assert!(seen.contains(&last));
    Ok(())
}

#[test]
fn edit_history_list_cursor_is_still_the_position() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "A");
    add_wire(&mut s, "B");
    let list = s.execute("edit.history.list", &Value::Null)?;
    assert_eq!(list["cursor"], json!(2));
    assert_eq!(list["entries"][2]["active"], json!(true));

    s.execute("edit.undo", &Value::Null)?;
    let list = s.execute("edit.history.list", &Value::Null)?;
    assert_eq!(list["cursor"], json!(1));

    // Past the entry cap, the cursor is still the index into the list.
    for n in 0..130 {
        add_wire(&mut s, &format!("Wire {n}"));
    }
    let list = s.execute("edit.history.list", &Value::Null)?;
    assert_eq!(list["len"], json!(MAX_HISTORY_ENTRIES));
    assert_eq!(list["cursor"], json!(MAX_HISTORY_ENTRIES - 1));
    assert_eq!(
        list["entries"][MAX_HISTORY_ENTRIES - 1]["active"],
        json!(true)
    );
    Ok(())
}
