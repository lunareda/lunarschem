// SPDX-License-Identifier: GPL-3.0-or-later
//! The saved mark, engine side (slice 2d). An entry id names a saved state; a
//! position in the timeline does not. These tests cover the entry cap, the
//! object cap, id reuse, the saved entry after undo / redo / goto, and the
//! `cursor` JSON of `edit.history.list`.

use std::collections::HashSet;

use ferroschem_core::{Document, Point, Properties, SymbolResolver, Wire};
use serde_json::{Value, json};

use super::{EntryId, History, HistoryEntry, MAX_HISTORY_ENTRIES, text_fingerprint};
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
        source: "user".to_owned(),
        diff_summary: String::new(),
        bookmark: None,
        is_group: false,
        step_count: 1,
        document: Document::Schematic(ferroschem_core::Schematic::default()),
        document_name: None,
        selection: SelectionSet::default(),
        library_deltas: std::collections::BTreeMap::new(),
        library_unsaved_before: std::collections::BTreeMap::new(),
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

#[test]
fn noop_goto_keeps_revision_and_exact_entry_restores_sim_freshness() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "W1");
    let ds = ferrowave::WaveformDataset::default();
    s.sim_dataset = Some(ds);
    s.mark_sim_fresh();
    assert!(!s.is_sim_stale());

    let rev_before = s.revision();
    let doc_rev_before = s.document_revision();
    s.execute("edit.history.goto", &json!({ "index": 1 }))?;
    assert_eq!(s.revision(), rev_before);
    assert_eq!(s.document_revision(), doc_rev_before);
    assert!(!s.is_sim_stale());

    add_wire(&mut s, "W2");
    assert!(s.is_sim_stale());

    s.execute("edit.undo", &Value::Null)?;
    assert!(
        !s.is_sim_stale(),
        "returning to simulated snapshot clears staleness"
    );

    s.execute("edit.redo", &Value::Null)?;
    assert!(s.is_sim_stale());

    s.execute("edit.history.goto", &json!({ "index": 1 }))?;
    assert!(
        !s.is_sim_stale(),
        "scrubbing back to simulated snapshot clears staleness"
    );
    Ok(())
}

#[test]
fn hierarchical_doc_replace_syncs_unsaved_sheets_and_batch_rollback() -> TestResult {
    let mut s = loaded()?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "subcell.sym",
            "text": "v {xschem version=3.4.8}\nG {}\nK {type=subcircuit}\n"
        }),
    )?;
    s.execute(
        "lib.register_schematic",
        &json!({
            "name": "subcell.sch",
            "text": "v {xschem version=3.4.8}\nT {OLD_TEXT} 0 0 0 0 0.4 0.4 {}\n"
        }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "subcell.sym", "pos": [0.0, 0.0], "props": { "name": "x1" } }),
    )?;
    assert!(s.unsaved_sheets.is_empty());

    // Hierarchical replace modifies subcell.sch and marks it unsaved.
    s.execute(
        "doc.replace",
        &json!({ "query": "OLD_TEXT", "replacement": "NEW_TEXT", "scope": "hierarchy" }),
    )?;
    assert!(s.unsaved_sheets.contains("subcell.sch"));
    assert_eq!(
        s.library
            .resolve_subcircuit("subcell.sch")
            .and_then(|sch| sch.graphics.texts.first())
            .map(|t| t.text.as_str()),
        Some("NEW_TEXT")
    );

    // Undo restores subcell.sch and clears unsaved_sheets.
    s.execute("edit.undo", &Value::Null)?;
    assert!(!s.unsaved_sheets.contains("subcell.sch"));
    assert_eq!(
        s.library
            .resolve_subcircuit("subcell.sch")
            .and_then(|sch| sch.graphics.texts.first())
            .map(|t| t.text.as_str()),
        Some("OLD_TEXT")
    );

    // Redo re-applies and marks subcell.sch unsaved again.
    s.execute("edit.redo", &Value::Null)?;
    assert!(s.unsaved_sheets.contains("subcell.sch"));

    // Mid-batch abort after doc.replace rolls back library and unsaved_sheets.
    s.execute("edit.undo", &Value::Null)?;
    assert!(
        s.execute(
            "edit.batch",
            &json!({
                "label": "Failing hierarchy batch",
                "commands": [
                    { "id": "doc.replace", "params": { "query": "OLD_TEXT", "replacement": "BAD", "scope": "hierarchy" } },
                    { "id": "sch.instance.delete", "params": { "indices": [999] } }
                ]
            })
        )
        .is_err()
    );
    assert!(!s.unsaved_sheets.contains("subcell.sch"));
    assert_eq!(
        s.library
            .resolve_subcircuit("subcell.sch")
            .and_then(|sch| sch.graphics.texts.first())
            .map(|t| t.text.as_str()),
        Some("OLD_TEXT")
    );
    Ok(())
}

