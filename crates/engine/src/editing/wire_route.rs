// SPDX-License-Identifier: GPL-3.0-or-later
//! The path a wire takes between two points, shared by the canvas's wire tool, by
//! `sch.wire.add` and by the wires that stretch when a part is moved.
//!
//! Three rules decide what a wire may join:
//! - A path chosen by the router never passes over a pin, or joins another wire, that
//!   it was not asked to connect to. [`Obstacles::route`] tries an L, then the other
//!   corner, then searches for a way round.
//! - A wire drawn straight through a part puts the part in series: it joins the part's
//!   pins, and the stretch between them, which would short the part, is left out
//!   ([`Obstacles::draw`], [`Obstacles::cut_at_parts`]).
//! - Crossing wires stay apart unless one of them ends on the other.

mod search;

use ferroschem_core::{
    Document, Instance, Point, Rotation, Schematic, Symbol, SymbolResolver, Wire,
    resolve_instance_symbol, transform_symbol_point,
};
use ferroschem_render::BoundingBox;

/// How far a path around a part keeps from its body, in world units.
const CLEARANCE: f64 = 10.0;
const EPS: f64 = 1e-6;
/// Most grid lines per axis the search looks at, nearest first: a quick look around,
/// then a wide one for a crowded sheet.
const MAX_LINES: [usize; 2] = [24, 96];
/// Orthogonal elbow orientation while routing wires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WireElbowMode {
    #[default]
    HorizontalFirst,
    VerticalFirst,
}

impl WireElbowMode {
    /// Corresponding `sch.wire.add` `"route"` parameter string.
    #[must_use]
    pub const fn as_route_str(self) -> &'static str {
        match self {
            Self::HorizontalFirst => "manhattan_h",
            Self::VerticalFirst => "manhattan_v",
        }
    }

    /// Toggle between horizontal-first and vertical-first Manhattan elbows.
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::HorizontalFirst => Self::VerticalFirst,
            Self::VerticalFirst => Self::HorizontalFirst,
        }
    }

    /// Short display label for the elbow.
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::HorizontalFirst => "H-V",
            Self::VerticalFirst => "V-H",
        }
    }

    /// The corner mode of a path with at most one corner, for the single wire command.
    #[must_use]
    pub fn of_path(path: &[Point]) -> Option<Self> {
        match path {
            [a, b] if (a.x - b.x).abs() <= EPS || (a.y - b.y).abs() <= EPS => {
                Some(Self::HorizontalFirst)
            }
            [a, corner, _] if (corner.y - a.y).abs() <= EPS => Some(Self::HorizontalFirst),
            [a, corner, _] if (corner.x - a.x).abs() <= EPS => Some(Self::VerticalFirst),
            _ => None,
        }
    }
}

/// Where a part sits: position, rotation and flip.
pub(crate) type Placement = (Point, Rotation, bool);

/// One placed part: its drawn box and where its pins are.
#[derive(Debug)]
struct Part<'a> {
    at: Placement,
    symbol: &'a Symbol,
    body: Option<BoundingBox>,
    pins: Vec<Point>,
}

/// What a wire must keep off: the parts and wires of a schematic.
#[derive(Debug, Default)]
pub struct Obstacles<'a> {
    parts: Vec<Part<'a>>,
    wires: Vec<(Point, Point)>,
}

/// Which obstacles a path is checked against. Pins always count.
#[derive(Debug, Clone, Copy)]
struct Avoid {
    bodies: bool,
    wires: bool,
}

impl<'a> Obstacles<'a> {
    /// Every placed part and wire of a schematic. Other documents have none.
    #[must_use]
    pub fn of(doc: &'a Document, resolver: &'a dyn SymbolResolver) -> Self {
        doc.as_schematic().map_or_else(Self::default, |sch| {
            Self::placed(
                sch,
                resolver,
                |_, inst| (inst.pos, inst.rot, inst.flip),
                |_, wire| Some((wire.a, wire.b)),
            )
        })
    }

