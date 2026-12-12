// SPDX-License-Identifier: GPL-3.0-or-later
//! Independent checks of the toolbars on a narrow canvas: the ribbon when its
//! row wraps (slice 2e, brief ui-2e-test point 3), the analysis mode box after
//! it moves to a new row, the zoom and fit controls at 120 points, and the
//! toolbars under hostile font sizes with docks on both sides.

mod dock_support;

use dock_support::Harness;
use egui::{Pos2, Rect, Shape, Vec2};
use ferroschem_sim::AnalysisMode;
use ferroschem_ui_egui::{PanelId, PanelPlacement, RibbonTab};

const RIBBON_TABS: [RibbonTab; 4] = [
    RibbonTab::View,
    RibbonTab::Edit,
    RibbonTab::Inspect,
    RibbonTab::Simulate,
];

/// The font sizes named in the brief.
const FONTS: [f32; 4] = [13.0, 15.0, 17.0, 20.0];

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
    h.app.ribbon_tab = RibbonTab::Simulate;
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

/// Whether the analysis mode box sits on a row other than its neighbour, the
/// Run button that is laid out just before it.
fn mode_on_new_row(h: &Harness) -> Result<bool, String> {
    let run = h.control("ribbon.sim.run")?;
    let mode = h.control("ribbon.sim.mode")?;
    Ok((mode.center().y - run.center().y).abs() > run.height() * 0.5)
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
fn the_ribbon_stays_inside_the_canvas_for_every_tab_from_640_to_1000_points() -> Result<(), String>
{
    let mut failures = Vec::new();
    // The narrow and the wide ends, with the two larger fonts.
    for (width, font) in [(640.0, 15.0), (640.0, 20.0), (1000.0, 15.0), (1000.0, 20.0)] {
        for sides in [Sides::Open, Sides::Folded, Sides::Docked] {
            for tab in RIBBON_TABS {
                let mut h = simulate(font, width, sides);
                h.app.ribbon_tab = tab;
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
fn the_analysis_mode_box_opens_and_takes_a_choice_after_it_moves_to_a_new_row() -> Result<(), String>
{
    let cases = FONTS.into_iter().flat_map(|font| {
        (640..=1000_u32).step_by(20).flat_map(move |width| {
            [Sides::Open, Sides::Folded].map(move |s| (font, width as f32, s))
        })
    });
    let mut wrapped = None;
    for (font, width, sides) in cases {
        if mode_on_new_row(&simulate(font, width, sides))? {
            wrapped = Some((font, width, sides));
            break;
        }
    }
    let (font, width, sides) =
        wrapped.ok_or("no case from 640 to 1000 points moves the mode box to a new row")?;

    let mut h = simulate(font, width, sides);
    h.click("ribbon.sim.mode")?;
    let out = frame_out(&mut h);
    let entry = text_centre(&out, ".tran").ok_or("the .tran entry is not in the open list")?;
    h.button(entry, true);
    h.button(entry, false);
    h.idle(5);
    assert_eq!(
        h.app.sim_ui.mode,
        AnalysisMode::Tran,
        "{font} pt {width} {sides:?}: the choice did not take"
    );
    Ok(())
}

/// Zoom and fit stay inside the canvas on the narrowest width the spec allows,
/// and on a small window.
#[test]
fn zoom_out_zoom_in_and_fit_stay_inside_a_canvas_from_120_points_wide() -> Result<(), String> {
    let mut failures = Vec::new();
    for width in [120.0_f32, 640.0] {
        let mut h = Harness::new();
        h.size = Vec2::new(width, 740.0);
        h.idle(6);
        let canvas = h.canvas()?.expand(0.5);
        for id in ["nav.zoom_out", "nav.zoom_in", "nav.fit"] {
            match h.control(id) {
                Ok(rect) if canvas.contains_rect(rect) => {}
                Ok(rect) => failures.push(format!("{width}: {id} {rect:?} outside {canvas:?}")),
                Err(e) => failures.push(format!("{width}: {e}")),
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");

    // They work at the narrowest width.
    let mut h = Harness::new();
    h.size = Vec2::new(120.0, 740.0);
    h.idle(6);
    let zoom = h.app.camera.zoom;
    h.click("nav.zoom_in")?;
    assert!(
        h.app.camera.zoom > zoom,
        "zoom in does nothing at 120 points"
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
