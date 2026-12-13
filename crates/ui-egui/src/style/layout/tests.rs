// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn only_a_phone_wider_than_tall_is_sideways() {
    assert!(SizeClass::sideways(Vec2::new(844.0, 390.0)));
    assert!(!SizeClass::sideways(Vec2::new(390.0, 844.0)));
    // A wide, tall window is a laptop, not a sideways phone.
    assert!(!SizeClass::sideways(Vec2::new(1280.0, 800.0)));
    // A small square window is a phone, but not held sideways.
    assert!(!SizeClass::sideways(Vec2::new(400.0, 400.0)));
}
