// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding transistors: where poly crosses diffusion there is a gate. Its width and length come
//! from which way the poly crosses, and its type from the implant or well around it.
//!
//! The overlap is the poly shape cut to the diffusion's box, which is exact for the rectangular
//! diffusion almost every cell uses. Magic files that draw gates as layers of their own
//! (`nfet`, `pmos`) give each such shape as a gate.

use serde::Serialize;

use crate::display::{DisplayItem, DisplayList};
use crate::geom::{
    clip_to_box, is_rect, point_in_polygon, points_bbox, polygon_area, segment_spans,
};
use crate::model::{BBox, LayerId};
use crate::query::SpatialIndex;
use crate::tech::{Doping, LayerRole, TechMap};

/// Most gates found in one list.
pub const MAX_GATES: usize = 5_000;

/// One transistor gate. Lengths are in database units.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gate {
    pub outline: Vec<(f64, f64)>,
    pub bbox: BBox,
    /// Across the current, the long side for most transistors.
    pub width: f64,
    /// Along the current, from source to drain.
    pub length: f64,
    /// `N` for an NMOS, `P` for a PMOS; `None` when no implant or well says.
    pub kind: Option<Doping>,
}

/// The gates found, and whether [`MAX_GATES`] cut the search short.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Gates {
    pub gates: Vec<Gate>,
    pub truncated: bool,
}

fn polygon(list: &DisplayList, i: usize) -> Option<(LayerId, &[(f64, f64)])> {
    match list.items.get(i)? {
        DisplayItem::Polygon { layer, points } => Some((*layer, points.as_slice())),
        _ => None,
    }
}

/// Width and length of the gate `g` on the diffusion `d`: the poly runs across the diffusion in
/// the direction it spans it.
fn size(g: &BBox, d: &BBox) -> (f64, f64) {
    let eps = 1e-6;
    let spans_y = g.y0 <= d.y0 + eps && g.y1 >= d.y1 - eps;
    let spans_x = g.x0 <= d.x0 + eps && g.x1 >= d.x1 - eps;
    match (spans_y, spans_x) {
        (true, false) => (g.height(), g.width()),
        (false, true) => (g.width(), g.height()),
        _ => (g.width().max(g.height()), g.width().min(g.height())),
    }
}

/// The type of a gate centred at `c`: an implant decides; failing that, when the list has N
/// wells, a gate inside one is a PMOS and any other an NMOS in the P substrate.
fn kind_at(
    list: &DisplayList,
    index: &SpatialIndex,
    tech: &TechMap,
    c: (f64, f64),
    wells_listed: bool,
) -> Option<Doping> {
    let mut near = Vec::new();
    index.query_point(c.0, c.1, 0.0, &mut near);
    let mut in_nwell = false;
    for &i in &near {
        let Some((layer, pts)) = polygon(list, i) else {
            continue;
        };
        let t = tech.get(layer);
        if !point_in_polygon(c, pts) {
            continue;
        }
        match (t.role, t.doping) {
            (LayerRole::Implant, Some(d)) => return Some(d),
            (LayerRole::Well, Some(Doping::N)) => in_nwell = true,
            _ => {}
        }
    }
    wells_listed.then_some(if in_nwell { Doping::P } else { Doping::N })
}

/// Every gate in `list`.
#[must_use]
pub fn find_gates(list: &DisplayList, index: &SpatialIndex, tech: &TechMap) -> Gates {
    let mut out = Gates::default();
    let mut near = Vec::new();
    let wells_listed = list.items.iter().any(|item| match item {
        DisplayItem::Polygon { layer, .. } => {
            let t = tech.get(*layer);
            t.role == LayerRole::Well && t.doping == Some(Doping::N)
        }
        _ => false,
    });
    for (i, item) in list.items.iter().enumerate() {
        let DisplayItem::Polygon { layer, points } = item else {
            continue;
        };
        let t = tech.get(*layer);
        if t.role != LayerRole::Poly {
            continue;
        }
        let Some(pb) = points_bbox(points) else {
            continue;
        };
        // A gate drawn as a layer of its own.
        if let Some(kind) = t.doping {
            let (width, length) = (pb.width().max(pb.height()), pb.width().min(pb.height()));
            if !out.push(Gate {
                outline: points.clone(),
                bbox: pb,
                width,
                length,
                kind: Some(kind),
            }) {
                return out;
            }
            continue;
        }
        near.clear();
        index.query_bbox(&pb, &mut near);
        for &j in &near {
            if j == i {
                continue;
            }
            let Some((dl, dpts)) = polygon(list, j) else {
                continue;
            };
            if tech.role(dl) != LayerRole::Diffusion {
                continue;
            }
            let Some(db) = points_bbox(dpts) else {
                continue;
            };
            // A comb of fingers joined outside the diffusion is one gate per finger.
            let mut parts: Vec<(Vec<(f64, f64)>, BBox)> = fingers(points, &db)
                .into_iter()
                .map(|b| (rect_points(&b), b))
                .collect();
            if parts.is_empty() {
                let outline = clip_to_box(points, &db);
                if let Some(gb) = points_bbox(&outline)
                    && polygon_area(&outline) > 0.0
                {
                    parts.push((outline, gb));
                }
            }
            for (outline, gb) in parts {
                if !is_rect(dpts) && !point_in_polygon(center(&gb), dpts) {
                    continue;
                }
                let (width, length) = size(&gb, &db);
                let kind = kind_at(list, index, tech, center(&gb), wells_listed);
                if !out.push(Gate {
                    outline,
                    bbox: gb,
                    width,
                    length,
                    kind,
                }) {
                    return out;
                }
            }
        }
    }
    out
}

