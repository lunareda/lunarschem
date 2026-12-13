// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn stops_grow_and_fit_their_bounds() {
    let bounds = Rect::from_min_size(egui::pos2(0.0, 44.0), Vec2::new(390.0, 700.0));
    let [peek, half, full] = SheetStop::ALL.map(|s| s.height(bounds));
    assert!(peek < half && half < full);
    assert!(full <= bounds.height());
    assert_eq!(SheetStop::nearest(half + 10.0, bounds), SheetStop::Half);
    assert_eq!(SheetStop::nearest(full, bounds), SheetStop::Full);
}

#[test]
fn a_side_sheet_is_never_wider_than_its_cap_or_its_bounds() {
    let wide = Rect::from_min_size(egui::pos2(0.0, 36.0), Vec2::new(844.0, 354.0));
    assert_eq!(side_width(wide), SIDE_SHEET_MAX_WIDTH);
    let narrow = Rect::from_min_size(egui::pos2(0.0, 36.0), Vec2::new(300.0, 354.0));
    assert_eq!(side_width(narrow), 300.0);
}

#[test]
fn a_short_screen_keeps_the_stops_in_order() {
    let bounds = Rect::from_min_size(egui::pos2(0.0, 36.0), Vec2::new(844.0, 150.0));
    let [peek, half, full] = SheetStop::ALL.map(|s| s.height(bounds));
    assert!(peek <= half && half <= full && full <= bounds.height());
}
