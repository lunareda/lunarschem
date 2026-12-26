// SPDX-License-Identifier: GPL-3.0-or-later
//! Slice 2d: the first automatic fit. Once the overlays have settled, the
//! automatic fit gives the camera an explicit `fit_to_view()` gives. A pan by
//! the user is never overridden, and the app settles and stops asking for
//! frames.

mod dock_support;

use std::time::Duration;

use dock_support::Harness;
use egui::{Event, Modifiers, MouseWheelUnit, Pos2, RawInput, Rect, Vec2, ViewportId};
use lunarschem_ui_egui::{LunarSchemUi, PanelId, PanelPlacement, SavedLayout};
use serde_json::json;

const LARGE: (f32, f32) = (1440.0, 900.0);

/// A window showing `app` at `font` pt, after the usual settling frames.
fn harness(app: LunarSchemUi, width: f32, height: f32, font: f32) -> Harness {
    let mut h = Harness {
        ctx: egui::Context::default(),
        app,
        size: Vec2::new(width, height),
    };
    h.app.set_ui_font_size(font);
    h.idle(20);
    h
}

fn camera(h: &Harness) -> (f64, f64, f64) {
    let camera = &h.app.camera;
    (camera.offset.x, camera.offset.y, camera.zoom)
}

/// The same offset and zoom, to within rounding.
fn same_camera(a: (f64, f64, f64), b: (f64, f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6 && (a.2 - b.2).abs() < 1e-9
}

/// The automatic camera of `h` must be the one `fit_to_view()` gives on the
/// same app. The explicit fit is applied last, so `h` is left at that camera.
fn assert_automatic_fit_is_explicit(h: &mut Harness, what: &str) {
    let automatic = camera(h);
    h.app.fit_to_view();
    let explicit = camera(h);
    assert!(
        same_camera(automatic, explicit),
        "{what}: automatic fit {automatic:?} differs from fit_to_view() {explicit:?}"
    );
}

/// One frame, returning how soon the app asks to be drawn again.
fn frame_delay(h: &mut Harness) -> Duration {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
        ..RawInput::default()
    };
    let app = &mut h.app;
    let output = h.ctx.run(input, |ctx| app.ui(ctx));
    output
        .viewport_output
        .get(&ViewportId::ROOT)
        .map_or(Duration::MAX, |viewport| viewport.repaint_delay)
}

/// A mouse-wheel step over the canvas, as a user makes it.
fn user_scroll(h: &mut Harness, dy: f32) -> Result<(), String> {
    let at = h.canvas()?.center();
    h.frame(vec![
        Event::PointerMoved(at),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::new(0.0, dy),
            modifiers: Modifiers::NONE,
        },
    ]);
    Ok(())
}

#[test]
fn at_startup_without_a_saved_layout_the_automatic_fit_is_the_explicit_one() {
    // A normal window at the default font, and a small window at the largest.
    for (width, height, font) in [(LARGE.0, LARGE.1, 13.0), (640.0, 740.0, 20.0)] {
        let mut h = harness(LunarSchemUi::new(), width, height, font);
        assert_automatic_fit_is_explicit(&mut h, &format!("startup {width}x{height} at {font} pt"));
    }
}

#[test]
fn a_pan_by_the_user_in_the_first_frames_is_kept() -> Result<(), String> {
    // Without the user: where the fit leaves the camera.
    let mut reference = harness(LunarSchemUi::new(), LARGE.0, LARGE.1, 13.0);
    reference.app.fit_to_view();
    let fitted = camera(&reference);

    // The user pans on the second frame, before the fit has settled.
    let mut h = Harness {
        ctx: egui::Context::default(),
        app: LunarSchemUi::new(),
        size: Vec2::new(LARGE.0, LARGE.1),
    };
    h.frame(Vec::new());
    user_scroll(&mut h, 60.0)?;
    h.idle(30);
    let panned = camera(&h);
    assert!(!same_camera(panned, fitted), "the pan changed the camera");

    h.idle(30);
    assert_eq!(camera(&h), panned, "no fit overrode the pan");
    Ok(())
}

/// Frames settle: the app asks for no immediate redraw and the camera stays put.
fn assert_settles(mut h: Harness, what: &str) {
    h.idle(30);
    for step in 0..5 {
        let delay = frame_delay(&mut h);
        assert!(
            delay > Duration::ZERO,
            "{what}: frame {step} asks to be drawn at once"
        );
    }
    let settled = camera(&h);
    h.idle(30);
    assert_eq!(camera(&h), settled, "{what}: the camera moved while idle");
}

#[test]
fn the_app_settles_and_stops_asking_for_frames() -> Result<(), String> {
    for (width, height, font) in [(LARGE.0, LARGE.1, 13.0), (640.0, 740.0, 20.0)] {
        assert_settles(
            harness(LunarSchemUi::new(), width, height, font),
            &format!("startup {width}x{height} at {font} pt"),
        );
    }

    // After a restore that docks a panel, the app settles the same way.
    let saved: SavedLayout = serde_json::from_value(json!({
        "version": 1,
        "panels": [{ "panel": "netlist_preview", "open": true, "placement": "right" }]
    }))
    .map_err(|e| e.to_string())?;
    let mut app = LunarSchemUi::new();
    app.apply_saved_layout(&saved);
    assert_settles(harness(app, LARGE.0, LARGE.1, 13.0), "after a restore");

    // A dock edge dragged while frames run settles after the release.
    let mut h = harness(LunarSchemUi::new(), LARGE.0, LARGE.1, 13.0);
    h.open(PanelId::Netlist, PanelPlacement::DockRight);
    let dock = h.rect(PanelId::Netlist).ok_or("Netlist is not drawn")?;
    h.drag(
        Pos2::new(dock.left() + 1.0, dock.center().y),
        Pos2::new(dock.left() - 80.0, dock.center().y),
    );
    h.idle(10);
    let released = camera(&h);
    h.idle(30);
    assert_eq!(camera(&h), released, "settled after the release");
    assert_automatic_fit_is_explicit(&mut h, "after the dock edge moved");
    Ok(())
}

#[test]
fn opening_and_closing_a_floating_panel_after_the_first_fit_keeps_the_camera() -> Result<(), String>
{
    for id in [PanelId::FindReplace, PanelId::Waveforms] {
        let mut h = harness(LunarSchemUi::new(), LARGE.0, LARGE.1, 13.0);
        let before = camera(&h);
        h.open(id, PanelPlacement::Floating);
        assert_eq!(camera(&h), before, "opening {id:?}");
        h.app.close_panel(id);
        h.idle(10);
        assert_eq!(camera(&h), before, "closing {id:?}");
    }
    Ok(())
}
