// SPDX-License-Identifier: GPL-3.0-or-later
use egui::Pos2;

use super::*;

#[test]
fn unoccluded_viewport_subtracts_floating_panels_and_falls_back_cleanly() {
    let full = Rect::from_min_max(Pos2::new(0.0, 40.0), Pos2::new(1280.0, 760.0));
    let vp = compute_unoccluded_viewport(full, 48.0, 56.0, 260.0, 260.0);
    assert_eq!(vp, ViewportRect::new(260.0, 88.0, 760.0, 616.0));

    let tiny = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 100.0));
    assert_eq!(
        compute_unoccluded_viewport(tiny, 60.0, 60.0, 60.0, 60.0),
        ViewportRect::new(0.0, 0.0, 100.0, 100.0)
    );
}

/// A narrow canvas with the Inspector card docked at its right edge left an 80 px strip, and Fit
/// zoomed the schematic to 1-2% (seen after a corner run, 2026-12-20).
#[test]
fn fit_on_a_narrow_canvas_beside_a_docked_card_keeps_the_drawing_readable() {
    let canvas = Rect::from_min_max(Pos2::new(383.0, 95.0), Pos2::new(758.0, 1130.0));
    let vp = compute_unoccluded_viewport(canvas, 60.0, 60.0, 0.0, 295.0);
    assert_eq!(vp, ViewportRect::new(383.0, 95.0, 375.0, 1035.0));
    let Some((vp, bounds)) = vp.zip(lunarschem_render::BoundingBox::from_points(
        Point::new(-260.0, -266.0),
        Point::new(239.0, -10.0),
    )) else {
        return;
    };
    let mut cam = lunarschem_render::Camera2d::default();
    cam.fit_to_bounds(&bounds, vp, 36.0);
    assert!(cam.zoom > 0.5, "zoom {}", cam.zoom);
    // Even a strip that is kept fits at a usable zoom: the margin cannot eat it.
    let strip = ViewportRect::new(0.0, 0.0, 82.0, 600.0);
    if let Some(strip) = strip {
        cam.fit_to_bounds(&bounds, strip, 36.0);
        assert!(cam.zoom > 0.1, "zoom {}", cam.zoom);
    }
}