/// Where `poly` runs right across the box `d`, one box per finger: found along the middle line
/// across `d`, kept only where the finger reaches from one side of `d` to the other.
fn fingers(poly: &[(f64, f64)], d: &BBox) -> Vec<BBox> {
    let whole = |a: (f64, f64), b: (f64, f64)| {
        segment_spans(a, b, poly)
            .first()
            .is_some_and(|&(t0, t1)| t0 <= 1e-9 && t1 >= 1.0 - 1e-9)
    };
    let (mx, my) = center(d);
    let mut out: Vec<BBox> = segment_spans((d.x0, my), (d.x1, my), poly)
        .into_iter()
        .map(|(t0, t1)| (d.x0 + t0 * d.width(), d.x0 + t1 * d.width()))
        .filter(|&(x0, x1)| whole(((x0 + x1) / 2.0, d.y0), ((x0 + x1) / 2.0, d.y1)))
        .map(|(x0, x1)| BBox {
            x0,
            y0: d.y0,
            x1,
            y1: d.y1,
        })
        .collect();
    if out.is_empty() {
        out = segment_spans((mx, d.y0), (mx, d.y1), poly)
            .into_iter()
            .map(|(t0, t1)| (d.y0 + t0 * d.height(), d.y0 + t1 * d.height()))
            .filter(|&(y0, y1)| whole((d.x0, (y0 + y1) / 2.0), (d.x1, (y0 + y1) / 2.0)))
            .map(|(y0, y1)| BBox {
                x0: d.x0,
                y0,
                x1: d.x1,
                y1,
            })
            .collect();
    }
    out
}

fn rect_points(b: &BBox) -> Vec<(f64, f64)> {
    vec![(b.x0, b.y0), (b.x1, b.y0), (b.x1, b.y1), (b.x0, b.y1)]
}

fn center(b: &BBox) -> (f64, f64) {
    ((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0)
}

impl Gates {
    /// Add a gate; `false` once full.
    fn push(&mut self, gate: Gate) -> bool {
        if self.gates.len() >= MAX_GATES {
            self.truncated = true;
            return false;
        }
        self.gates.push(gate);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Layer, Layout};

    fn rect(layer: LayerId, x0: f64, y0: f64, x1: f64, y1: f64) -> DisplayItem {
        DisplayItem::Polygon {
            layer,
            points: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
        }
    }

    #[test]
    fn poly_across_diffusion_is_a_gate_sized_and_typed_by_its_well() {
        let mut layout = Layout::default();
        let mut add = |n, d| {
            layout.intern_layer(Layer {
                gds: Some((n, d)),
                name: format!("{n}/{d}"),
            })
        };
        let (diff, poly, nwell) = (add(65, 20), add(66, 20), add(64, 20));
        let _ = (add(67, 20), add(68, 20));
        let tech = TechMap::new(&layout, &[]);
        let list = DisplayList {
            items: vec![
                // An NMOS: a vertical poly stripe across a wide diffusion, outside any N well.
                rect(diff, 0.0, 0.0, 100.0, 40.0),
                rect(poly, 40.0, -10.0, 55.0, 50.0),
                // A PMOS in an N well, its poly running sideways.
                rect(nwell, 0.0, 100.0, 100.0, 300.0),
                rect(diff, 20.0, 120.0, 60.0, 280.0),
                rect(poly, 10.0, 190.0, 70.0, 200.0),
                // Poly beside the diffusion is no gate.
                rect(poly, 120.0, 0.0, 130.0, 40.0),
                // A comb: two fingers joined above the diffusion are two gates.
                rect(diff, 200.0, 0.0, 300.0, 40.0),
                DisplayItem::Polygon {
                    layer: poly,
                    points: vec![
                        (220.0, -10.0),
                        (230.0, -10.0),
                        (230.0, 50.0),
                        (260.0, 50.0),
                        (260.0, -10.0),
                        (270.0, -10.0),
                        (270.0, 60.0),
                        (220.0, 60.0),
                    ],
                },
            ],
            ..DisplayList::default()
        };
        let index = SpatialIndex::for_display(&list);
        let found = find_gates(&list, &index, &tech);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert_eq!(found.gates.len(), 4);
        let comb: Vec<&Gate> = found.gates.iter().filter(|g| g.bbox.x0 >= 200.0).collect();
        assert_eq!(comb.len(), 2, "one gate per finger");
        assert!(
            comb.iter()
                .all(|g| near(g.width, 40.0) && near(g.length, 10.0))
        );
        let n = found
            .gates
            .iter()
            .find(|g| g.bbox.y0 < 50.0 && g.bbox.x0 < 100.0);
        assert!(n.is_some_and(|g| near(g.width, 40.0)
            && near(g.length, 15.0)
            && g.kind == Some(Doping::N)));
        let p = found.gates.iter().find(|g| g.bbox.y0 > 100.0);
        assert!(p.is_some_and(|g| near(g.width, 40.0)
            && near(g.length, 10.0)
            && g.kind == Some(Doping::P)));
    }
}
