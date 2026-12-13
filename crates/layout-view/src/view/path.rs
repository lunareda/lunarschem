// SPDX-License-Identifier: GPL-3.0-or-later
//! The outline of a path: a centre line with a width.

use crate::model::{PathEnds, Point};

/// Straight pieces in each half circle of a round end.
const ROUND_STEPS: u32 = 8;

/// The closed outline of a path, or `None` when it has no area.
///
/// The outline runs along one side and back along the other. Bends up to a right angle keep a sharp
/// outer corner; sharper bends are cut off, because the corner would shoot far past the path.
#[must_use]
pub fn path_outline(points: &[Point], width: i32, ends: PathEnds) -> Option<Vec<(f64, f64)>> {
    let half = f64::from(width) / 2.0;
    if half <= 0.0 {
        return None;
    }
    let mut line: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        let p = (f64::from(p.x), f64::from(p.y));
        if line.last() != Some(&p) {
            line.push(p);
        }
    }
    let (ext0, ext1) = match ends {
        PathEnds::Extended(a, b) => (f64::from(a), f64::from(b)),
        PathEnds::Flush | PathEnds::Round => (0.0, 0.0),
    };
    let first = *line.first()?;
    if line.len() == 1 {
        // A dot: only its ends give it an area.
        let (e0, e1) = if ends == PathEnds::Round {
            (half, half)
        } else {
            (ext0, ext1)
        };
        return (e0 + e1 > 0.0).then(|| {
            vec![
                (first.0 - e0, first.1 - half),
                (first.0 + e1, first.1 - half),
                (first.0 + e1, first.1 + half),
                (first.0 - e0, first.1 + half),
            ]
        });
    }

    // Unit direction of every segment; repeated points are gone, so no length is zero.
    let dirs: Vec<(f64, f64)> = line
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let len = dx.hypot(dy);
                Some((dx / len, dy / len))
            }
            _ => None,
        })
        .collect();
    let (d0, d1) = (*dirs.first()?, *dirs.last()?);
    if let Some(p) = line.first_mut() {
        *p = (p.0 - d0.0 * ext0, p.1 - d0.1 * ext0);
    }
    if let Some(p) = line.last_mut() {
        *p = (p.0 + d1.0 * ext1, p.1 + d1.1 * ext1);
    }

    let mut left = Vec::with_capacity(line.len() + 2);
    let mut right = Vec::with_capacity(line.len() + 2);
    for (i, p) in line.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|j| dirs.get(j));
        let after = dirs.get(i);
        match (before, after) {
            (Some(a), Some(b)) => {
                join(&mut left, *p, *a, *b, half);
                join(&mut right, *p, *a, *b, -half);
            }
            (Some(d), None) | (None, Some(d)) => {
                left.push(side(*p, *d, half));
                right.push(side(*p, *d, -half));
            }
            (None, None) => {}
        }
    }
    let mut out = left;
    if ends == PathEnds::Round {
        cap(&mut out, *line.last()?, d1, half);
    }
    out.extend(right.into_iter().rev());
    if ends == PathEnds::Round {
        cap(&mut out, *line.first()?, (-d0.0, -d0.1), half);
    }
    Some(out)
}

/// The point `offset` to the left of `p` when looking along `d`.
fn side(p: (f64, f64), d: (f64, f64), offset: f64) -> (f64, f64) {
    (p.0 - d.1 * offset, p.1 + d.0 * offset)
}

fn join(out: &mut Vec<(f64, f64)>, p: (f64, f64), a: (f64, f64), b: (f64, f64), offset: f64) {
    let dot = a.0 * b.0 + a.1 * b.1;
    if dot < -1e-9 {
        out.push(side(p, a, offset));
        out.push(side(p, b, offset));
        return;
    }
    // Both normals added point at the corner; `1 + dot` is at least 1 here.
    let k = offset / (1.0 + dot);
    out.push((p.0 - (a.1 + b.1) * k, p.1 + (a.0 + b.0) * k));
}

/// Half a circle around `p`, from the left side of `d` to the right side.
fn cap(out: &mut Vec<(f64, f64)>, p: (f64, f64), d: (f64, f64), half: f64) {
    let start = d.0.atan2(-d.1); // direction of the left normal
    for i in 1..ROUND_STEPS {
        let t = start - std::f64::consts::PI * f64::from(i) / f64::from(ROUND_STEPS);
        out.push((p.0 + half * t.cos(), p.1 + half * t.sin()));
    }
}
