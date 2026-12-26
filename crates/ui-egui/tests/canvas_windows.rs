// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for documents in a window of their own (schematic
//! windows), run by the stand-in OS window renderer.

mod dock_support;

use dock_support::os_windows::{Windows, key_event};
use egui::{Key, Modifiers};
use lunarschem_ui_egui::{ActiveTool, LunarSchemUi, PlatformRequest};

/// A sheet with one wire.
const ONE_WIRE: &str = "v {xschem version=3.4.5 file_version=1.2}\nN 0 0 40 0 {}\n";
const B_WINDOW: &str = "b.sch - LunarSchem";
/// Its title while it has unsaved changes.
const B_EDITED: &str = "b.sch* - LunarSchem";

fn wires(app: &LunarSchemUi) -> usize {
    app.session
        .document
        .as_schematic()
        .map_or(0, |s| s.wires.len())
}

/// The sample in the main window, and `b.sch` moved to its own window.
fn with_b_in_a_window() -> Result<(Windows, u64, u64), String> {
    let mut w = Windows::new();
    let sample = w.h.app.active_tab_id();
    let b =
        w.h.app
            .open_document_in_new_tab("b.sch", ONE_WIRE, Some("/tmp/b.sch".to_owned()))?;
    w.idle(3);
    assert!(w.h.app.move_tab_to_window(b));
    w.idle(5);
    Ok((w, sample, b))
}

#[test]
fn a_document_in_its_own_window_is_edited_and_saved_there() -> Result<(), String> {
    let (mut w, sample, b) = with_b_in_a_window()?;
    // The main window moved on to the other document.
    assert_eq!(w.h.app.active_tab_id(), sample);
    assert!(w.says(B_WINDOW, "b.sch")?);
    let sample_wires = wires(&w.h.app);
    // Its tab brings the window forward instead of showing it here.
    assert!(!w.h.app.switch_tab(1));
    assert_eq!(w.h.app.active_tab_id(), sample);

    // Keys in the window act on its document and its own tools.
    w.key(B_WINDOW, Key::W, Modifiers::NONE);
    assert_eq!(w.h.app.active_tool, ActiveTool::Select);
    w.key(B_WINDOW, Key::Escape, Modifiers::NONE);
    w.key(B_WINDOW, Key::A, Modifiers::COMMAND);
    w.key(B_WINDOW, Key::Delete, Modifiers::NONE);
    assert_eq!(wires(&w.h.app), sample_wires);
    let b_dirty = |w: &Windows| w.h.app.tab_summaries().iter().any(|t| t.id == b && t.dirty);
    assert!(b_dirty(&w));
    assert!(w.shown(B_EDITED).is_ok());

    w.h.app.drain_platform_requests();
    w.key(B_EDITED, Key::S, Modifiers::COMMAND);
    let requests = w.h.app.drain_platform_requests();
    assert!(
        matches!(
            requests.as_slice(),
            [PlatformRequest::SaveFile { tab_id, .. } | PlatformRequest::SaveFileAsDialog { tab_id, .. }]
                if *tab_id == b
        ),
        "{requests:?}"
    );
    Ok(())
}

#[test]
fn closing_its_window_puts_the_document_back_unchanged() -> Result<(), String> {
    let (mut w, _, b) = with_b_in_a_window()?;
    w.key(B_WINDOW, Key::A, Modifiers::COMMAND);
    w.key(B_WINDOW, Key::Delete, Modifiers::NONE);

    w.os.borrow_mut().closing.insert(B_EDITED.to_owned());
    w.idle(3);
    assert!(!w.h.app.in_canvas_window(b));
    assert!(w.titles().is_empty());
    assert_eq!(w.h.app.active_tab_id(), b);
    assert_eq!(wires(&w.h.app), 0);
    assert!(w.h.app.is_active_dirty());

    // The close shortcut in the window does the same.
    assert!(w.h.app.move_tab_to_window(b));
    w.idle(3);
    w.send(B_EDITED, vec![key_event(Key::W, Modifiers::COMMAND)]);
    w.idle(3);
    assert_eq!(w.h.app.active_tab_id(), b);
    assert_eq!(w.h.app.tab_count(), 2);
    Ok(())
}

#[test]
fn the_main_window_always_keeps_a_document() -> Result<(), String> {
    let (mut w, sample, b) = with_b_in_a_window()?;
    // The only document left in the main window cannot go.
    assert!(!w.h.app.move_tab_to_window(sample));
    // Closing it brings the other one back from its window.
    assert!(w.h.app.close_tab(0));
    w.idle(3);
    assert_eq!(w.h.app.active_tab_id(), b);
    assert!(w.h.app.canvas_window_tabs().is_empty());
    assert!(w.titles().is_empty());
    Ok(())
}
