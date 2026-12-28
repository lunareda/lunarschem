// SPDX-License-Identifier: GPL-3.0-or-later
//! The saved mark across subcircuit descent and ascent (slice 2d). Looking into
//! a child without editing it leaves the saved root document saved; editing a
//! child makes it changed, and that stays so after ascending, because the child
//! edit was kept in the library and not saved to a file, until the host writes
//! the child sheet to its own file.

use lunarschem_core::{Point, Properties, SymbolResolver, Wire};
use serde_json::{Value, json};

use crate::{EngineError, Session};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A top sheet with one instance `x1` of a registered subcircuit.
fn hierarchy() -> Result<Session, EngineError> {
    let mut s = Session::new();
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "subcell.sch", "text": "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n" }),
    )?;
    s.execute(
        "doc.load",
        &json!({
            "name": "top.sch",
            "text": "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n",
        }),
    )?;
    Ok(s)
}

/// Add a wire to the sheet shown and record it as a history step.
fn add_wire(s: &mut Session, label: &str) {
    if let Some(sch) = s.document.as_schematic_mut() {
        sch.wires.push(Wire {
            a: Point::new(0.0, 20.0),
            b: Point::new(40.0, 20.0),
            props: Properties::default(),
        });
    }
    s.record_history(label, "sch.wire.add", false, 1);
}

#[test]
fn descending_and_ascending_without_edits_keeps_a_saved_document_unchanged() -> TestResult {
    let mut s = hierarchy()?;
    let saved = s.history().current_id().ok_or("no current entry")?;
    assert!(s.matches_history_entry(saved));
    for round in 0..3 {
        s.execute("hier.descend", &json!({ "instance": "x1" }))?;
        assert!(
            s.matches_history_entry(saved),
            "inside the child, round {round}"
        );
        s.execute("hier.ascend", &Value::Null)?;
        assert!(
            s.matches_history_entry(saved),
            "back at the top, round {round}"
        );
    }
    Ok(())
}

#[test]
fn editing_a_child_reads_changed_while_inside() -> TestResult {
    let mut s = hierarchy()?;
    let saved = s.history().current_id().ok_or("no current entry")?;

    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    add_wire(&mut s, "Add child wire");
    assert!(
        !s.matches_history_entry(saved),
        "changed while inside the child"
    );
    Ok(())
}

#[test]
fn editing_a_child_reads_changed_while_inside_and_after_ascending() -> TestResult {
    let mut s = hierarchy()?;
    let saved = s.history().current_id().ok_or("no current entry")?;

    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    add_wire(&mut s, "Add child wire");
    assert!(
        !s.matches_history_entry(saved),
        "changed while inside the child"
    );

    s.execute("hier.ascend", &Value::Null)?;
    assert!(
        !s.matches_history_entry(saved),
        "still changed after ascending: the child edit is not saved"
    );

    // Looking into it again does not make the edit saved either.
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    assert!(
        !s.matches_history_entry(saved),
        "still changed inside again"
    );
    Ok(())
}

/// The `(name, text)` of each child sheet `doc.sheets.unsaved` lists.
fn unsaved(s: &mut Session) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let list = s.execute("doc.sheets.unsaved", &Value::Null)?;
    let mut out = Vec::new();
    for sheet in list.as_array().ok_or("not an array")? {
        let name = sheet.get("name").and_then(Value::as_str).ok_or("no name")?;
        let text = sheet.get("text").and_then(Value::as_str).ok_or("no text")?;
        out.push((name.to_owned(), text.to_owned()));
    }
    Ok(out)
}

#[test]
fn an_edited_child_is_listed_for_its_own_file_until_marked_saved() -> TestResult {
    let mut s = hierarchy()?;
    let saved = s.history().current_id().ok_or("no current entry")?;
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    assert_eq!(unsaved(&mut s)?, [], "looking is not editing");
    add_wire(&mut s, "Add child wire");

    // Inside the child, and again after ascending: the child sheet, under its
    // own name, with the new wire. The top sheet is never in the list.
    for place in ["inside", "after ascending"] {
        let sheets = unsaved(&mut s)?;
        let [(name, text)] = sheets.as_slice() else {
            return Err(format!("{place}: expected one sheet, got {sheets:?}").into());
        };
        assert_eq!(name, "subcell.sch", "{place}");
        assert!(text.contains("N 0 20 40 20"), "{place}: {text}");
        assert!(!text.contains("subcell.sym"), "{place}: not the top sheet");
        if place == "inside" {
            s.execute("hier.ascend", &Value::Null)?;
        }
    }
    assert!(!s.matches_history_entry(saved));

    s.execute(
        "doc.sheets.mark_saved",
        &json!({ "names": ["subcell.sch"] }),
    )?;
    assert_eq!(unsaved(&mut s)?, []);
    assert!(s.matches_history_entry(saved), "every sheet is in its file");

    // Saved inside the child, then left: still saved; a new edit is not.
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    add_wire(&mut s, "Another child wire");
    s.execute(
        "doc.sheets.mark_saved",
        &json!({ "names": ["subcell.sch"] }),
    )?;
    s.execute("hier.ascend", &Value::Null)?;
    assert!(s.matches_history_entry(saved));
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    add_wire(&mut s, "A third child wire");
    assert!(!s.matches_history_entry(saved));
    Ok(())
}

