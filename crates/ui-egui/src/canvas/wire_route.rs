// SPDX-License-Identifier: GPL-3.0-or-later
//! The path a drawn wire takes, kept off the parts it would run through.
//!
//! A wire from one pin to a point is an L with its corner chosen by the pointer.
//! When that L would cross a part's body or pass over another pin, which joins
//! that pin to the net, the other corner is tried, then a path around the parts
//! in the way. The first clear path wins; with none, the L stays as asked.

use ferroschem_core::{Document, Point};
use ferroschem_render::{BoundingBox, SymbolResolver, transform_symbol_point};

use crate::app::types::WireElbowMode;

/// How far a path around a part keeps from its body, in world units.
const CLEARANCE: f64 = 10.0;
const EPS: f64 = 1e-6;

/// The bodies and pins a wire must keep off.
#[derive(Debug, Default)]
pub(crate) struct Obstacles {
    bodies: Vec<BoundingBox>,
    pins: Vec<Point>,
}

impl Obstacles {
    /// Every placed part of a schematic. Other documents have none.
    pub(crate) fn of(doc: &Document, resolver: &dyn SymbolResolver) -> Self {
        let mut out = Self::default();
        let Some(sch) = doc.as_schematic() else {
            return out;
        };
        for inst in &sch.instances {
            let Some(sym) = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol))
            else {
                continue;
            };
            let corners = sym
                .graphics
                .lines
                .iter()
                .flat_map(|l| [l.a, l.b])
                .chain(sym.graphics.rects.iter().flat_map(|r| [r.a, r.b]))
                .chain(
                    sym.graphics
                        .polygons
                        .iter()
                        .flat_map(|p| p.points.iter().copied()),
                )
                .map(|p| transform_symbol_point(p, inst.pos, inst.rot, inst.flip));
            if let Some(body) = BoundingBox::from_points_iter(corners) {
                out.bodies.push(body);
            }
            out.pins.extend(
                sym.pins
                    .iter()
                    .map(|pin| transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip)),
            );
        }
        out
    }
}

/// The corners of the wire from `start` to `end`, both ends included.
pub(crate) fn route(
    obstacles: &Obstacles,
    start: Point,
    end: Point,
    preferred: WireElbowMode,
) -> Vec<Point> {
    let asked = l_path(start, end, preferred);
    if is_clear(obstacles, &asked) {
        return asked;
    }
    let other = l_path(start, end, preferred.toggle());
    if is_clear(obstacles, &other) {
        return other;
    }
    let mut around = detours(obstacles, &asked, start, end);
    around.sort_by(|a, b| length(a).total_cmp(&length(b)));
    around
        .into_iter()
        .find(|path| is_clear(obstacles, path))
        .unwrap_or(asked)
}

/// The corner mode of a two-segment path, for the single wire command.
pub(crate) fn elbow_of(path: &[Point]) -> Option<WireElbowMode> {
    match path {
        [a, b] if (a.x - b.x).abs() <= EPS || (a.y - b.y).abs() <= EPS => {
            Some(WireElbowMode::HorizontalFirst)
        }
        [a, corner, _] if (corner.y - a.y).abs() <= EPS => Some(WireElbowMode::HorizontalFirst),
        [a, corner, _] if (corner.x - a.x).abs() <= EPS => Some(WireElbowMode::VerticalFirst),
        _ => None,
    }
}

fn l_path(start: Point, end: Point, elbow: WireElbowMode) -> Vec<Point> {
    let straight = (start.x - end.x).abs() <= EPS || (start.y - end.y).abs() <= EPS;
    if straight {
        return vec![start, end];
    }
    let corner = match elbow {
        WireElbowMode::HorizontalFirst => Point::new(end.x, start.y),
        WireElbowMode::VerticalFirst => Point::new(start.x, end.y),
    };
    vec![start, corner, end]
}

