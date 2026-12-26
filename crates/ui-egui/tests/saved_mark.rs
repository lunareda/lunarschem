// SPDX-License-Identifier: GPL-3.0-or-later
//! Slice 2d: the saved mark in the headless app. A tab reads as changed or
//! unchanged by the history entry it stands on. Undo, redo, goto and the cap
//! are checked in the engine's `history_tests`; here the UI asks before
//! closing a changed tab, and documents replaced or opened read as they should.

mod dock_support;

use dock_support::Harness;
use lunarschem_core::Point;
use lunarschem_ui_egui::{PlatformRequest, SheetFile, WireElbowMode, builtin_samples};
use serde_json::json;

const TOP: &str = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
const SUB: &str = "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n";
const OTHER: &str = "v {xschem version=3.4.8}\nN 0 0 100 0 {lab=b}\n";

/// Draw a wire at height `y` on the shown sheet, as one history step.
fn wire_at(h: &mut Harness, y: f64) {
    h.app.commit_wire(
        Point::new(0.0, y),
        Point::new(40.0, y),
        WireElbowMode::HorizontalFirst,
    );
}

/// Save the shown tab to `/designs/kept.lsch` through the host's answer.
/// Returns the tab and the save id.
fn save_shown(h: &mut Harness) -> Result<(u64, u64), String> {
    h.app.drain_platform_requests();
    h.app.request_save();
    let requests = h.app.drain_platform_requests();
    let (tab, save) = match requests.as_slice() {
        [
            PlatformRequest::SaveFileAsDialog {
                save_id, tab_id, ..
            }
            | PlatformRequest::SaveFile {
                save_id, tab_id, ..
            },
        ] => (*tab_id, *save_id),
        other => return Err(format!("expected one save, got {other:?}")),
    };
    if h.app
        .finish_save(tab, save, Some("/designs/kept.lsch".to_owned()))
    {
        Ok((tab, save))
    } else {
        Err(format!("the save {save} of tab {tab} was not applied"))
    }
}

/// Save tab `id` by showing it first, and show the tab that was shown before.
fn save_in_background(h: &mut Harness, id: u64) -> Result<(), String> {
    let back = h.app.active_tab_id();
    h.app.switch_tab(index_of(h, id)?);
    save_shown(h)?;
    h.app.switch_tab(index_of(h, back)?);
    Ok(())
}

/// Index of tab `id` in the tab strip.
fn index_of(h: &Harness, id: u64) -> Result<usize, String> {
    h.app
        .tab_summaries()
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("tab {id} is gone"))
}

/// Whether tab `id` reads as changed; `None` once it has closed.
fn dirty(h: &Harness, id: u64) -> Option<bool> {
    h.app
        .tab_summaries()
        .iter()
        .find(|t| t.id == id)
        .map(|t| t.dirty)
}

/// Whether the question about closing tab `id` is open after asking.
fn asks_to_close(h: &mut Harness, id: u64) -> Result<bool, String> {
    let index = index_of(h, id)?;
    let closed = h.app.request_close_tab(index);
    Ok(!closed && h.app.pending_tab_close.is_some())
}

/// Open a built-in schematic that is not open yet, and show it.
fn open_second_sample(h: &mut Harness) -> Result<(), String> {
    let sample = builtin_samples()
        .get(1)
        .ok_or("the built-in samples have no second entry")?;
    h.app.open_sample(sample);
    h.idle(3);
    Ok(())
}

#[test]
fn save_undo_then_a_different_edit_asks_before_closing_the_shown_tab() -> Result<(), String> {
    let mut h = Harness::new();
    let tab = h.app.active_tab_id();
    wire_at(&mut h, 200.0);
    save_shown(&mut h)?;
    assert_eq!(dirty(&h, tab), Some(false), "saved");

    h.app.undo()?;
    assert_eq!(dirty(&h, tab), Some(true), "undone past the save");
    wire_at(&mut h, 300.0);
    assert_eq!(dirty(&h, tab), Some(true), "a different edit");
    assert!(asks_to_close(&mut h, tab)?, "closing must ask first");
    assert_eq!(dirty(&h, tab), Some(true));
    Ok(())
}

#[test]
fn save_undo_then_a_different_edit_asks_before_closing_a_background_tab() -> Result<(), String> {
    let mut h = Harness::new();
    let first = h.app.active_tab_id();
    wire_at(&mut h, 200.0);
    let shown = h.app.open_new_tab();
    h.idle(3);

    // Save the first tab while it is in the background, then undo and edit it.
    h.app.switch_tab(index_of(&h, first)?);
    save_shown(&mut h)?;
    h.app.undo()?;
    wire_at(&mut h, 300.0);
    h.app.switch_tab(index_of(&h, shown)?);

    assert_eq!(h.app.active_tab_id(), shown);
    assert_eq!(dirty(&h, first), Some(true));
    assert!(
        asks_to_close(&mut h, first)?,
        "a background tab must ask too"
    );
    assert_eq!(
        h.app.active_tab_id(),
        shown,
        "the question changed the view"
    );
    Ok(())
}

#[test]
fn doc_load_and_doc_new_through_the_session_read_changed_in_the_shown_tab() -> Result<(), String> {
    let mut h = Harness::new();
    let tab = h.app.active_tab_id();
    save_shown(&mut h)?;
    assert_eq!(dirty(&h, tab), Some(false));

    h.app
        .session
        .execute("doc.load", &json!({ "name": "other.sch", "text": OTHER }))
        .map_err(|e| e.to_string())?;
    assert_eq!(dirty(&h, tab), Some(true), "doc.load");

    save_shown(&mut h)?;
    assert_eq!(dirty(&h, tab), Some(false));
    h.app
        .session
        .execute("doc.new", &json!({ "name": "fresh.sch" }))
        .map_err(|e| e.to_string())?;
    assert_eq!(dirty(&h, tab), Some(true), "doc.new");
    Ok(())
}