#[test]
fn subcircuit_refs_name_the_sheets_and_symbols_the_session_lacks() -> TestResult {
    let mut s = Session::new();
    s.execute(
        "doc.load",
        &json!({
            "name": "top.sch",
            "text": "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n",
        }),
    )?;
    let refs = s.execute("doc.subcircuit_refs", &Value::Null)?;
    assert_eq!(refs.get("symbols"), Some(&json!(["subcell.sym"])));
    assert_eq!(
        refs.get("schematics"),
        Some(&json!([["subcell.sch", "subcell.lsch", "subcell.fsch"]]))
    );

    // Once the sheet is there, what it refers to is asked for next.
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "subcell.sch", "text": "v {xschem version=3.4.8}\nC {inner.sym} 0 0 0 0 {name=x2}\n" }),
    )?;
    let refs = s.execute("doc.subcircuit_refs", &Value::Null)?;
    assert_eq!(
        refs.get("schematics"),
        Some(&json!([["inner.sch", "inner.lsch", "inner.fsch"]]))
    );
    Ok(())
}

#[test]
fn subcircuit_refs_name_a_symbol_that_only_a_built_in_answers() -> TestResult {
    // `nand2.lsym` matches the built-in digital gate by name; the host still has to look for a
    // file of that name, or a child sheet's own `nand2` is drawn and netlisted as the gate.
    let mut s = Session::new();
    s.execute(
        "doc.load",
        &json!({
            "name": "top.sch",
            "text": "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n",
        }),
    )?;
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "subcell.sch", "text": "v {xschem version=3.4.8}\nC {nand2.sym} 0 0 0 0 {name=x2}\n" }),
    )?;
    let refs = s.execute("doc.subcircuit_refs", &Value::Null)?;
    let symbols = refs
        .get("symbols")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    assert!(symbols.contains(&json!("nand2.sym")), "{refs}");

    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "nand2.sym",
            "text": "v {xschem version=3.4.8 file_version=1.2}\nK {type=subcircuit\nformat=\"@name @pinlist @symname\"}\nB 5 -42.5 -2.5 -37.5 2.5 {name=VDD dir=inout}\n",
        }),
    )?;
    let refs = s.execute("doc.subcircuit_refs", &Value::Null)?;
    let symbols = refs
        .get("symbols")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    assert!(!symbols.contains(&json!("nand2.sym")), "loaded now: {refs}");
    let resolver = s.resolver();
    let sym = resolver.resolve_symbol("nand2.sym").ok_or("unresolved")?;
    assert_eq!(sym.props.get("type"), Some("subcircuit"));
    Ok(())
}

/// A workspace testbench called `not.sym` used to replace the built-in inverter in every
/// sheet that placed `devices/digital/not.sym`.
#[test]
fn a_file_with_the_same_name_does_not_replace_a_built_in_symbol() -> TestResult {
    let mut s = Session::new();
    let builtin = "devices/digital/not.sym";
    s.ensure_symbol_loaded(builtin);
    let pins = |s: &Session| {
        s.resolver()
            .resolve_symbol(builtin)
            .map(|sym| sym.pins.len())
    };
    let before = pins(&s).ok_or("no built-in inverter")?;
    s.execute(
        "lib.register_symbol",
        &json!({ "name": "tests/not.sym", "text": "v {xschem version=3.4.8}\nK {type=subcircuit}\n" }),
    )?;
    s.ensure_symbol_loaded(builtin);
    assert_eq!(pins(&s), Some(before));
    Ok(())
}

#[test]
fn the_sheets_of_a_design_are_its_own_ones_down_the_hierarchy_as_they_are_now() -> TestResult {
    let mut s = hierarchy()?;
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "subcell.sch", "text": "v {xschem version=3.4.8}\nC {deep.sym} 0 0 0 0 {name=x1}\nC {devices/res.sym} 0 90 0 0 {name=R1}\n" }),
    )?;
    for name in ["deep.sch", "unused.sch"] {
        s.execute(
            "lib.register_schematic",
            &json!({ "name": name, "text": "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n" }),
        )?;
    }
    let names = |s: &Session| -> Vec<String> {
        let sheets = s.sheets_of_design().into_iter();
        sheets.map(|(name, _, _)| name).collect()
    };
    let all = ["deep.sch", "subcell.sch"];
    assert_eq!(names(&s), all);
    // From inside, with an edit that is in no file yet.
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    add_wire(&mut s, "Add wire");
    assert_eq!(names(&s), all);
    let sheets = s.sheets_of_design();
    let shown = sheets.iter().find(|(name, _, _)| name == "subcell.sch");
    assert!(shown.is_some_and(|(_, _, text)| text.contains("\nN 0 20 40 20")));
    Ok(())
}
