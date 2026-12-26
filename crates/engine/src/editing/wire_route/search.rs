// SPDX-License-Identifier: GPL-3.0-or-later
//! The search for a way round when neither plain corner of a wire is clear.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use lunarschem_core::Point;
use lunarschem_render::BoundingBox;

use super::{Avoid, CLEARANCE, EPS, Obstacles, on_segment, same, tidy};

/// What one corner costs, as wire length, so short zigzags lose to plain paths.
const CORNER_COST: f64 = 20.0;

impl Obstacles<'_> {
    /// Shortest path with few corners on the lines that run beside every obstacle.
    ///
    /// This is Dijkstra's algorithm over crossings of those lines. A state is a
    /// crossing plus the direction the wire arrived in, because a corner costs extra
    /// and may not sit on another wire, while passing straight over one is fine.
    pub(super) fn search(
        &self,
        start: Point,
        end: Point,
        grid: f64,
        avoid: Avoid,
        most: usize,
    ) -> Option<Vec<Point>> {
        let wires = if avoid.wires {
            self.foreign_wires(start, end)
        } else {
            Vec::new()
        };
        let boxes: Vec<BoundingBox> = self
            .parts
            .iter()
            .flat_map(|part| {
                let pins = BoundingBox::from_points_iter(part.pins.iter().copied());
                BoundingBox::union_opt(part.body, pins)
            })
            .chain(
                wires
                    .iter()
                    .filter_map(|&(a, b)| BoundingBox::from_points_iter([a, b])),
            )
            .collect();
        let xs = lines(
            start.x,
            end.x,
            boxes.iter().map(|b| (b.min.x, b.max.x)),
            grid,
            most,
        );
        let ys = lines(
            start.y,
            end.y,
            boxes.iter().map(|b| (b.min.y, b.max.y)),
            grid,
            most,
        );
        let (cols, rows) = (xs.len(), ys.len());
        let at = |c: usize, r: usize| Some(Point::new(*xs.get(c)?, *ys.get(r)?));
        let find = |v: f64, from: &[f64]| from.iter().position(|l| (l - v).abs() <= EPS);
        let (start_c, start_r) = (find(start.x, &xs)?, find(start.y, &ys)?);

        let on_end = |p: Point| same(p, start) || same(p, end);
        let pins: Vec<Point> = self
            .parts
            .iter()
            .flat_map(|part| part.pins.iter().copied())
            .chain(wires.iter().flat_map(|&(a, b)| [a, b]))
            .filter(|&p| !on_end(p))
            .collect();
        let bodies: Vec<BoundingBox> = self
            .parts
            .iter()
            .filter_map(|part| part.body.filter(|_| avoid.bodies))
            .collect();
        let in_rows: Vec<OnLine> = ys
            .iter()
            .map(|&y| {
                let pins = pins.iter().map(|p| (p.y, p.x));
                let bodies = bodies
                    .iter()
                    .map(|b| ((b.min.y, b.max.y), (b.min.x, b.max.x)));
                OnLine::new(y, pins, bodies)
            })
            .collect();
        let in_cols: Vec<OnLine> = xs
            .iter()
            .map(|&x| {
                let pins = pins.iter().map(|p| (p.x, p.y));
                let bodies = bodies
                    .iter()
                    .map(|b| ((b.min.x, b.max.x), (b.min.y, b.max.y)));
                OnLine::new(x, pins, bodies)
            })
            .collect();
        // What each row crosses, to look up whether a corner would sit on a wire.
        let row_wires: Vec<Vec<(Point, Point)>> = ys
            .iter()
            .map(|&y| {
                let reaches =
                    |&(a, b): &(Point, Point)| y >= a.y.min(b.y) - EPS && y <= a.y.max(b.y) + EPS;
                wires.iter().copied().filter(reaches).collect()
            })
            .collect();

        // State index: crossing * 2 + direction (0 horizontal, 1 vertical).
        let index = |c: usize, r: usize, dir: usize| (r * cols + c) * 2 + dir;
        let states = cols * rows * 2;
        let mut best = vec![u64::MAX; states];
        let mut from = vec![usize::MAX; states];
        let mut queue = BinaryHeap::new();
        for dir in 0..2 {
            let s = index(start_c, start_r, dir);
            if let Some(slot) = best.get_mut(s) {
                *slot = 0;
                queue.push(Reverse((0_u64, s)));
            }
        }
        while let Some(Reverse((cost, state))) = queue.pop() {
            if best.get(state).is_none_or(|&b| cost > b) {
                continue;
            }
            let (dir, crossing) = (state % 2, state / 2);
            let (c, r) = (crossing % cols, crossing / cols);
            let here = at(c, r)?;
            if same(here, end) {
                let mut path = vec![end];
                let mut step = state;
                while let Some(&prev) = from.get(step).filter(|&&p| p != usize::MAX) {
                    path.push(at(prev / 2 % cols, prev / 2 / cols)?);
                    step = prev;
                }
                path.reverse();
                return Some(tidy(path));
            }
            let mut visit = |next: usize, next_cost: u64| {
                if let Some(slot) = best.get_mut(next)
                    && next_cost < *slot
                {
                    *slot = next_cost;
                    if let Some(f) = from.get_mut(next) {
                        *f = state;
                    }
                    queue.push(Reverse((next_cost, next)));
                }
            };
            let on_wire = row_wires
                .get(r)
                .is_some_and(|row| row.iter().any(|&(a, b)| on_segment(here, a, b)));
            if !on_wire {
                visit(
                    index(c, r, 1 - dir),
                    cost.saturating_add(cost_of(CORNER_COST)),
                );
            }
            let neighbours = if dir == 0 {
                [c.checked_sub(1).map(|c| (c, r)), Some((c + 1, r))]
            } else {
                [r.checked_sub(1).map(|r| (c, r)), Some((c, r + 1))]
            };
            for (nc, nr) in neighbours.into_iter().flatten() {
                let Some(there) = at(nc, nr) else { continue };
                let step = if dir == 0 {
                    in_rows.get(r).and_then(|row| row.step(here.x, there.x))
                } else {
                    in_cols.get(c).and_then(|col| col.step(here.y, there.y))
                };
                if let Some(length) = step {
                    visit(index(nc, nr, dir), cost.saturating_add(cost_of(length)));
                }
            }
        }
        None
    }
}

