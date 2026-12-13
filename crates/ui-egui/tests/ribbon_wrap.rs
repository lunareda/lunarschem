// SPDX-License-Identifier: GPL-3.0-or-later
//! Independent checks of the toolbars on a narrow canvas: the toolbar card in
//! each of its states, the analysis mode list in the Simulate menu, the zoom and fit controls at 120 points, and the
//! toolbars under hostile font sizes with docks on both sides.

mod dock_support;

use dock_support::Harness;
use egui::{Pos2, Rect, Shape, Vec2};
use ferroschem_sim::AnalysisMode;
use ferroschem_ui_egui::{PanelId, PanelPlacement};

/// Toolbar states: (quick bar shown, folded).
const STATES: [(bool, bool); 3] = [(true, false), (false, false), (false, true)];

/// How the Browser and the Inspector stand beside the canvas.
#[derive(Clone, Copy, Debug)]
enum Sides {
    /// Both expanded, as on a wide canvas.
    Open,
    /// Both folded to tabs, as on a narrow canvas.
    Folded,
    /// Docked on both sides, with the Simulate and the Assistant as tabs.
    Docked,
}

/// A window of `width` points on the Simulate tab at `font` points.
fn simulate(font: f32, width: f32, sides: Sides) -> Harness {
    let mut h = Harness::new();
    h.size = Vec2::new(width, 740.0);
    h.app.set_ui_font_size(font);
    match sides {
        Sides::Open => {}
        Sides::Folded => {
            h.app.set_panel_collapsed(PanelId::Browser, true);
            h.app.set_panel_collapsed(PanelId::Inspector, true);
        }
        Sides::Docked => {
            h.open(PanelId::SimSetup, PanelPlacement::DockRight);
            h.open(PanelId::Assistant, PanelPlacement::DockLeft);
        }
    }
    h.app.toolbar_menu.open = Some(ferroschem_ui_egui::ToolMenu::Simulate);
    h.idle(6);
    h
}

/// The first toolbar part that leaves the canvas, if any.
fn bar_outside_canvas(h: &Harness) -> Result<Option<String>, String> {
    let canvas = h.canvas()?.expand(0.5);
    let layout = &h.app.last_layout;
    for (name, bar) in [
        ("ribbon", layout.ribbon_rect),
        ("bottom pill", layout.nav_pill_rect),
    ] {
        let bar = bar.ok_or(format!("no {name}"))?;
        if !canvas.contains_rect(bar) {
            return Ok(Some(format!("{name} {bar:?} outside {canvas:?}")));
        }
    }
    for (id, rect) in &layout.control_rects {
        if (id.starts_with("nav.") || id.starts_with("ribbon.")) && !canvas.contains_rect(*rect) {
            return Ok(Some(format!("{id} {rect:?} outside {canvas:?}")));
        }
    }
    Ok(None)
}

/// One frame with no input, returning what it painted.
fn frame_out(h: &mut Harness) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
        ..egui::RawInput::default()
    };
    let app = &mut h.app;
    h.ctx.run(input, |ctx| app.ui(ctx))
}

/// Every shape painted in `out`, nested vectors flattened.
fn painted(out: &egui::FullOutput) -> Vec<&Shape> {
    fn collect<'a>(shape: &'a Shape, all: &mut Vec<&'a Shape>) {
        all.push(shape);
        if let Shape::Vec(inner) = shape {
            for s in inner {
                collect(s, all);
            }
        }
    }
    let mut all = Vec::new();
    for clipped in &out.shapes {
        collect(&clipped.shape, &mut all);
    }
    all
}

/// The centre of the first text painted exactly as `text`.
fn text_centre(out: &egui::FullOutput, text: &str) -> Option<Pos2> {
    painted(out).into_iter().find_map(|shape| match shape {
        Shape::Text(t) if t.galley.job.text == text => Some(shape.visual_bounding_rect().center()),
        _ => None,
    })
}

