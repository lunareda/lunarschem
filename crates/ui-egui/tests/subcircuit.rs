// SPDX-License-Identifier: GPL-3.0-or-later
//! "Make Subcircuit...": from the menu entry over the question for a name to the files a save writes,
//! and "Dissolve Subcircuit".

mod dock_support;

use dock_support::Harness;
use egui::{Event, Key, Modifiers};
use lunarschem_ui_egui::PlatformRequest;
use serde_json::{Value, json};

fn run(h: &mut Harness, command: &str, params: Value) -> Result<Value, String> {
    let done = h.app.session.execute(command, &params);
    done.map_err(|e| e.to_string())
}

/// Two resistors in a row, both selected.
fn two_resistors() -> Result<Harness, String> {
    let mut h = Harness::new();
    run(&mut h, "doc.new", json!({ "name": "top.sch" }))?;
    for (name, y) in [("R1", 0), ("R2", 60)] {
        let part = json!({ "symbol": "devices/res.sym", "pos": [0, y], "props": { "name": name } });
        run(&mut h, "sch.instance.place", part)?;
    }
    run(&mut h, "sel.all", json!({}))?;
    h.idle(3);
    Ok(h)
}

fn names(h: &Harness) -> Vec<String> {
    let sheet = h.app.session.document.as_schematic();
    let instances = sheet.into_iter().flat_map(|s| &s.instances);
    let named = instances.filter_map(|i| i.instance_name());
    named.map(str::to_owned).collect()
}

fn type_name(h: &mut Harness, name: &str) {
    if let Some(dialog) = &mut h.app.subcircuit_dialog {
        name.clone_into(&mut dialog.name);
    }
}

#[test]
fn a_subcircuit_is_named_made_saved_and_dissolved() -> Result<(), String> {
    let mut h = two_resistors()?;
    h.app.open_subcircuit_dialog();
    h.idle(3);
    // A name that is in use stays in the question, with the reason.
    type_name(&mut h, "top");
    h.click("modal.subcircuit.confirm")?;
    h.idle(2);
    let error = h
        .app
        .subcircuit_dialog
        .as_ref()
        .and_then(|d| d.error.clone());
    assert!(error.is_some_and(|e| e.contains("choose another name")));
    assert_eq!(names(&h), ["R1", "R2"]);

    // Typing then replaces the name that was refused, also when Enter follows at once.
    let enter = Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![Event::Text("pair".to_owned()), enter]);
    h.idle(3);
    assert!(h.app.subcircuit_dialog.is_none());
    assert_eq!(names(&h), ["x1"]);

    // Both new files are written with the design.
    let tab = h.app.active_tab_id();
    h.app
        .mark_tab_saved(tab, Some("/designs/top.sch".to_owned()));
    h.app.drain_platform_requests();
    h.app.request_save();
    let saved: Vec<String> = h
        .app
        .drain_platform_requests()
        .into_iter()
        .filter_map(|request| match request {
            PlatformRequest::SaveFile { sheets, .. } => Some(sheets),
            _ => None,
        })
        .flatten()
        .map(|sheet| sheet.name)
        .collect();
    assert_eq!(saved, ["pair.sch", "pair.sym"]);

    // What was kept of unsaved work brings back the sheet and its symbol.
    let sheets = h.app.unsaved_sheets(tab)?;
    let text = run(&mut h, "doc.export", json!({ "format": "xschem" }))?;
    let text = text["text"].as_str().unwrap_or_default().to_owned();
    let mut again = Harness::new();
    again.app.open_document_in_new_tab("top.sch", &text, None)?;
    again.app.finish_recovered_tab(&text, &sheets, None);
    let restored = again.app.active_tab_id();
    assert_eq!(again.app.unsaved_sheets(restored)?.len(), 2);
    run(&mut again, "hier.descend", json!({ "instance": "x1" }))?;
    assert!(names(&again).contains(&"R2".to_owned()));

    h.app.dissolve_subcircuit();
    h.idle(2);
    assert_eq!(names(&h), ["R1", "R2"]);
    Ok(())
}