/// The obstacles one row or column of the search runs into, as places along it.
#[derive(Debug)]
struct OnLine {
    pins: Vec<f64>,
    bodies: Vec<(f64, f64)>,
    near: Vec<(f64, f64)>,
}

impl OnLine {
    /// `pins` are given as (across, along) and `bodies` as (span across, span along).
    fn new(
        at: f64,
        pins: impl Iterator<Item = (f64, f64)>,
        bodies: impl Iterator<Item = ((f64, f64), (f64, f64))> + Clone,
    ) -> Self {
        let through = |pad: f64| {
            bodies
                .clone()
                .filter(|((min, max), _)| at > min - pad + EPS && at < max + pad - EPS)
                .map(|(_, (min, max))| (min - pad, max + pad))
                .collect()
        };
        Self {
            pins: pins
                .filter(|(across, _)| (across - at).abs() <= EPS)
                .map(|(_, along)| along)
                .collect(),
            bodies: through(0.0),
            near: through(CLEARANCE),
        }
    }

    /// What going from `a` to `b` costs as a length, or `None` when it is blocked.
    /// Running close beside a part is allowed, since its pins are there, but costs
    /// double, so a wire crosses to another part with room on both sides.
    fn step(&self, a: f64, b: f64) -> Option<f64> {
        let (lo, hi) = (a.min(b), a.max(b));
        let enters = |spans: &[(f64, f64)]| {
            spans
                .iter()
                .any(|&(min, max)| lo.max(min) + EPS < hi.min(max))
        };
        if self.pins.iter().any(|&p| p >= lo - EPS && p <= hi + EPS) || enters(&self.bodies) {
            return None;
        }
        let length = hi - lo;
        Some(if enters(&self.near) {
            length * 2.0
        } else {
            length
        })
    }
}

/// The lines along one axis the search may use: both ends, and one on each side of
/// every obstacle, moved out to the grid. The `most` nearest to an end are kept.
fn lines(
    start: f64,
    end: f64,
    spans: impl Iterator<Item = (f64, f64)>,
    grid: f64,
    most: usize,
) -> Vec<f64> {
    let on_grid = |v: f64, round: fn(f64) -> f64| {
        if grid.is_finite() && grid > 0.0 {
            round(v / grid) * grid
        } else {
            v
        }
    };
    let mut out: Vec<f64> = spans
        .flat_map(|(min, max)| {
            [
                on_grid(min - CLEARANCE, f64::floor),
                on_grid(max + CLEARANCE, f64::ceil),
            ]
        })
        .filter(|v| v.is_finite())
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() <= EPS);
    let away = |v: f64| (v - start).abs().min((v - end).abs());
    out.sort_by(|a, b| away(*a).total_cmp(&away(*b)));
    out.truncate(most);
    out.extend([start, end]);
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() <= EPS);
    out
}

/// A length as whole thousandths, so costs order exactly.
fn cost_of(length: f64) -> u64 {
    (length * 1000.0).round() as u64
}
