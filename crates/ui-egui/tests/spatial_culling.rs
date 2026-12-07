// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` verification tests for Phase 5A spatial indexing,
//! BVH viewport culling, LOD skipping, zero-clone `Arc<IndexedScene>` caching,
//! and indexed hit-testing parity.

use std::fmt::Write as _;
use std::sync::Arc;

use egui::{Pos2, RawInput, Rect};
use ferroschem_core::Point;
use ferroschem_ui_egui::FerroSchemUi;
use ferroschem_ui_egui::canvas::{hit_test_document, hit_test_indexed};

fn run_frame(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
}

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn build_1500_grid_fsch() -> String {
    const COLS: usize = 50;
    const ROWS: usize = 30;
    const PITCH_X: f64 = 120.0;
    const PITCH_Y: f64 = 100.0;

    let mut out = String::with_capacity(160 * 1024);
    out.push_str("(ferroschem_sch (version 1)\n");
    let mut wire_count = 0usize;
    for row in 0..ROWS {
        for col in 0..COLS {
            let x = col as f64 * PITCH_X;
            let y = row as f64 * PITCH_Y;
            let idx = row * COLS + col;
            let _ = writeln!(
                out,
                "  (instance \"res.sym\" (at {x} {y}) (rot 0) (prop \"name\" \"R{idx}\") (prop \"value\" \"1k\"))"
            );
            if wire_count < 1500 {
                let wy_top = y - 40.0;
                let wy_bot = y - 20.0;
                let _ = writeln!(out, "  (wire (from {x} {wy_top}) (to {x} {wy_bot}))");
                wire_count += 1;
            }
        }
    }
    out.push_str(")\n");
    out
}

#[test]
fn large_1500_grid_culls_corner_viewport_caches_arc_and_skips_lod_when_zoomed_out()
-> Result<(), String> {
    let ctx = egui::Context::default();
    let mut ui = FerroSchemUi::new();
    let grid_fsch = build_1500_grid_fsch();
    ui.load_document_text("grid_1500.fsch", &grid_fsch)?;
    assert!(ui.hidden_layers.is_empty());

    // Prime layout rects and clear the initial pending_fit.
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    // Zoom into the top-left corner quadrant so most of the 50x30 grid is outside the viewport.
    ui.zoom_center(1.0);
    let vp = ui
        .last_layout
        .unoccluded_rect
        .ok_or_else(|| "expected unoccluded canvas rect".to_owned())?;
    ui.camera.set_zoom(2.0);
    ui.camera.center_on(Point::new(120.0, 100.0), vp);

    let output = run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(!output.shapes.is_empty());

    let stats = ui.last_canvas_stats;
    assert!(
        stats.total_items > 1500,
        "expected >1500 scene items, got {}",
        stats.total_items
    );
    assert!(
        stats.culled_items > stats.drawn_items,
        "expected culled_items ({}) > drawn_items ({})",
        stats.culled_items,
        stats.drawn_items
    );
    assert_eq!(
        stats.total_items,
        stats.culled_items + stats.drawn_items + stats.lod_skipped
    );

    // Zero-clone cache hit check across consecutive queries at the same revision/flags.
    let first_arc = ui.current_indexed_scene();
    let second_arc = ui.current_indexed_scene();
    assert!(Arc::ptr_eq(&first_arc, &second_arc));

    // Zoom way out so sub-pixel symbol details and text trigger LOD skipping while wires remain drawn.
    ui.zoom_center(1.0);
    ui.camera.set_zoom(0.03);
    ui.camera.center_on(Point::new(3000.0, 1500.0), vp);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    let zoomed_out = ui.last_canvas_stats;
    assert!(
        zoomed_out.lod_skipped > 0,
        "expected lod_skipped > 0 at zoom=0.03, got {zoomed_out:?}"
    );
    assert!(
        zoomed_out.drawn_items > 0,
        "expected wires to remain drawn at zoom=0.03, got {zoomed_out:?}"
    );
    assert_eq!(
        zoomed_out.total_items,
        zoomed_out.culled_items + zoomed_out.drawn_items + zoomed_out.lod_skipped
    );
    Ok(())
}

#[test]
fn indexed_hit_test_matches_linear_reference_on_multi_primitive_schematic_and_symbol()
-> Result<(), String> {
    let mut ui = FerroSchemUi::new();

    let multi_sch = r#"(ferroschem_sch (version 1)
  (text "MULTI" (layer text) (at 20 -60) (rot 0) (flip false) (scale 0.35 0.35))
  (wire (from 0 -40) (to 0 -20) (prop "lab" "VIN"))
  (wire (from 0 20) (to 0 60) (prop "lab" "GND"))
  (wire (from 0 40) (to 80 40) (prop "lab" "GND"))
  (instance "res.sym" (at 0 0) (rot 0) (prop "name" "R1") (prop "value" "1k"))
  (instance "capa.sym" (at 120 40) (rot 90) (prop "name" "C1") (prop "value" "10n"))
  (line (layer symbol_body) (from 200 0) (to 250 40))
  (rect (layer symbol_body) (from 200 80) (to 260 130))
  (arc (layer symbol_body) (center 320 40) (radius 25) (start 0) (sweep 180))
  (polygon (layer symbol_body) (pts (pt 300 100) (pt 350 100) (pt 325 140)))
)
"#;
    ui.load_document_text("multi_prim.fsch", multi_sch)?;
    let sch_indexed = ui.current_indexed_scene();
    let sch_resolver = ui.session.resolver();
    for gx in (-40..=380).step_by(20) {
        for gy in (-80..=160).step_by(20) {
            let pt = Point::new(f64::from(gx), f64::from(gy));
            for tol in [6.0, 12.0] {
                assert_eq!(
                    hit_test_indexed(&sch_indexed, &ui.session.document, &sch_resolver, pt, tol),
                    hit_test_document(&ui.session.document, &sch_resolver, pt, tol),
                    "schematic hit_test mismatch at {pt:?} tol={tol}"
                );
            }
        }
    }

    let multi_sym = r#"(ferroschem_sym (version 1)
  (prop "type" "subcircuit")
  (pin "IN" (dir in) (at -40 0) (size 5 5))
  (pin "OUT" (dir out) (at 40 0) (size 5 5))
  (line (layer symbol_body) (from -35 0) (to -20 0))
  (rect (layer symbol_body) (from -20 -20) (to 20 20))
  (arc (layer symbol_body) (center 0 50) (radius 15) (start 0) (sweep 270))
  (polygon (layer symbol_body) (pts (pt -15 -30) (pt 15 -30) (pt 0 -50)))
  (text "@name" (layer text) (at 0 -70) (rot 0) (flip false) (scale 0.3 0.3))
)
"#;
    ui.load_document_text("multi_sym.fsym", multi_sym)?;
    let sym_indexed = ui.current_indexed_scene();
    let sym_resolver = ui.session.resolver();
    for gx in (-60..=60).step_by(10) {
        for gy in (-80..=80).step_by(10) {
            let pt = Point::new(f64::from(gx), f64::from(gy));
            for tol in [6.0, 12.0] {
                assert_eq!(
                    hit_test_indexed(&sym_indexed, &ui.session.document, &sym_resolver, pt, tol),
                    hit_test_document(&ui.session.document, &sym_resolver, pt, tol),
                    "symbol hit_test mismatch at {pt:?} tol={tol}"
                );
            }
        }
    }
    Ok(())
}
