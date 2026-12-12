// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 9 polish: the first steps on an empty document, and Preferences
//! reached from the top bar over a document as well as on Home.

mod dock_support;

use dock_support::Harness;
use egui::{Key, Modifiers};
use ferroschem_ui_egui::{ActiveTool, AppView, HomeSection};

#[test]
fn an_empty_document_offers_first_steps_until_one_is_taken() -> Result<(), String> {
    let mut h = Harness::new();
    assert!(!h.has("canvas.hint"), "the sample has objects, so no hint");

    h.app.new_schematic();
    h.idle(3);
    assert!(h.has("canvas.hint.tool.components"));
    h.click("canvas.hint.tool.wire")?;
    assert_eq!(h.app.active_tool, ActiveTool::Wire);
    assert!(
        !h.has("canvas.hint"),
        "the hint steps aside while a tool is on"
    );

    h.app.set_tool(ActiveTool::Select);
    h.app.empty_canvas_hint = false;
    h.idle(3);
    assert!(!h.has("canvas.hint"), "the setting turns it off");
    Ok(())
}

#[test]
fn preferences_open_over_the_document_and_on_home() -> Result<(), String> {
    let mut h = Harness::new();
    h.key(Key::Comma, Modifiers::COMMAND);
    assert!(h.app.preferences_open);
    assert!(
        h.has("prefs.theme"),
        "the same settings as the Home page are drawn"
    );
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.preferences_open);

    h.app.view = AppView::Home;
    h.idle(3);
    h.click("top.preferences")?;
    assert_eq!(h.app.home_section, HomeSection::Preferences);
    assert!(!h.app.preferences_open, "Home shows them as its own page");
    assert!(h.has("prefs.theme"));
    Ok(())
}
