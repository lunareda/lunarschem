// SPDX-License-Identifier: GPL-3.0-or-later
//! Following a net: every listed shape joined to a starting shape through touching shapes on
//! connected layers ([`TechMap::connects`]).
//!
//! The trace runs over a [`DisplayList`], so it sees what was listed: the part of the cell around
//! the view. Diffusion is a dead end, because a gate splits it into source and drain and telling
//! them apart needs shape subtraction this viewer does not do; contacts on it are still found.

use std::collections::{HashSet, VecDeque};

use serde::Serialize;

use crate::display::{DisplayItem, DisplayList};
use crate::geom::{point_in_polygon, points_bbox, polygons_touch};
use crate::model::LayerId;
use crate::query::SpatialIndex;
use crate::tech::{LayerRole, TechMap};

/// Most shapes one trace collects.
pub const MAX_NET_SHAPES: usize = 20_000;

/// The shapes of one net.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct NetTrace {
    /// Indices into the [`DisplayList`] items, in the order found.
    pub items: Vec<usize>,
    /// The net's name, from a label on one of its shapes.
    pub name: Option<String>,
    /// [`MAX_NET_SHAPES`] was reached before the net ended.
    pub truncated: bool,
}

fn polygon(list: &DisplayList, i: usize) -> Option<(LayerId, &[(f64, f64)])> {
    match list.items.get(i)? {
        DisplayItem::Polygon { layer, points } => Some((*layer, points.as_slice())),
        _ => None,
    }
}

/// The net of the polygon at `start` in `list`, or `None` when that is not a shape on a layer
/// that conducts.
#[must_use]
pub fn trace_net(
    list: &DisplayList,
    index: &SpatialIndex,
    tech: &TechMap,
    start: usize,
) -> Option<NetTrace> {
    let (layer, _) = polygon(list, start)?;
    if !tech.role(layer).conducts() {
        return None;
    }
    let mut seen = vec![false; list.items.len()];
    *seen.get_mut(start)? = true;
    let mut trace = NetTrace {
        items: vec![start],
        ..NetTrace::default()
    };
    let mut queue = VecDeque::from([start]);
    let mut near = Vec::new();
    while let Some(at) = queue.pop_front() {
        let Some((here, points)) = polygon(list, at) else {
            continue;
        };
        if tech.role(here) == LayerRole::Diffusion && at != start {
            continue;
        }
        let Some(bbox) = points_bbox(points) else {
            continue;
        };
        near.clear();
        index.query_bbox(&bbox, &mut near);
        for &other in &near {
            if seen.get(other).copied().unwrap_or(true) {
                continue;
            }
            let Some((there, other_points)) = polygon(list, other) else {
                continue;
            };
            if !tech.connects(here, there) || !polygons_touch(points, other_points) {
                continue;
            }
            if trace.items.len() >= MAX_NET_SHAPES {
                trace.truncated = true;
                return Some(trace.named(list, index, tech));
            }
            if let Some(s) = seen.get_mut(other) {
                *s = true;
            }
            // A diffusion strip is shared by the sources and drains of many transistors, so it is
            // not shown as part of the net; the contacts on it are.
            if tech.role(there) != LayerRole::Diffusion {
                trace.items.push(other);
                queue.push_back(other);
            }
        }
    }
    Some(trace.named(list, index, tech))
}

/// The top-most shown shape on a conducting layer under `point` (within `tol`), where a net
/// trace starts: the highest layer by height, or by routing level without one.
#[must_use]
pub fn conductor_at(
    list: &DisplayList,
    index: &SpatialIndex,
    tech: &TechMap,
    hidden: &HashSet<LayerId>,
    point: (f64, f64),
    tol: f64,
) -> Option<usize> {
    let mut near = Vec::new();
    index.query_point(point.0, point.1, tol, &mut near);
    let height = |layer: LayerId| {
        let t = tech.get(layer);
        t.z_um.map_or_else(
            || match t.role {
                LayerRole::Metal(n) => f64::from(n),
                _ => -1.0,
            },
            |(z, _)| z,
        )
    };
    near.into_iter()
        .filter_map(|i| Some((i, polygon(list, i)?)))
        .filter(|(_, (layer, pts))| {
            !hidden.contains(layer)
                && tech.role(*layer).conducts()
                && (point_in_polygon(point, pts) || tol > 0.0 && near_polygon(point, pts, tol))
        })
        .max_by(|(ia, (a, _)), (ib, (b, _))| height(*a).total_cmp(&height(*b)).then(ia.cmp(ib)))
        .map(|(i, _)| i)
}