    /// The same for a sheet as it will be: `part_at` says where each part goes, and
    /// `wire_at` where each wire goes, or `None` for one to leave out.
    pub(crate) fn placed(
        sch: &'a Schematic,
        resolver: &'a dyn SymbolResolver,
        part_at: impl Fn(usize, &Instance) -> Placement,
        wire_at: impl Fn(usize, &Wire) -> Option<(Point, Point)>,
    ) -> Self {
        let mut out = Self::default();
        for (idx, inst) in sch.instances.iter().enumerate() {
            let Some(symbol) = resolve_instance_symbol(inst, resolver) else {
                continue;
            };
            let at = part_at(idx, inst);
            let place = |p: Point| transform_symbol_point(p, at.0, at.1, at.2);
            let graphics = &symbol.graphics;
            let corners = graphics
                .lines
                .iter()
                .flat_map(|l| [l.a, l.b])
                .chain(graphics.rects.iter().flat_map(|r| [r.a, r.b]))
                .chain(
                    graphics
                        .polygons
                        .iter()
                        .flat_map(|p| p.points.iter().copied()),
                )
                .map(place);
            out.parts.push(Part {
                at,
                symbol,
                body: BoundingBox::from_points_iter(corners),
                pins: symbol.pins.iter().map(|pin| place(pin.pos)).collect(),
            });
        }
        out.wires.extend(
            sch.wires
                .iter()
                .enumerate()
                .filter_map(|(idx, wire)| wire_at(idx, wire))
                .filter(|(a, b)| a.is_finite() && b.is_finite()),
        );
        out
    }

    /// Keep later wires off one more wire. A wire of no length keeps them off a point.
    pub(crate) fn add_wire(&mut self, a: Point, b: Point) {
        self.wires.push((a, b));
    }

    /// The straight line from `a` to `b` joins nothing on its way.
    pub(crate) fn is_free(&self, a: Point, b: Point) -> bool {
        let avoid = Avoid {
            bodies: false,
            wires: true,
        };
        self.is_clear(&[a, b], avoid)
    }

    /// The path from `start` to `end` for a caller that only names the two ends, both
    /// included. `None` when every way would join something else.
    #[must_use]
    pub fn route(
        &self,
        start: Point,
        end: Point,
        preferred: WireElbowMode,
        grid: f64,
    ) -> Option<Vec<Point>> {
        self.route_with(start, end, preferred, grid, true)
    }