#[test]
fn history_diff_bookmark_restore_and_branch_recovery_work_cleanly() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "W1");
    add_wire(&mut s, "W2");
    add_wire(&mut s, "W3");

    // Diff between index 0 and 2 shows +2 wires.
    let diff = s.execute("edit.history.diff", &json!({ "from": 0, "to": 2 }))?;
    assert_eq!(diff["summary"], json!("+2 wires"));
    assert_eq!(diff["is_empty"], json!(false));

    // Bookmarking does not bump document_revision or break saved mark.
    let doc_rev = s.document_revision();
    let saved = current(&s)?;
    s.execute(
        "edit.history.bookmark",
        &json!({ "index": 1, "name": "Baseline" }),
    )?;
    assert_eq!(s.document_revision(), doc_rev);
    assert!(s.matches_history_entry(saved));
    let list = s.execute("edit.history.list", &Value::Null)?;
    assert_eq!(list["entries"][1]["bookmark"], json!("Baseline"));

    // Scrub back to step 1 and restore step 1 as a new edit: intermediate steps 2 & 3 remain!
    s.execute("edit.history.goto", &json!({ "index": 1 }))?;
    let restored = s.execute("edit.history.restore", &json!({ "index": 1 }))?;
    assert_eq!(s.history().len(), 5);
    assert_eq!(restored["cursor"], json!(4));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));

    // Undo to index 1 and make a new branching edit -> overwrites steps 2..=4 into archived_branch.
    s.execute("edit.history.goto", &json!({ "index": 1 }))?;
    add_wire(&mut s, "BranchA");
    assert_eq!(s.history().len(), 3);
    assert!(s.history().archived_branch().is_some());

    // Recover overwritten branch restores the 3 replaced steps and archives BranchA.
    let recovered = s.execute("edit.history.restore_branch", &Value::Null)?;
    assert_eq!(s.history().len(), 5);
    assert_eq!(recovered["cursor"], json!(4));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));

    // Recovering again swaps back to BranchA!
    s.execute("edit.history.restore_branch", &Value::Null)?;
    assert_eq!(s.history().len(), 3);
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(2));
    Ok(())
}

#[test]
fn object_cap_evicts_archived_branch_before_live_entries() -> TestResult {
    let mut s = loaded()?;
    let initial = s.history().current().cloned().ok_or("no initial")?;
    s.history = History::with_limits(initial, MAX_HISTORY_ENTRIES, 5);
    add_wire(&mut s, "W1");
    add_wire(&mut s, "W2");
    s.execute("edit.undo", &Value::Null)?;
    // Branching archives W2, then pushing W3 exceeds max_objects=5 -> archived branch evicted first.
    add_wire(&mut s, "W3");
    assert!(s.history().archived_branch().is_none());
    assert!(s.history().len() >= 2);
    Ok(())
}

/// The text a save of `s` writes to its file, as the host writes it.
fn saved_text(s: &mut Session) -> Result<String, Box<dyn std::error::Error>> {
    let out = s.execute("doc.export", &json!({ "format": "xschem", "sheet": "top" }))?;
    Ok(out["text"].as_str().ok_or("no text")?.to_owned())
}

/// A new session that opened `text` from its file.
fn opened(text: &str) -> Result<Session, EngineError> {
    let mut s = Session::new();
    s.execute("doc.load", &json!({ "name": "top.sch", "text": text }))?;
    Ok(s)
}

