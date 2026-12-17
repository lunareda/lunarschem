// SPDX-License-Identifier: GPL-3.0-or-later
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
        source: "user".to_owned(),
        diff_summary: String::new(),
        bookmark: None,
        is_group: false,
        step_count: 1,
        document: Document::Schematic(sch),
        document_name: Some("test.sch".to_owned()),
        selection: SelectionSet::default(),
        library_deltas: BTreeMap::new(),
        library_unsaved_before: BTreeMap::new(),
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
fn session_history_commands_restore_snapshots_and_reject_invalid_bounds() -> Result<(), EngineError>
{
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
