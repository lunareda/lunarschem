// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 9 polish: the first steps on an empty document, and Preferences
//! reached from the top bar over a document as well as on Home, and the
//! status bar that can stand in for the floating pill, and the layout the
//! app opens with.

mod dock_support;

use dock_support::Harness;
use egui::{Key, Modifiers};
use ferroschem_ui_egui::app::startup::StartupMode;
use ferroschem_ui_egui::components::panel::PanelId;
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

#[test]
fn the_status_bar_takes_the_pills_place_below_the_canvas() -> Result<(), String> {
    let mut h = Harness::new();
    assert!(h.has("nav.fit") && !h.has("status.run"));

    h.app.status_bar = true;
    h.idle(3);
    assert!(h.has("status.run") && h.has("status.save"));
    let bar = h.app.last_layout.status_bar_rect.ok_or("no status bar")?;
    assert!(
        h.canvas()?.bottom() <= bar.top(),
        "the canvas stops above it"
    );
    let zoom = h.app.camera.zoom;
    h.click("nav.zoom_in")?;
    assert!(h.app.camera.zoom > zoom, "its zoom button still works");
    Ok(())
}

#[test]
fn a_clean_start_collapses_the_side_cards_and_folds_the_toolbar() {
    let mut h = Harness::new();
    h.app.set_panel_collapsed(PanelId::Browser, false);
    h.app.toolbar_prefs.quick_bar_shown = true;
    h.app.startup_layout.mode = StartupMode::Remember;
    h.app.apply_startup_layout();
    assert!(!h.app.panels.browser.collapsed, "remember keeps the layout");

    h.app.startup_layout.mode = StartupMode::Clean;
    h.app.apply_startup_layout();
    h.idle(3);
    assert!(h.app.panels.browser.open && h.app.panels.browser.collapsed);
    assert!(h.app.panels.inspector.open && h.app.panels.inspector.collapsed);
    assert!(!h.app.toolbar_prefs.quick_bar_shown && !h.app.toolbar_prefs.collapsed);
    assert!(h.has("toolbar.menu.view"), "the menu row is still there");
}