/// Paths that go round the box of every body the asked path runs into.
fn detours(obstacles: &Obstacles, asked: &[Point], start: Point, end: Point) -> Vec<Vec<Point>> {
    let hit: Vec<&BoundingBox> = obstacles
        .bodies
        .iter()
        .filter(|body| segments(asked).any(|(a, b)| crosses(body, a, b)))
        .collect();
    let Some(first) = hit.first() else {
        return Vec::new();
    };
    let mut block = **first;
    for body in &hit[1..] {
        block.include_point(body.min);
        block.include_point(body.max);
    }
    let left = block.min.x - CLEARANCE;
    let right = block.max.x + CLEARANCE;
    let top = block.min.y - CLEARANCE;
    let bottom = block.max.y + CLEARANCE;
    let mut out = Vec::new();
    for x in [left, right] {
        out.push(tidy(vec![
            start,
            Point::new(x, start.y),
            Point::new(x, end.y),
            end,
        ]));
    }
    for y in [top, bottom] {
        out.push(tidy(vec![
            start,
            Point::new(start.x, y),
            Point::new(end.x, y),
            end,
        ]));
    }
    out
}

/// Drop repeated points and corners that sit on a straight run.
fn tidy(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for p in points {
        if out
            .last()
            .is_some_and(|q| (q.x - p.x).abs() <= EPS && (q.y - p.y).abs() <= EPS)
        {
            continue;
        }
        if let [.., a, b] = out.as_slice() {
            let same_x = (a.x - b.x).abs() <= EPS && (b.x - p.x).abs() <= EPS;
            let same_y = (a.y - b.y).abs() <= EPS && (b.y - p.y).abs() <= EPS;
            if same_x || same_y {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

fn segments(path: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    path.windows(2).map(|w| (w[0], w[1]))
}

fn length(path: &[Point]) -> f64 {
    segments(path)
        .map(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs())
        .sum()
}

/// No segment enters a body or passes over a pin other than at the ends.
fn is_clear(obstacles: &Obstacles, path: &[Point]) -> bool {
    let (Some(&start), Some(&end)) = (path.first(), path.last()) else {
        return true;
    };
    let at_end = |p: Point| {
        [start, end]
            .iter()
            .any(|e| (e.x - p.x).abs() <= EPS && (e.y - p.y).abs() <= EPS)
    };
    segments(path).all(|(a, b)| {
        !obstacles.bodies.iter().any(|body| crosses(body, a, b))
            && !obstacles
                .pins
                .iter()
                .any(|&pin| !at_end(pin) && on_segment(pin, a, b))
    })
}

/// An axis-aligned segment runs through the inside of `body`. Running along
/// its edge, as a wire leaving a pin on the edge does, is not crossing.
fn crosses(body: &BoundingBox, a: Point, b: Point) -> bool {
    let overlap = |lo: f64, hi: f64, min: f64, max: f64| lo.max(min) + EPS < hi.min(max);
    let inside = |v: f64, min: f64, max: f64| v > min + EPS && v < max - EPS;
    if (a.y - b.y).abs() <= EPS {
        inside(a.y, body.min.y, body.max.y)
            && overlap(a.x.min(b.x), a.x.max(b.x), body.min.x, body.max.x)
    } else if (a.x - b.x).abs() <= EPS {
        inside(a.x, body.min.x, body.max.x)
            && overlap(a.y.min(b.y), a.y.max(b.y), body.min.y, body.max.y)
    } else {
        false
    }
}

fn on_segment(p: Point, a: Point, b: Point) -> bool {
    let within = |v: f64, x: f64, y: f64| v >= x.min(y) - EPS && v <= x.max(y) + EPS;
    let on_line = if (a.y - b.y).abs() <= EPS {
        (p.y - a.y).abs() <= EPS
    } else if (a.x - b.x).abs() <= EPS {
        (p.x - a.x).abs() <= EPS
    } else {
        false
    };
    on_line && within(p.x, a.x, b.x) && within(p.y, a.y, b.y)
}