#[test]
fn a_kept_history_comes_back_with_its_bookmark_cursor_and_saved_mark() -> TestResult {
    let mut s = loaded()?;
    for n in 0..4 {
        add_wire(&mut s, &format!("Wire {n}"));
    }
    s.execute(
        "edit.history.bookmark",
        &json!({ "index": 2, "name": "two wires" }),
    )?;
    // Saved one step back, with one step to redo.
    s.execute("edit.undo", &Value::Null)?;
    let text = saved_text(&mut s)?;
    let fingerprint = text_fingerprint(&text);
    let kept = s.execute(
        "edit.history.export",
        &json!({ "fingerprint": fingerprint }),
    )?;
    // Through JSON text, as a host keeps it.
    let stored: Value = serde_json::from_str(&serde_json::to_string(&kept["history"])?)?;

    let mut t = opened(&text)?;
    let saved = current(&t)?;
    t.execute(
        "edit.history.import",
        &json!({ "history": stored, "fingerprint": fingerprint }),
    )?;
    let list = t.execute("edit.history.list", &Value::Null)?;
    assert_eq!(list["len"], json!(5));
    assert_eq!(list["cursor"], json!(3));
    assert_eq!(list["entries"][2]["bookmark"], json!("two wires"));
    assert!(
        t.matches_history_entry(saved),
        "the loaded entry keeps the saved mark"
    );
    t.execute("edit.redo", &Value::Null)?;
    assert_eq!(t.execute("sch.wire.count", &Value::Null)?, json!(4));
    for _ in 0..4 {
        t.execute("edit.undo", &Value::Null)?;
    }
    assert_eq!(t.execute("sch.wire.count", &Value::Null)?, json!(0));
    Ok(())
}

#[test]
fn a_kept_history_for_other_text_or_a_damaged_one_is_refused_and_changes_nothing() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "Wire");
    let text = saved_text(&mut s)?;
    let fp = text_fingerprint(&text);
    let kept = s.execute("edit.history.export", &json!({ "fingerprint": fp }))?["history"].clone();

    let mut damaged = kept.clone();
    damaged["entries"][0]["text"] = json!("(schematic (wire");
    let mut far_cursor = kept.clone();
    far_cursor["cursor"] = json!(u64::MAX);
    let mut newer = kept.clone();
    newer["version"] = json!(99);
    let cases = [
        (
            kept.clone(),
            text_fingerprint(&format!("{text}\n")),
            "file changed outside",
        ),
        (damaged, fp.clone(), "snapshot text does not read"),
        (far_cursor, fp.clone(), "cursor out of range"),
        (newer, fp.clone(), "newer layout"),
        (
            json!({ "format": "ferroschem-history", "version": 1 }),
            fp.clone(),
            "no entries",
        ),
    ];
    for (blob, fingerprint, why) in cases {
        let mut t = opened(&text)?;
        let result = t.execute(
            "edit.history.import",
            &json!({ "history": blob, "fingerprint": fingerprint }),
        );
        assert!(result.is_err(), "{why}: imported");
        assert_eq!(t.history().len(), 1, "{why}: history changed");
    }

    // A document edited since it was opened keeps its own history.
    let mut t = opened(&text)?;
    add_wire(&mut t, "edit");
    let result = t.execute(
        "edit.history.import",
        &json!({ "history": kept, "fingerprint": fp }),
    );
    assert!(result.is_err());
    assert_eq!(t.history().len(), 2);
    Ok(())
}

#[test]
fn export_stops_at_a_subcircuit_change_and_clear_keeps_the_saved_mark() -> TestResult {
    let mut s = loaded()?;
    add_wire(&mut s, "before");
    let sub = ferroschem_core::Schematic::default();
    let mut deltas = std::collections::BTreeMap::new();
    deltas.insert("sub.sch".to_owned(), (sub.clone(), sub));
    s.record_history_with_library_deltas(
        "edit sub",
        "hier.ascend",
        false,
        1,
        deltas,
        std::collections::BTreeMap::new(),
    );
    add_wire(&mut s, "after");
    let kept = s.execute("edit.history.export", &json!({ "fingerprint": "f" }))?;
    assert_eq!(
        kept["entries"],
        json!(2),
        "kept from the subcircuit change on"
    );
    assert_eq!(kept["history"]["cursor"], json!(1));

    let saved = current(&s)?;
    let cleared = s.execute("edit.history.clear", &Value::Null)?;
    assert_eq!(cleared["dropped"], json!(3));
    assert_eq!(s.history().len(), 1);
    assert!(s.matches_history_entry(saved));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(2));
    Ok(())
}
