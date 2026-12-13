// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeSet;

use super::*;
use crate::EngineError;

#[test]
fn catalog_ids_are_unique_and_every_command_dispatches() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let catalog = command_catalog();
    let mut seen = BTreeSet::new();

    for meta in &catalog {
        assert!(
            seen.insert(meta.id),
            "duplicate command id in catalog: {}",
            meta.id
        );
        let res = s.execute(meta.id, &json!({}));
        assert!(
            !matches!(res, Err(EngineError::UnknownCommand(_))),
            "command `{}` is listed in catalog but missing from Session::execute",
            meta.id
        );
    }

    let listed = s.execute("cmd.list", &Value::Null)?;
    let arr = listed
        .get("commands")
        .and_then(Value::as_array)
        .ok_or("missing commands array")?;
    assert_eq!(arr.len(), catalog.len());
    Ok(())
}

#[test]
fn enablement_tracks_document_kind_selection_hierarchy_and_history() -> Result<(), EngineError> {
    let mut s = Session::new();
    assert!(s.is_enabled("net.list"));
    assert!(s.is_enabled("sch.wire.add"));
    assert!(!s.is_enabled("sch.wire.delete"));
    assert!(!s.is_enabled("edit.delete"));
    assert!(!s.is_enabled("sel.clear"));
    assert!(!s.is_enabled("edit.undo"));
    assert!(!s.is_enabled("edit.redo"));
    assert!(!s.is_enabled("hier.ascend"));
    assert!(!s.is_enabled("hier.descend"));
    assert!(!s.is_enabled("nonexistent.cmd"));

    let sym_text =
        "v {xschem version=3.4.8}\nK {type=resistor}\nB 5 -2.5 -2.5 2.5 2.5 {name=P dir=inout}\n";
    s.execute("doc.load", &json!({ "text": sym_text }))?;
    assert!(!s.is_enabled("net.list"));
    assert!(!s.is_enabled("netlist.spice"));
    assert!(!s.is_enabled("netlist.verilog"));
    assert!(!s.is_enabled("netlist.vhdl"));
    assert!(!s.is_enabled("sch.wire.add"));
    assert!(s.is_enabled("view.render"));

    s.execute("sel.all", &Value::Null)?;
    assert!(s.is_enabled("sel.clear"));
    Ok(())
}
