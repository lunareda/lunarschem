// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_core::geometry` through the public API.

use ferroschem_core::geometry::{Point, Rotation, transform_symbol_point};

#[test]
fn rotation_converts_valid_quarter_turns_and_rejects_invalid() {
    assert_eq!(Rotation::from_quarter_turns(0), Some(Rotation::Deg0));
    assert_eq!(Rotation::from_quarter_turns(1), Some(Rotation::Deg90));
    assert_eq!(Rotation::from_quarter_turns(2), Some(Rotation::Deg180));
    assert_eq!(Rotation::from_quarter_turns(3), Some(Rotation::Deg270));
    assert_eq!(Rotation::from_quarter_turns(4), None);
    assert_eq!(Rotation::Deg270.degrees(), 270);
}

#[test]
fn point_is_finite_rejects_nan_and_infinity() {
    assert!(Point::new(0.0, -42.5).is_finite());
    assert!(!Point::new(f64::NAN, 0.0).is_finite());
    assert!(!Point::new(0.0, f64::INFINITY).is_finite());
    assert!(!Point::new(f64::NEG_INFINITY, 1.0).is_finite());
}

#[test]
fn point_snap_to_grid_snaps_cleanly_and_rejects_hostile_inputs() {
    let snapped = Point::new(29.0, -31.0).snap_to_grid(20.0);
    assert_eq!(snapped, Some(Point::new(20.0, -40.0)));

    // -0.0 must normalize to positive +0.0 so bit equality / JSON output stay clean.
    let zero = Point::new(-1.0, -0.0).snap_to_grid(20.0);
    assert_eq!(zero, Some(Point::new(0.0, 0.0)));
    if let Some(p) = zero {
        assert!(!p.x.is_sign_negative());
        assert!(!p.y.is_sign_negative());
    }

    assert_eq!(Point::new(10.0, 10.0).snap_to_grid(0.0), None);
    assert_eq!(Point::new(10.0, 10.0).snap_to_grid(-20.0), None);
    assert_eq!(Point::new(10.0, 10.0).snap_to_grid(f64::NAN), None);
    assert_eq!(Point::new(f64::INFINITY, 10.0).snap_to_grid(20.0), None);
}

#[test]
fn rotation_quarter_turn_wrapping_handles_negative_and_extreme_deltas() {
    assert_eq!(Rotation::Deg0.rotate_quarter_turns(1), Rotation::Deg90);
    assert_eq!(Rotation::Deg0.rotate_quarter_turns(-1), Rotation::Deg270);
    assert_eq!(Rotation::Deg180.rotate_quarter_turns(3), Rotation::Deg90);
    assert_eq!(Rotation::Deg90.rotate_quarter_turns(4), Rotation::Deg90);
    assert_eq!(
        Rotation::Deg270.rotate_quarter_turns(i32::MAX),
        Rotation::Deg180
    );
    assert_eq!(
        Rotation::Deg0.rotate_quarter_turns(i32::MIN),
        Rotation::Deg0
    );
}

#[test]
fn transform_symbol_point_matches_all_d4_orientations() {
    let local = Point::new(10.0, 20.0);
    let origin = Point::new(100.0, 200.0);

    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg0, false),
        Point::new(110.0, 220.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg90, false),
        Point::new(80.0, 210.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg180, false),
        Point::new(90.0, 180.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg270, false),
        Point::new(120.0, 190.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg0, true),
        Point::new(90.0, 220.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg90, true),
        Point::new(80.0, 190.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg180, true),
        Point::new(110.0, 180.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg270, true),
        Point::new(120.0, 210.0)
    );
}