#[test]
fn the_toolbar_stays_inside_the_canvas_in_every_state_from_640_to_1000_points() -> Result<(), String>
{
    let mut failures = Vec::new();
    // The narrow and the wide ends, with the two larger fonts.
    for (width, font) in [(640.0, 15.0), (640.0, 20.0), (1000.0, 15.0), (1000.0, 20.0)] {
        for sides in [Sides::Open, Sides::Folded, Sides::Docked] {
            for tab in STATES {
                let mut h = simulate(font, width, sides);
                h.app.toolbar_menu.open = None;
                h.app.toolbar_prefs.quick_bar_shown = tab.0;
                h.app.toolbar_prefs.collapsed = tab.1;
                h.idle(6);
                if let Some(bad) = bar_outside_canvas(&h)? {
                    failures.push(format!("{sides:?}, {font} pt {width} {tab:?}: {bad}"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} cases, first: {:?}",
        failures.len(),
        failures.iter().take(5).collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn the_analysis_mode_list_in_the_simulate_menu_takes_a_choice_on_a_narrow_canvas()
-> Result<(), String> {
    let mut h = simulate(20.0, 640.0, Sides::Docked);
    h.click("ribbon.sim.mode")?;
    let out = frame_out(&mut h);
    let entry = text_centre(&out, ".tran").ok_or("the .tran entry is not in the open list")?;
    h.button(entry, true);
    h.button(entry, false);
    h.idle(5);
    assert_eq!(h.app.sim_ui.mode, AnalysisMode::Tran);
    Ok(())
}

/// Zoom and fit stay inside the canvas on a small window, and Fit on the
/// narrowest width the spec allows. A window that narrow is a phone's, which
/// zooms by pinch and keeps only a round Fit button (phase 3 of the phone plan).
#[test]
fn zoom_out_zoom_in_and_fit_stay_inside_a_canvas_from_120_points_wide() -> Result<(), String> {
    let mut failures = Vec::new();
    let cases: [(f32, &[&str]); 2] = [
        (120.0, &["nav.fit"]),
        (640.0, &["nav.zoom_out", "nav.zoom_in", "nav.fit"]),
    ];
    for (width, ids) in cases {
        let mut h = Harness::new();
        h.size = Vec2::new(width, 740.0);
        h.idle(6);
        let canvas = h.canvas()?.expand(0.5);
        for id in ids {
            match h.control(id) {
                Ok(rect) if canvas.contains_rect(rect) => {}
                Ok(rect) => failures.push(format!("{width}: {id} {rect:?} outside {canvas:?}")),
                Err(e) => failures.push(format!("{width}: {e}")),
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");

    // Zoom works on the small window, and Fit at the narrowest width.
    let mut h = Harness::new();
    h.size = Vec2::new(640.0, 740.0);
    h.idle(6);
    let zoom = h.app.camera.zoom;
    h.click("nav.zoom_in")?;
    assert!(
        h.app.camera.zoom > zoom,
        "zoom in does nothing at 640 points"
    );

    let mut h = Harness::new();
    h.size = Vec2::new(120.0, 740.0);
    h.idle(6);
    let fitted = h.app.camera.zoom;
    h.app.camera.zoom *= 3.0;
    h.click("nav.fit")?;
    h.idle(3);
    assert!(
        (h.app.camera.zoom - fitted).abs() < fitted * 0.25,
        "Fit does nothing at 120 points"
    );
    Ok(())
}

#[test]
fn hostile_font_sizes_keep_the_toolbars_inside_the_canvas_with_two_docks() -> Result<(), String> {
    for font in [f32::NAN, f32::INFINITY, -1.0, 1.0e9] {
        let mut h = Harness::new();
        h.size = Vec2::new(640.0, 740.0);
        h.app.set_ui_font_size(font);
        h.open(PanelId::SimSetup, PanelPlacement::DockRight);
        h.open(PanelId::Assistant, PanelPlacement::DockLeft);
        h.idle(6);
        let bad = bar_outside_canvas(&h)?;
        assert!(bad.is_none(), "font {font}: {bad:?}");
    }
    Ok(())
}

/// The fold button steps the card down: full, menus only, folded. Unfolding
/// brings back the full card, and menus only can show the quick bar again.
#[test]
fn fold_button_steps_through_menus_only_to_folded() -> Result<(), String> {
    let state = |h: &Harness| {
        (
            h.app.toolbar_prefs.quick_bar_shown,
            h.app.toolbar_prefs.collapsed,
        )
    };
    let mut h = Harness::new();
    h.size = Vec2::new(1280.0, 740.0);
    h.idle(3);
    assert_eq!(state(&h), STATES[0]);
    h.click("toolbar.collapse")?;
    assert_eq!(state(&h), STATES[1], "first press keeps the menus");
    assert!(h.has("toolbar.menu.edit") && h.has("ribbon.search_commands"));
    h.click("toolbar.show_quick_bar")?;
    assert_eq!(state(&h), STATES[0]);
    h.click("toolbar.collapse")?;
    h.click("toolbar.collapse")?;
    assert_eq!(state(&h), STATES[2], "second press folds the card");
    h.click("toolbar.expand")?;
    assert_eq!(state(&h), STATES[0], "unfolding shows the full card");
    Ok(())
}
