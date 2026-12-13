// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_netlist::geometry` through the public API.

use ferroschem_core::Point;
use ferroschem_netlist::geometry::{
    COORD_EPSILON, point_on_segment, points_coincident, wires_touch,
};

#[test]
fn endpoint_and_t_junction_wires_touch_while_x_crossings_stay_isolated() {
    // Shared endpoint
    assert!(wires_touch(
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        Point::new(100.0, 0.0),
        Point::new(100.0, 80.0),
        COORD_EPSILON,
    ));

    // T-junction: vertical wire endpoint lands in middle of horizontal wire
    assert!(wires_touch(
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        Point::new(50.0, 0.0),
        Point::new(50.0, 60.0),
        COORD_EPSILON,
    ));

    // Diagonal segment T-junction
    assert!(point_on_segment(
        Point::new(0.0, 0.0),
        Point::new(100.0, 100.0),
        Point::new(50.0, 50.0),
        COORD_EPSILON,
    ));

    // X-crossing: interior-to-interior intersection must NOT connect
    assert!(!wires_touch(
        Point::new(0.0, 50.0),
        Point::new(100.0, 50.0),
        Point::new(50.0, 0.0),
        Point::new(50.0, 100.0),
        COORD_EPSILON,
    ));
}

#[test]
fn zero_length_wires_and_epsilon_tolerance_behave_cleanly() {
    let p = Point::new(20.0, -30.0);
    assert!(points_coincident(
        p,
        Point::new(20.0 + 5e-5, -30.0),
        COORD_EPSILON
    ));
    assert!(!points_coincident(
        p,
        Point::new(20.01, -30.0),
        COORD_EPSILON
    ));
    assert!(point_on_segment(p, p, p, COORD_EPSILON));
    assert!(!point_on_segment(
        p,
        p,
        Point::new(21.0, -30.0),
        COORD_EPSILON
    ));
}

#[test]
fn non_finite_coordinates_and_negative_epsilon_return_false() {
    let ok = Point::new(0.0, 0.0);
    let nan_pt = Point::new(f64::NAN, 0.0);
    let inf_pt = Point::new(0.0, f64::INFINITY);

    assert!(!points_coincident(ok, nan_pt, COORD_EPSILON));
    assert!(!points_coincident(ok, ok, -1.0));
    assert!(!point_on_segment(
        ok,
        Point::new(10.0, 0.0),
        inf_pt,
        COORD_EPSILON
    ));
    assert!(!wires_touch(
        ok,
        Point::new(10.0, 0.0),
        nan_pt,
        Point::new(5.0, 0.0),
        COORD_EPSILON
    ));
}
