// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 9 polish: the first steps on an empty document, and Preferences
//! reached from the top bar over a document as well as on Home, and the
//! status bar that can stand in for the floating pill, and the layout the
//! app opens with.

mod dock_support;

use dock_support::Harness;
use egui::{Key, Modifiers};
use lunarschem_engine::app_update::{CheckFound, UpdateFinish, UpdateOffer, UpdateRequest};
use lunarschem_ui_egui::app::startup::{StartupMode, StartupView};
use lunarschem_ui_egui::components::panel::PanelId;
use lunarschem_ui_egui::{
    ActiveTool, AppView, HomeSection, LunarSchemUi, PlatformRequest, PrefsCategory,
};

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

/// Preferences covered the card with the Update button, so its own page offers the update.
#[test]
fn the_updates_page_has_the_update_button_while_it_covers_the_card() -> Result<(), String> {
    let mut h = Harness::new();
    let updates = h.app.app_updates().clone();
    updates.set_unsupported(None);
    updates.request_check(true);
    let _ = updates.take_requests();
    updates.check_finished(Ok(CheckFound::Available(UpdateOffer {
        version: "99.0.0".to_owned(),
        date: None,
        notes: "Something new.".to_owned(),
        release_page: None,
        size: None,
        finish: UpdateFinish::RunInstaller,
        manual_reason: None,
    })));
    h.idle(3);
    assert!(h.has("update.notice"));

    h.app.set_prefs_category(PrefsCategory::Updates);
    h.app.preferences_open = true;
    h.idle(3);
    assert!(!h.has("update.notice"), "not offered twice");
    h.click("update.download")?;
    assert_eq!(updates.take_requests(), vec![UpdateRequest::Download]);

    h.key(Key::Escape, Modifiers::NONE);
    h.idle(3);
    assert!(h.has("update.notice"), "the card goes on after the page");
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

#[test]
fn new_on_home_starts_blank_on_home_and_startup_view_switches() {
    let mut ui = LunarSchemUi::new_on_home();
    assert_eq!(ui.view, AppView::Home);
    assert!(ui.is_active_blank());
    assert!(ui.recent_docs.is_empty());

    ui.startup_layout.view = StartupView::BlankCanvas;
    ui.apply_startup_view();
    assert_eq!(ui.view, AppView::Workspace);

    ui.startup_layout.view = StartupView::Home;
    ui.apply_startup_view();
    assert_eq!(ui.view, AppView::Home);
    assert_eq!(ui.home_section, HomeSection::Start);
}

#[test]
fn empty_canvas_hint_opens_examples_and_file_dialog_on_desktop_and_phone() -> Result<(), String> {
    let mut h = Harness {
        ctx: egui::Context::default(),
        app: LunarSchemUi::new_blank(),
        size: egui::Vec2::new(1280.0, 800.0),
    };
    h.idle(3);
    assert!(h.has("canvas.hint.examples"));
    assert!(h.has("canvas.hint.open_file"));

    h.click("canvas.hint.examples")?;
    assert_eq!(h.app.view, AppView::Home);
    assert_eq!(h.app.home_section, HomeSection::Examples);

    h.app.view = AppView::Workspace;
    h.size = egui::Vec2::new(390.0, 844.0);
    h.app.keyboard_inset = 220.0;
    h.idle(3);
    let hint_rect = h.control("canvas.hint")?;
    assert!(hint_rect.width() <= 390.0);
    assert!(hint_rect.bottom() <= 844.0 - 220.0 + 1.0);
    let _ = h.app.drain_platform_requests();
    h.click("canvas.hint.open_file")?;
    assert_eq!(
        h.app.drain_platform_requests(),
        vec![PlatformRequest::OpenFileDialog]
    );
    Ok(())
}
