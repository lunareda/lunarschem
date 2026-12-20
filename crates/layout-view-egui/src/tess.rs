// SPDX-License-Identifier: GPL-3.0-or-later
//! Polygons into triangles, once per change of view, so a frame only moves vertices.
//!
//! Most layout shapes are rectangles. Other polygons are cut into triangles by ear clipping; one
//! that is too large or not simple is drawn as its outline only, never as a wrong fill.

use std::collections::HashSet;

use ferroschem_layout_view::{BBox, DisplayItem, DisplayList, LayerId};

use crate::look::{Fill, LayerPaint};

/// Points above which a polygon is drawn as an outline: ear clipping grows with the square.
pub const MAX_EAR_POINTS: usize = 400;

/// Twice the signed area: positive when the points turn left (anticlockwise).
fn doubled_area(points: &[(f64, f64)]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (x0, y0) = points[i];
            let (x1, y1) = points[(i + 1) % n];
            x0 * y1 - x1 * y0
        })
        .sum()
}

fn cross(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// `p` lies in the anticlockwise triangle `a b c`, edges included.
fn inside(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
}

/// The points without a repeat of the first at the end and without zero-length edges.
#[must_use]
pub fn clean(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for &p in points {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// Triangles covering the simple polygon `points` (already [`clean`]ed), as indices into it.
/// `None` when it has too many points, no area, or ear clipping finds no ear.
#[must_use]
pub fn triangulate(points: &[(f64, f64)]) -> Option<Vec<[u32; 3]>> {
    let n = points.len();
    if !(3..=MAX_EAR_POINTS).contains(&n) {
        return None;
    }
    let area = doubled_area(points);
    if area.abs() <= f64::EPSILON {
        return None;
    }
    let mut left: Vec<usize> = if area > 0.0 {
        (0..n).collect()
    } else {
        (0..n).rev().collect()
    };
    let at = |i: usize| points.get(i).copied().unwrap_or_default();
    let index = |i: usize| u32::try_from(i).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(n - 2);
    while left.len() > 3 {
        let m = left.len();
        let ear = (0..m).find(|&k| {
            let (a, b, c) = (left[(k + m - 1) % m], left[k], left[(k + 1) % m]);
            let (pa, pb, pc) = (at(a), at(b), at(c));
            cross(pa, pb, pc) > 0.0
                && !left
                    .iter()
                    .filter(|&&q| q != a && q != b && q != c)
                    .any(|&q| {
                        let pq = at(q);
                        pq != pa && pq != pb && pq != pc && inside(pq, pa, pb, pc)
                    })
        })?;
        let (a, b, c) = (left[(ear + m - 1) % m], left[ear], left[(ear + 1) % m]);
        out.push([index(a), index(b), index(c)]);
        left.remove(ear);
    }
    if let [a, b, c] = left[..] {
        out.push([index(a), index(b), index(c)]);
    }
    Some(out)
}

/// Every shape of one layer, relative to [`Tessellated::origin`].
#[derive(Debug, Clone)]
pub struct LayerMesh {
    pub layer: LayerId,
    pub paint: LayerPaint,
    pub vertices: Vec<[f32; 2]>,
    /// Filled triangles, three indices each.
    pub indices: Vec<u32>,
    /// Each polygon's outline: its first vertex and how many.
    pub outlines: Vec<(u32, u32)>,
}

/// A label on the layout.
#[derive(Debug, Clone)]
pub struct Label {
    pub at: [f32; 2],
    pub text: String,
    pub color: [u8; 3],
    pub layer: LayerId,
}

/// A display list ready to draw.
#[derive(Debug, Clone, Default)]
pub struct Tessellated {
    /// Where the vertices are measured from, in database units: `f32` alone would lose the
    /// detail of a large chip.
    pub origin: (f64, f64),
    /// In drawing order.
    pub layers: Vec<LayerMesh>,
    /// Cells too small to show, as `[x0, y0, x1, y1]`.
    pub boxes: Vec<[f32; 4]>,
    pub labels: Vec<Label>,
    /// Polygons in all.
    pub polygons: usize,
}

/// Turn `list` into meshes. Layers in `hidden` are left out; `paints` say how each layer is
/// painted and in which order.
#[must_use]
pub fn tessellate(
    list: &DisplayList,
    paints: &[LayerPaint],
    hidden: &HashSet<LayerId>,
    origin: (f64, f64),
) -> Tessellated {
    let local = |(x, y): (f64, f64)| {
        #[allow(clippy::cast_possible_truncation)] // relative to a nearby origin
        [(x - origin.0) as f32, (y - origin.1) as f32]
    };
    let look = |id: LayerId| {
        paints
            .get(id.0 as usize)
            .copied()
            .unwrap_or(LayerPaint::FALLBACK)
    };
    let mut out = Tessellated {
        origin,
        ..Tessellated::default()
    };
    let mut slot = std::collections::HashMap::<LayerId, usize>::new();
    for item in &list.items {
        match item {
            DisplayItem::Polygon { layer, points } => {
                if hidden.contains(layer) {
                    continue;
                }
                let pts = clean(points);
                if pts.len() < 2 {
                    continue;
                }
                let k = *slot.entry(*layer).or_insert_with(|| {
                    out.layers.push(LayerMesh {
                        layer: *layer,
                        paint: look(*layer),
                        vertices: Vec::new(),
                        indices: Vec::new(),
                        outlines: Vec::new(),
                    });
                    out.layers.len() - 1
                });
                let Some(mesh) = out.layers.get_mut(k) else {
                    continue;
                };
                let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
                mesh.vertices.extend(pts.iter().copied().map(local));
                let count = u32::try_from(pts.len()).unwrap_or(u32::MAX);
                mesh.outlines.push((first, count));
                if mesh.paint.fill != Fill::None
                    && let Some(triangles) = triangulate(&pts)
                {
                    for t in triangles {
                        mesh.indices.extend(t.map(|i| first.saturating_add(i)));
                    }
                }
                out.polygons += 1;
            }
            DisplayItem::Text { layer, at, text } => {
                if !hidden.contains(layer) {
                    out.labels.push(Label {
                        at: local(*at),
                        text: text.clone(),
                        color: look(*layer).frame,
                        layer: *layer,
                    });
                }
            }
            DisplayItem::CellBox(BBox { x0, y0, x1, y1 }) => {
                let a = local((*x0, *y0));
                let b = local((*x1, *y1));
                out.boxes.push([a[0], a[1], b[0], b[1]]);
            }
        }
    }
    out.layers.sort_by_key(|l| l.paint.order);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covered(points: &[(f64, f64)], triangles: &[[u32; 3]]) -> f64 {
        triangles
            .iter()
            .map(|t| {
                let p = |i: u32| points[i as usize];
                cross(p(t[0]), p(t[1]), p(t[2])).abs() / 2.0
            })
            .sum()
    }

    #[test]
    fn an_l_shape_in_either_direction_is_covered_exactly() {
        let l = [
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 1.0),
            (1.0, 1.0),
            (1.0, 3.0),
            (0.0, 3.0),
            (0.0, 0.0),
        ];
        for pts in [clean(&l), clean(&l).into_iter().rev().collect()] {
            let triangles = triangulate(&pts).unwrap_or_default();
            assert_eq!(triangles.len(), pts.len() - 2);
            assert!((covered(&pts, &triangles) - 6.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_flat_or_huge_polygon_is_left_as_an_outline() {
        assert!(triangulate(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)]).is_none());
        let circle: Vec<(f64, f64)> = (0..MAX_EAR_POINTS + 1)
            .map(|i| {
                let a = i as f64 * 0.01;
                (a.cos(), a.sin())
            })
            .collect();
        assert!(triangulate(&circle).is_none());
    }
}
