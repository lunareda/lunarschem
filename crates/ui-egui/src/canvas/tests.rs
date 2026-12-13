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