    /// The pieces of a wire a person draws from `start` to `end`.
    ///
    /// Usually one path. A straight wire through a part gives one path up to the part
    /// and one after it, unless an end is on that part's own pin: that pin is the
    /// target, so the wire goes round instead.
    #[must_use]
    pub fn draw(
        &self,
        start: Point,
        end: Point,
        preferred: WireElbowMode,
        grid: f64,
    ) -> Option<Vec<Vec<Point>>> {
        let in_series = |part: &&Part<'_>| {
            !part.pins.iter().any(|&p| same(p, start) || same(p, end))
                && !part.shorted_stretches(start, end).is_empty()
        };
        if is_straight(start, end) && self.parts.iter().any(|p| in_series(&p)) {
            let pieces = cut(start, end, self.parts.iter().filter(in_series));
            return pieces
                .into_iter()
                .map(|(a, b)| self.route_with(a, b, preferred, grid, false))
                .collect();
        }
        self.route_with(start, end, preferred, grid, false)
            .map(|path| vec![path])
    }

    /// The stretches of `a`-`b` that stay when those running through a part, from one
    /// of its pins to another, are left out.
    #[must_use]
    pub fn cut_at_parts(&self, a: Point, b: Point) -> Vec<(Point, Point)> {
        cut(a, b, self.parts.iter())
    }

    /// `a` and `b` are neighbouring pins on one edge of a part, such as the body and the
    /// source of a transistor. Nothing of the part lies inside the way between them, so a
    /// wire from one to the other is a tie somebody asked for.
    pub(crate) fn ties_edge_pins(&self, a: Point, b: Point) -> bool {
        is_straight(a, b)
            && self.parts.iter().any(|part| {
                let has = |at: Point| part.pins.iter().any(|&p| same(p, at));
                has(a)
                    && has(b)
                    && !part
                        .pins
                        .iter()
                        .any(|&p| !same(p, a) && !same(p, b) && on_segment(p, a, b))
                    && !part.body.as_ref().is_some_and(|body| crosses(body, a, b))
            })
    }

    /// `strict` also keeps the L asked for off other wires. A person who points an L
    /// at a wire's end means to join it, so drawing is not strict.
    fn route_with(
        &self,
        start: Point,
        end: Point,
        preferred: WireElbowMode,
        grid: f64,
        strict: bool,
    ) -> Option<Vec<Point>> {
        let all = Avoid {
            bodies: true,
            wires: true,
        };
        let asked = l_path(start, end, preferred);
        let asked_avoid = Avoid {
            wires: strict,
            ..all
        };
        if self.is_clear(&asked, asked_avoid) {
            return Some(asked);
        }
        let other = l_path(start, end, preferred.toggle());
        if self.is_clear(&other, all) {
            return Some(other);
        }
        // Better to cross a body than to give up, but never a pin.
        let over_bodies = Avoid {
            bodies: false,
            ..all
        };
        [all, over_bodies].into_iter().find_map(|avoid| {
            MAX_LINES
                .into_iter()
                .find_map(|most| self.search(start, end, grid, avoid, most))
        })
    }

    /// Wires that neither end of the new wire is already on. Joining one of the
    /// others again changes nothing.
    fn foreign_wires(&self, start: Point, end: Point) -> Vec<(Point, Point)> {
        self.wires
            .iter()
            .copied()
            .filter(|&(a, b)| !on_segment(start, a, b) && !on_segment(end, a, b))
            .collect()
    }

    /// No segment enters a body, passes over a pin other than at the ends, or joins
    /// another wire.
    fn is_clear(&self, path: &[Point], avoid: Avoid) -> bool {
        let (Some(&start), Some(&end)) = (path.first(), path.last()) else {
            return true;
        };
        let at_end = |p: Point| same(p, start) || same(p, end);
        let parts_clear = segments(path).all(|(a, b)| {
            self.parts.iter().all(|part| {
                !(avoid.bodies && part.body.as_ref().is_some_and(|body| crosses(body, a, b)))
                    && !part.pins.iter().any(|&p| !at_end(p) && on_segment(p, a, b))
            })
        });
        if !parts_clear || !avoid.wires {
            return parts_clear;
        }
        let corners = path
            .get(1..path.len().saturating_sub(1))
            .unwrap_or_default();
        self.foreign_wires(start, end).iter().all(|&(wa, wb)| {
            !corners.iter().any(|&c| on_segment(c, wa, wb))
                && !segments(path).any(|(a, b)| on_segment(wa, a, b) || on_segment(wb, a, b))
        })
    }
}

impl Part<'_> {
    /// The stretches of `a`-`b` from one pin of this part to the next that run through
    /// its drawing, as distances along the wire from 0 to 1. Pins in a row down the
    /// side of a block have nothing drawn between them, so a wire may tie them.
    fn shorted_stretches(&self, a: Point, b: Point) -> Vec<(f64, f64)> {
        let mut on_wire: Vec<(f64, Point)> = self
            .pins
            .iter()
            .filter(|&&p| on_segment(p, a, b))
            .map(|&p| (along(p, a, b), p))
            .collect();
        on_wire.sort_by(|l, r| l.0.total_cmp(&r.0));
        on_wire
            .windows(2)
            .filter_map(|pair| match pair {
                [(t0, p), (t1, q)] if !same(*p, *q) && self.is_drawn_between(*p, *q) => {
                    Some((*t0, *t1))
                }
                _ => None,
            })
            .collect()
    }

    /// Something of the symbol's drawing lies on the line strictly between `p` and `q`.
    fn is_drawn_between(&self, p: Point, q: Point) -> bool {
        let place = |p: Point| transform_symbol_point(p, self.at.0, self.at.1, self.at.2);
        let hit = |c: Point, d: Point| meets_inside(p, q, place(c), place(d));
        let box_hit = |min: Point, max: Point| {
            let (tr, bl) = (Point::new(max.x, min.y), Point::new(min.x, max.y));
            hit(min, tr) || hit(tr, max) || hit(max, bl) || hit(bl, min)
        };
        let graphics = &self.symbol.graphics;
        graphics.lines.iter().any(|l| hit(l.a, l.b))
            || graphics.rects.iter().any(|r| box_hit(r.a, r.b))
            || graphics.polygons.iter().any(|poly| {
                poly.points
                    .windows(2)
                    .any(|w| matches!(w, [c, d] if hit(*c, *d)))
            })
            || graphics.arcs.iter().any(|arc| {
                let r = Point::new(arc.radius, arc.radius);
                let c = arc.center;
                box_hit(
                    Point::new(c.x - r.x, c.y - r.y),
                    Point::new(c.x + r.x, c.y + r.y),
                )
            })
    }
}

