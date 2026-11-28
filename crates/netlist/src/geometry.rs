// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Hostile-float-safe 2D geometric touch predicates for schematic connectivity
//! extraction (`points_coincident`, `point_on_segment`, `wires_touch`).

use ferroschem_core::Point;

/// Default spatial tolerance in schematic user coordinates when matching wire
/// endpoints, T-junctions, and transformed symbol pin coordinates.
pub const COORD_EPSILON: f64 = 1e-4;

/// Return `true` when `a` and `b` are finite and within Euclidean distance `eps`.
#[must_use]
pub fn points_coincident(a: Point, b: Point, eps: f64) -> bool {
    if !a.is_finite() || !b.is_finite() || !eps.is_finite() || eps < 0.0 {
        return false;
    }
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy <= eps * eps
}

/// Return `true` when `p` lies on the closed segment `[a, b]` within tolerance `eps`.
///
/// Works for horizontal, vertical, diagonal, and zero-length segments, and safely
/// returns `false` for any non-finite (`NaN` / `±inf`) coordinate or negative `eps`.
#[must_use]
pub fn point_on_segment(a: Point, b: Point, p: Point, eps: f64) -> bool {
    if !a.is_finite() || !b.is_finite() || !p.is_finite() || !eps.is_finite() || eps < 0.0 {
        return false;
    }

    let min_x = a.x.min(b.x) - eps;
    let max_x = a.x.max(b.x) + eps;
    let min_y = a.y.min(b.y) - eps;
    let max_y = a.y.max(b.y) + eps;
    if p.x < min_x || p.x > max_x || p.y < min_y || p.y > max_y {
        return false;
    }

    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len_sq = abx * abx + aby * aby;
    if !len_sq.is_finite() {
        return false;
    }
    if len_sq <= eps * eps {
        return points_coincident(a, p, eps) || points_coincident(b, p, eps);
    }

    let apx = p.x - a.x;
    let apy = p.y - a.y;
    let t = ((apx * abx + apy * aby) / len_sq).clamp(0.0, 1.0);
    let closest = Point::new(a.x + t * abx, a.y + t * aby);
    points_coincident(closest, p, eps)
}

/// Return `true` when two wires touch electrically per xschem's `wirecheck` rule:
/// at least one **endpoint** of either wire lies on the other wire segment.
///
/// Pure interior-to-interior `X`-crossings without a shared endpoint or T-junction
/// return `false` and remain electrically isolated.
#[must_use]
pub fn wires_touch(w1_a: Point, w1_b: Point, w2_a: Point, w2_b: Point, eps: f64) -> bool {
    if !w1_a.is_finite() || !w1_b.is_finite() || !w2_a.is_finite() || !w2_b.is_finite() {
        return false;
    }
    point_on_segment(w1_a, w1_b, w2_a, eps)
        || point_on_segment(w1_a, w1_b, w2_b, eps)
        || point_on_segment(w2_a, w2_b, w1_a, eps)
        || point_on_segment(w2_a, w2_b, w1_b, eps)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
