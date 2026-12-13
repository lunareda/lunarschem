// SPDX-License-Identifier: GPL-3.0-or-later
//! Edge cases for the blocking question and the overlays, next to
//! `dialogs_and_toasts.rs`: two things in one frame, a click that closes the
//! picker, an unsaved symbol, the palette's Enter, and an overlay without
//! usable bounds.

mod dock_support;

use dock_support::Harness;
use egui::{Context, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use ferroschem_core::Point;
use ferroschem_ui_egui::components::overlay::Overlay;
use ferroschem_ui_egui::{ActiveTool, PlatformRequest, UiTheme, UiThemeId, WireElbowMode};

const NONE: Modifiers = Modifiers::NONE;

/// Clear of the palette, the picker and the side cards at 1280x800.
const ON_CANVAS: Pos2 = Pos2::new(330.0, 690.0);

fn draw_wire(h: &mut Harness) {
    h.app.commit_wire(
        Point::new(0.0, 200.0),
        Point::new(40.0, 200.0),
        WireElbowMode::HorizontalFirst,
    );
}

/// A second tab with an unsaved wire, and the question about closing it open.
fn ask_about_new_tab(h: &mut Harness) {
    h.app.open_new_tab();
    h.idle(3);
    draw_wire(h);
    // Drawing selects the new wire; a click that reaches the canvas must show.
    h.app.clear_selection();
    assert!(!h.app.request_close_tab(1));
    h.idle(3);
}

fn asking(h: &Harness) -> bool {
    h.app.pending_tab_close.is_some()
}

fn click(h: &mut Harness, pos: Pos2) {
    h.button(pos, true);
    h.button(pos, false);
    h.idle(20);
}

/// Save requests the host has been asked for; drains the queue.
fn save_count(h: &mut Harness) -> usize {
    h.app
        .drain_platform_requests()
        .iter()
        .filter(|r| {
            matches!(
                r,
                PlatformRequest::SaveFileAsDialog { .. } | PlatformRequest::SaveFile { .. }
            )
        })
        .count()
}

#[test]
fn enter_beats_a_discard_click_in_one_frame_so_nothing_is_lost() -> Result<(), String> {
    let mut h = Harness::new();
    ask_about_new_tab(&mut h);
    h.app.drain_platform_requests();
    let pos = h.control("modal.close_tab.discard")?.center();
    h.frame(vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: NONE,
        },
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: NONE,
        },
        Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: NONE,
        },
    ]);
    h.idle(3);
    // Enter answers Save: the document is kept and written, never discarded.
    assert_eq!(h.app.tab_count(), 2);
    assert_eq!(save_count(&mut h), 1);
    Ok(())
}

#[test]
fn discarding_one_of_several_unsaved_tabs_leaves_the_rest_alone() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.open_new_tab();
    h.idle(3);
    draw_wire(&mut h);
    h.app.open_new_tab();
    h.idle(3);
    draw_wire(&mut h);
    let active = h.app.active_tab_id();
    // Tabs are [start, first, second]; the question is about `first`.
    assert!(!h.app.request_close_tab(1));
    h.idle(5);
    h.click("modal.close_tab.discard")?;
    assert!(!asking(&h));
    assert_eq!(h.app.tab_count(), 2);
    assert_eq!(h.app.active_tab_id(), active);
    assert!(h.app.is_active_dirty());
    Ok(())
}

#[test]
fn an_unsaved_symbol_asks_and_only_its_button_discards_it() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.open_new_symbol_tab();
    h.idle(3);
    // A clean symbol closes without a question.
    assert!(h.app.request_close_tab(1));
    assert_eq!(h.app.tab_count(), 1);

    h.app.open_new_symbol_tab();
    h.idle(3);
    h.app
        .session
        .execute(
            "sym.pin.add",
            &serde_json::json!({ "name": "A", "pos": [0, 0] }),
        )
        .map_err(|e| e.to_string())?;
    h.idle(3);
    assert!(h.app.is_active_dirty());
    assert!(!h.app.request_close_tab(1));
    h.idle(5);
    h.key(Key::Escape, NONE);
    assert!(!asking(&h));
    assert_eq!(h.app.tab_count(), 2);
    assert!(!h.app.request_close_tab(1));
    h.idle(5);
    h.click("modal.close_tab.discard")?;
    assert_eq!(h.app.tab_count(), 1);
    assert!(!asking(&h));
    Ok(())
}

#[test]
fn a_click_that_closes_the_picker_places_nothing_and_keeps_the_armed_tool() {
    let mut h = Harness::new();
    h.app.place_tool.symbol = "res".to_owned();
    h.app.set_tool(ActiveTool::Place);
    h.app.open_component_picker();
    h.idle(5);
    let revision = h.app.session.revision();
    click(&mut h, ON_CANVAS);
    assert!(!h.app.component_picker.open);
    assert_eq!(h.app.active_tool, ActiveTool::Place);
    assert_eq!(h.app.place_tool.symbol, "res");
    assert_eq!(h.app.session.revision(), revision);
}

#[test]
fn palette_enter_runs_the_first_match_or_nothing() {
    let mut h = Harness::new();
    h.app.toggle_command_palette();
    h.idle(3);
    h.app.command_palette_query = "zzz-no-such-command".to_owned();
    h.idle(2);
    h.key(Key::Enter, NONE);
    assert!(h.app.command_palette_open);
    assert_eq!(h.app.command_palette_query, "zzz-no-such-command");

    h.app.command_palette_query = "reset layout".to_owned();
    h.idle(2);
    h.key(Key::Enter, NONE);
    assert!(!h.app.command_palette_open);
    assert!(h.app.command_palette_query.is_empty());
}

/// Where an overlay with no top edge ends up when drawn alone in `screen`.
fn centred_overlay(bounds: Rect, screen: Rect) -> Option<Rect> {
    let ctx = Context::default();
    let theme = UiTheme::from_id(UiThemeId::FerroBlue);
    let mut rect = None;
    let input = RawInput {
        screen_rect: Some(screen),
        ..RawInput::default()
    };
    let _ = ctx.run(input, |ctx| {
        let overlay = Overlay::centred(Id::new("probe_overlay"), bounds);
        rect = Some(
            overlay
                .show(ctx, &theme, |ui| {
                    ui.set_width(240.0);
                    ui.label("body");
                })
                .rect,
        );
    });
    rect
}

#[test]
fn an_overlay_without_usable_bounds_is_centred_on_the_screen() -> Result<(), String> {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
    let nan = Rect::from_min_max(Pos2::new(f32::NAN, 0.0), Pos2::new(10.0, 10.0));
    for bounds in [Rect::NOTHING, nan] {
        let rect = centred_overlay(bounds, screen).ok_or("not drawn")?;
        assert!(rect.is_finite(), "{bounds:?} {rect:?}");
        assert!((rect.center() - screen.center()).length() < 1.0, "{rect:?}");
    }
    Ok(())
}