/// `point` is within `tol` of the box of `pts`: enough for a click near a thin wire.
fn near_polygon(point: (f64, f64), pts: &[(f64, f64)], tol: f64) -> bool {
    points_bbox(pts).is_some_and(|b| {
        point.0 >= b.x0 - tol
            && point.0 <= b.x1 + tol
            && point.1 >= b.y0 - tol
            && point.1 <= b.y1 + tol
    })
}

impl NetTrace {
    /// Take the name from the first label that sits on one of the net's shapes.
    fn named(mut self, list: &DisplayList, index: &SpatialIndex, tech: &TechMap) -> Self {
        let mut on_net = vec![false; list.items.len()];
        for &i in &self.items {
            if let Some(slot) = on_net.get_mut(i) {
                *slot = true;
            }
        }
        let mut near = Vec::new();
        for item in &list.items {
            let DisplayItem::Text { layer, at, text } = item else {
                continue;
            };
            // Text on a label layer names its conductor; text on a conductor names that.
            let target = tech.get(*layer).attach.unwrap_or(*layer);
            near.clear();
            index.query_point(at.0, at.1, 0.0, &mut near);
            let hit = near.iter().any(|&i| {
                on_net.get(i).copied().unwrap_or(false)
                    && polygon(list, i)
                        .is_some_and(|(l, pts)| l == target && point_in_polygon(*at, pts))
            });
            if hit {
                self.name = Some(text.clone());
                break;
            }
        }
        self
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
    fn a_net_follows_vias_but_not_a_metal_crossing_over_it() {
        let mut layout = Layout::default();
        let mut add = |n, d| {
            layout.intern_layer(Layer {
                gds: Some((n, d)),
                name: format!("{n}/{d}"),
            })
        };
        let (li, mcon, met1, via, met2, label) = (
            add(67, 20),
            add(67, 44),
            add(68, 20),
            add(68, 44),
            add(69, 20),
            add(68, 5),
        );
        let _ = (add(65, 20), add(66, 20), add(66, 44));
        let tech = TechMap::new(&layout, &[]);
        assert_eq!(tech.profile, Some("sky130A"));
        let list = DisplayList {
            items: vec![
                rect(li, 0.0, 0.0, 100.0, 10.0),      // 0: start
                rect(mcon, 90.0, 0.0, 100.0, 10.0),   // 1: on it
                rect(met1, 85.0, 0.0, 200.0, 10.0),   // 2: joined by the contact
                rect(met1, 200.0, 0.0, 210.0, 50.0),  // 3: abuts 2
                rect(via, 200.0, 40.0, 210.0, 50.0),  // 4: via up
                rect(met2, 150.0, 40.0, 260.0, 50.0), // 5: metal 2 through the via
                rect(met2, 40.0, -20.0, 50.0, 30.0),  // 6: crosses the start, no via: other net
                DisplayItem::Text {
                    layer: label,
                    at: (205.0, 20.0),
                    text: "OUT".to_owned(),
                },
            ],
            ..DisplayList::default()
        };
        let index = SpatialIndex::for_display(&list);
        let net = trace_net(&list, &index, &tech, 0).unwrap_or_default();
        let mut found = net.items.clone();
        found.sort_unstable();
        assert_eq!(found, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(net.name.as_deref(), Some("OUT"));
        assert!(!net.truncated);
    }
}