/// `a`-`b` without the stretches that would short one of `parts`.
fn cut<'p, 'a: 'p>(
    a: Point,
    b: Point,
    parts: impl Iterator<Item = &'p Part<'a>>,
) -> Vec<(Point, Point)> {
    let mut gaps: Vec<(f64, f64)> = parts.flat_map(|p| p.shorted_stretches(a, b)).collect();
    if gaps.is_empty() {
        return vec![(a, b)];
    }
    gaps.sort_by(|l, r| l.0.total_cmp(&r.0));
    let point = |t: f64| {
        if t <= 0.0 {
            a
        } else if t >= 1.0 {
            b
        } else {
            Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
        }
    };
    let mut kept = Vec::new();
    let mut from = 0.0_f64;
    for (start, end) in gaps {
        if start > from {
            kept.push((point(from), point(start)));
        }
        from = from.max(end);
    }
    kept.push((point(from), b));
    kept.retain(|&(p, q)| !same(p, q));
    kept
}

pub(crate) fn l_path(start: Point, end: Point, elbow: WireElbowMode) -> Vec<Point> {
    if is_straight(start, end) {
        return vec![start, end];
    }
    let corner = match elbow {
        WireElbowMode::HorizontalFirst => Point::new(end.x, start.y),
        WireElbowMode::VerticalFirst => Point::new(start.x, end.y),
    };
    vec![start, corner, end]
}

/// Drop repeated points and corners that sit on a straight run.
fn tidy(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for p in points {
        if out.last().is_some_and(|&q| same(q, p)) {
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
    path.iter().copied().zip(path.iter().copied().skip(1))
}

pub(crate) fn same(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= EPS && (a.y - b.y).abs() <= EPS
}

fn is_straight(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= EPS || (a.y - b.y).abs() <= EPS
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

/// How far `p` is along `a`-`b`: 0 at `a`, 1 at `b`.
pub(crate) fn along(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len_sq = dx * dx + dy * dy;
    if len_sq <= EPS * EPS {
        return 0.0;
    }
    ((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq
}

/// `p` lies on the segment `a`-`b`, ends included, whatever its angle.
pub(crate) fn on_segment(p: Point, a: Point, b: Point) -> bool {
    let t = along(p, a, b).clamp(0.0, 1.0);
    let nearest = Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    same(p, nearest)
}

/// `c`-`d` touches `p`-`q` somewhere strictly between `p` and `q`.
fn meets_inside(p: Point, q: Point, c: Point, d: Point) -> bool {
    let inside = |t: f64| t > 1e-3 && t < 1.0 - 1e-3;
    let cross = |u: Point, v: Point| u.x * v.y - u.y * v.x;
    let sub = |u: Point, v: Point| Point::new(u.x - v.x, u.y - v.y);
    let (pq, cd, pc) = (sub(q, p), sub(d, c), sub(c, p));
    let denom = cross(pq, cd);
    if denom.abs() > EPS {
        let u = cross(pc, pq) / denom;
        return inside(cross(pc, cd) / denom) && (-EPS..=1.0 + EPS).contains(&u);
    }
    if cross(pq, pc).abs() > EPS * pq.x.hypot(pq.y).max(1.0) {
        return false;
    }
    // On the same line: they overlap when one's middle part reaches into the other.
    let (t0, t1) = (along(c, p, q), along(d, p, q));
    t0.min(t1).max(0.0) + 1e-3 < t0.max(t1).min(1.0)
}