#[test]
fn doc_load_and_doc_new_through_the_session_read_changed_in_a_background_tab() -> Result<(), String>
{
    for command in ["doc.load", "doc.new"] {
        let mut h = Harness::new();
        let first = h.app.active_tab_id();
        let shown = h.app.open_new_tab();
        h.idle(3);
        save_in_background(&mut h, first)?;
        assert_eq!(dirty(&h, first), Some(false), "{command}: saved");

        // Replace the background document through the command engine.
        h.app.switch_tab(index_of(&h, first)?);
        let params = if command == "doc.load" {
            json!({ "name": "other.sch", "text": OTHER })
        } else {
            json!({ "name": "fresh.sch" })
        };
        h.app
            .session
            .execute(command, &params)
            .map_err(|e| e.to_string())?;
        h.app.switch_tab(index_of(&h, shown)?);

        assert_eq!(dirty(&h, first), Some(true), "{command} in the background");
        assert_eq!(h.app.active_tab_id(), shown);
    }
    Ok(())
}

#[test]
fn a_new_tab_and_an_opened_document_and_a_sample_read_unchanged() -> Result<(), String> {
    let mut h = Harness::new();
    let blank = h.app.open_new_tab();
    h.idle(3);
    assert_eq!(dirty(&h, blank), Some(false), "a new tab");

    let opened = h
        .app
        .open_document("kept.lsch", OTHER, Some("/designs/kept.lsch".to_owned()))?;
    h.idle(3);
    assert_eq!(dirty(&h, opened), Some(false), "an opened document");

    open_second_sample(&mut h)?;
    let sample = h.app.active_tab_id();
    assert_eq!(dirty(&h, sample), Some(false), "a built-in sample");
    Ok(())
}

#[test]
fn a_child_edited_and_left_by_ascending_still_asks_before_the_root_closes() -> Result<(), String> {
    // The child edit lives only in the library, not in a file: the root tab must not
    // read as saved after ascending.
    let mut h = Harness::new();
    h.app.register_schematic_text("subcell.sch", SUB)?;
    h.app.load_document_text("top.sch", TOP)?;
    h.idle(3);
    let tab = h.app.active_tab_id();
    save_shown(&mut h)?;

    h.app.descend_hierarchy("x1")?;
    h.idle(2);
    wire_at(&mut h, 200.0);
    h.app.ascend_hierarchy()?;
    h.idle(2);
    assert_eq!(dirty(&h, tab), Some(true), "changed after ascending");
    assert!(asks_to_close(&mut h, tab)?, "closing must ask first");
    Ok(())
}

/// A save request: its id, the path or suggested name, the top sheet's text
/// (none for Save As), and the subcircuit sheets as name and text.
type QueuedSave = (u64, String, Option<String>, Vec<(String, String)>);

/// The save requests queued so far.
fn queued_saves(h: &mut Harness) -> Vec<QueuedSave> {
    let sheets = |list: Vec<SheetFile>| -> Vec<(String, String)> {
        list.into_iter().map(|s| (s.name, s.text)).collect()
    };
    h.app
        .drain_platform_requests()
        .into_iter()
        .filter_map(|request| match request {
            PlatformRequest::SaveFile {
                save_id,
                path,
                text,
                sheets: list,
                ..
            } => Some((save_id, path, Some(text), sheets(list))),
            PlatformRequest::SaveFileAsDialog {
                save_id,
                suggested_name,
                sheets: list,
                ..
            } => Some((save_id, suggested_name, None, sheets(list))),
            _ => None,
        })
        .collect()
}

#[test]
fn saving_inside_a_subcircuit_writes_each_sheet_to_its_own_file() -> Result<(), String> {
    // Save inside a child used to export the sheet shown to the tab's path,
    // the parent's file.
    let mut h = Harness::new();
    let tab = h
        .app
        .open_document("top.sch", TOP, Some("/designs/top.sch".to_owned()))?;
    h.app.register_schematic_text("subcell.sch", SUB)?;
    h.idle(3);
    h.app.descend_hierarchy("x1")?;
    h.idle(2);
    wire_at(&mut h, 200.0);
    h.app.drain_platform_requests();

    h.app.request_save_as();
    assert_eq!(
        queued_saves(&mut h),
        [],
        "Save As names the top sheet's file"
    );

    h.app.request_save();
    let saves = queued_saves(&mut h);
    let [(save_id, path, Some(text), sheets)] = saves.as_slice() else {
        return Err(format!("expected one save, got {saves:?}"));
    };
    assert_eq!(path, "/designs/top.sch");
    assert!(text.contains("subcell.sym"), "the top sheet: {text}");
    assert!(!text.contains("lab=SUB"), "not the child sheet: {text}");
    let [(name, child)] = sheets.as_slice() else {
        return Err(format!("expected the child sheet, got {sheets:?}"));
    };
    assert_eq!(name, "subcell.sch");
    assert!(child.contains("N 0 200 40 200"), "with its edit: {child}");

    let shown = h.app.session.document_name.clone();
    assert!(
        h.app
            .finish_save(tab, *save_id, Some("/designs/top.sch".to_owned()))
    );
    assert_eq!(dirty(&h, tab), Some(false), "every sheet is written");
    assert_eq!(
        h.app.session.document_name, shown,
        "the child keeps its name"
    );
    assert_eq!(h.app.session.top_document_name(), Some("top.sch"));
    h.app.ascend_hierarchy()?;
    h.idle(2);
    assert_eq!(dirty(&h, tab), Some(false), "and stays so at the top");
    Ok(())
}
