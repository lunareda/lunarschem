// SPDX-License-Identifier: GPL-3.0-or-later
//! Small polygon helpers shared by picking, net tracing, gate finding, and cross-sections.
//!
//! Polygons are closed point lists without the first point repeated. Every loop is bounded by
//! the point counts it is given; callers cap those.

use crate::model::BBox;

pub(crate) type Pt = (f64, f64);

/// Points above which two polygons are compared by their boxes only: the exact test grows with
/// the product of the point counts.
const MAX_EXACT_POINTS: usize = 256;

pub(crate) fn points_bbox(points: &[Pt]) -> Option<BBox> {
    let mut boxes = points.iter().map(|&(x, y)| BBox::point(x, y));
    let first = boxes.next()?;
    Some(boxes.fold(first, BBox::union))
}

/// Every edge of a closed polygon, the last joining back to the first point.
pub(crate) fn edges(pts: &[Pt]) -> impl Iterator<Item = (Pt, Pt)> + '_ {
    pts.iter()
        .copied()
        .zip(pts.iter().copied().cycle().skip(1))
        .take(pts.len())
}

pub(crate) fn point_in_polygon((px, py): Pt, pts: &[Pt]) -> bool {
    let mut inside = false;
    for ((x0, y0), (x1, y1)) in edges(pts) {
        if ((y0 > py) != (y1 > py)) && (px < (x1 - x0) * (py - y0) / (y1 - y0) + x0) {
            inside = !inside;
        }
    }
    inside
}

pub(crate) fn polygon_area(pts: &[Pt]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let sum: f64 = edges(pts)
        .map(|((x0, y0), (x1, y1))| x0 * y1 - x1 * y0)
        .sum();
    (sum * 0.5).abs()
}

fn cross(o: Pt, a: Pt, b: Pt) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn on_segment(p: Pt, a: Pt, b: Pt) -> bool {
    p.0 >= a.0.min(b.0) && p.0 <= a.0.max(b.0) && p.1 >= a.1.min(b.1) && p.1 <= a.1.max(b.1)
}

/// The segments `a b` and `c d` share a point, ends and touching included.
pub(crate) fn segments_meet(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let (d1, d2) = (cross(c, d, a), cross(c, d, b));
    let (d3, d4) = (cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    (d1 == 0.0 && on_segment(a, c, d))
        || (d2 == 0.0 && on_segment(b, c, d))
        || (d3 == 0.0 && on_segment(c, a, b))
        || (d4 == 0.0 && on_segment(d, a, b))
}

/// The two polygons overlap or touch, edges included. Shapes on connected layers that only abut
/// are joined, as in a layout. Very large polygons fall back to their boxes.
pub(crate) fn polygons_touch(a: &[Pt], b: &[Pt]) -> bool {
    let (Some(ba), Some(bb)) = (points_bbox(a), points_bbox(b)) else {
        return false;
    };
    if !ba.touches(&bb) {
        return false;
    }
    if a.len() > MAX_EXACT_POINTS || b.len() > MAX_EXACT_POINTS {
        return true;
    }
    if edges(a).any(|(p, q)| edges(b).any(|(r, s)| segments_meet(p, q, r, s))) {
        return true;
    }
    // No edges meet: one is wholly inside the other, or they are apart.
    a.first().is_some_and(|&p| point_in_polygon(p, b))
        || b.first().is_some_and(|&p| point_in_polygon(p, a))
}

/// Where the segment `a b` is inside `poly`, as sorted, merged parameter spans `(t0, t1)` with
/// `0 <= t0 < t1 <= 1`.
pub(crate) fn segment_spans(a: Pt, b: Pt, poly: &[Pt]) -> Vec<(f64, f64)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let mut cuts = vec![0.0, 1.0];
    for (p, q) in edges(poly) {
        let (ex, ey) = (q.0 - p.0, q.1 - p.1);
        let den = dx * ey - dy * ex;
        if den.abs() <= f64::EPSILON {
            continue; // parallel: the ends of the neighbouring edges mark the change
        }
        let t = ((p.0 - a.0) * ey - (p.1 - a.1) * ex) / den;
        let u = ((p.0 - a.0) * dy - (p.1 - a.1) * dx) / den;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            cuts.push(t);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|x, y| (*x - *y).abs() <= 1e-12);
    let mut spans: Vec<(f64, f64)> = Vec::new();
    for pair in cuts.windows(2) {
        let [t0, t1] = pair else { continue };
        let mid = (t0 + t1) / 2.0;
        if t1 - t0 <= 1e-12 || !point_in_polygon((a.0 + dx * mid, a.1 + dy * mid), poly) {
            continue;
        }
        match spans.last_mut() {
            Some(last) if (last.1 - t0).abs() <= 1e-12 => last.1 = *t1,
            _ => spans.push((*t0, *t1)),
        }
    }
    spans
}

/// Which side of a clipping edge a point is on, and where an edge crosses it.
type Keep = fn(Pt, &BBox) -> bool;
type Meet = fn(Pt, Pt, &BBox) -> Pt;

/// `poly` cut down to the box `clip` (Sutherland-Hodgman). Empty when they do not overlap.
pub(crate) fn clip_to_box(poly: &[Pt], clip: &BBox) -> Vec<Pt> {
    let mut out: Vec<Pt> = poly.to_vec();
    let sides: [(Keep, Meet); 4] = [
        (|p, c| p.0 >= c.x0, |p, q, c| at_x(p, q, c.x0)),
        (|p, c| p.0 <= c.x1, |p, q, c| at_x(p, q, c.x1)),
        (|p, c| p.1 >= c.y0, |p, q, c| at_y(p, q, c.y0)),
        (|p, c| p.1 <= c.y1, |p, q, c| at_y(p, q, c.y1)),
    ];
    for (keep, meet) in sides {
        let input = std::mem::take(&mut out);
        for (p, q) in edges(&input) {
            match (keep(p, clip), keep(q, clip)) {
                (true, true) => out.push(q),
                (true, false) => out.push(meet(p, q, clip)),
                (false, true) => {
                    out.push(meet(p, q, clip));
                    out.push(q);
                }
                (false, false) => {}
            }
        }
    }
    out
}

fn at_x(p: Pt, q: Pt, x: f64) -> Pt {
    let t = if (q.0 - p.0).abs() > f64::EPSILON {
        (x - p.0) / (q.0 - p.0)
    } else {
        0.0
    };
    (x, p.1 + (q.1 - p.1) * t)
}

fn at_y(p: Pt, q: Pt, y: f64) -> Pt {
    let t = if (q.1 - p.1).abs() > f64::EPSILON {
        (y - p.1) / (q.1 - p.1)
    } else {
        0.0
    };
    (p.0 + (q.0 - p.0) * t, y)
}

/// The polygon is an upright rectangle.
pub(crate) fn is_rect(pts: &[Pt]) -> bool {
    pts.len() == 4
        && edges(pts).all(|((x0, y0), (x1, y1))| x0 == x1 || y0 == y1)
        && points_bbox(pts)
            .is_some_and(|b| (polygon_area(pts) - b.width() * b.height()).abs() < 1e-6)
}
