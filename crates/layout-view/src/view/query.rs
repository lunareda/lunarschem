// SPDX-License-Identifier: GPL-3.0-or-later
//! Spatial indexing (BVH), shape hit-testing, and vertex/edge snapping for interactive inspection
//! and ruler measurements.

use std::collections::HashSet;

use serde::Serialize;

use crate::display::{DisplayItem, DisplayList};
use crate::geom::{edges, point_in_polygon, points_bbox, polygon_area};
use crate::model::{BBox, LayerId, Layout};
use crate::render::LayerLook;

const LEAF_SIZE: usize = 16;
const MAX_TREE_DEPTH: usize = 24;

#[derive(Debug, Clone)]
enum NodeKind {
    Leaf { start: usize, len: usize },
    Branch { left: usize, right: usize },
}

#[derive(Debug, Clone)]
struct Node {
    bbox: BBox,
    kind: NodeKind,
}

/// Pure-Rust bulk-loaded bounding-volume hierarchy for fast O(log N) viewport and point queries.
#[derive(Debug, Clone, Default)]
pub struct SpatialIndex {
    entries: Vec<(BBox, usize)>,
    nodes: Vec<Node>,
}

impl SpatialIndex {
    /// Build an index over `(bbox, payload_index)` entries.
    #[must_use]
    pub fn build(mut entries: Vec<(BBox, usize)>) -> Self {
        if entries.is_empty() {
            return Self::default();
        }
        let len = entries.len();
        let mut nodes = Vec::with_capacity(len / LEAF_SIZE + 1);
        build_node(&mut entries, 0, len, 0, &mut nodes);
        Self { entries, nodes }
    }

    /// Index the polygons of `list` by their bounding boxes; the payload is the item position.
    #[must_use]
    pub fn for_display(list: &DisplayList) -> Self {
        let entries = list
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| match item {
                DisplayItem::Polygon { points, .. } => points_bbox(points).map(|b| (b, i)),
                _ => None,
            })
            .collect();
        Self::build(entries)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Append every payload index whose bounding box touches `region`.
    pub fn query_bbox(&self, region: &BBox, out: &mut Vec<usize>) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0usize];
        while let Some(idx) = stack.pop() {
            let Some(node) = self.nodes.get(idx) else {
                continue;
            };
            if !node.bbox.touches(region) {
                continue;
            }
            match node.kind {
                NodeKind::Leaf { start, len } => {
                    if let Some(slice) = self.entries.get(start..start.saturating_add(len)) {
                        for &(b, payload) in slice {
                            if b.touches(region) {
                                out.push(payload);
                            }
                        }
                    }
                }
                NodeKind::Branch { left, right } => {
                    stack.push(right);
                    stack.push(left);
                }
            }
        }
    }

    /// Append every payload index whose bounding box comes within `tol` of `(x, y)`.
    pub fn query_point(&self, x: f64, y: f64, tol: f64, out: &mut Vec<usize>) {
        let region = BBox {
            x0: x - tol,
            y0: y - tol,
            x1: x + tol,
            y1: y + tol,
        };
        self.query_bbox(&region, out);
    }
}

fn build_node(
    entries: &mut [(BBox, usize)],
    start: usize,
    end: usize,
    depth: usize,
    nodes: &mut Vec<Node>,
) -> usize {
    let Some(slice) = entries.get(start..end) else {
        return 0;
    };
    let mut boxes = slice.iter().map(|&(b, _)| b);
    let Some(first) = boxes.next() else {
        return 0;
    };
    let bbox = boxes.fold(first, BBox::union);
    let len = end - start;
    let my_idx = nodes.len();
    if len <= LEAF_SIZE || depth >= MAX_TREE_DEPTH {
        nodes.push(Node {
            bbox,
            kind: NodeKind::Leaf { start, len },
        });
        return my_idx;
    }

    let split_x = bbox.width() >= bbox.height();
    let mid = start + len / 2;
    if let Some(sub) = entries.get_mut(start..end) {
        sub.sort_by(|a, b| {
            let ca = if split_x {
                a.0.x0 + a.0.x1
            } else {
                a.0.y0 + a.0.y1
            };
            let cb = if split_x {
                b.0.x0 + b.0.x1
            } else {
                b.0.y0 + b.0.y1
            };
            ca.total_cmp(&cb)
        });
    }

    nodes.push(Node {
        bbox,
        kind: NodeKind::Leaf { start, len },
    });
    let left = build_node(entries, start, mid, depth + 1, nodes);
    let right = build_node(entries, mid, end, depth + 1, nodes);
    if let Some(node) = nodes.get_mut(my_idx) {
        node.kind = NodeKind::Branch { left, right };
    }
    my_idx
}

/// Properties of a shape selected on the layout canvas.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HitResult {
    pub layer: LayerId,
    pub layer_name: String,
    pub gds: Option<(i32, i32)>,
    /// Bounding box in database units of the viewed cell.
    pub bbox: BBox,
    /// Outline points in database units of the viewed cell.
    pub points: Vec<(f64, f64)>,
    /// Polygon area in square micrometres.
    pub area_um2: f64,
}

/// The polygons of `list` whose boxes come within `tol` of `point`, in drawing order.
fn candidates<'a>(
    list: &'a DisplayList,
    index: &SpatialIndex,
    hidden: &HashSet<LayerId>,
    point: (f64, f64),
    tol: f64,
) -> impl Iterator<Item = (LayerId, &'a [(f64, f64)])> {
    let mut found = Vec::new();
    index.query_point(point.0, point.1, tol, &mut found);
    // Later items are drawn on top, so keep the list order for ties.
    found.sort_unstable();
    found
        .into_iter()
        .filter_map(move |i| match list.items.get(i) {
            Some(DisplayItem::Polygon { layer, points }) if !hidden.contains(layer) => {
                Some((*layer, points.as_slice()))
            }
            _ => None,
        })
}

/// Find the visible polygon in `list` covering or within `tol_dbu` of `point_dbu`: the smallest
/// one, so a click picks the wire under it rather than a boundary around the whole cell, and of
/// equal ones the topmost.
/// `index` must be [`SpatialIndex::for_display`] of the same `list`.
#[must_use]
pub fn hit_test_display(
    layout: &Layout,
    list: &DisplayList,
    index: &SpatialIndex,
    looks: &[LayerLook],
    hidden: &HashSet<LayerId>,
    point_dbu: (f64, f64),
    tol_dbu: f64,
) -> Option<HitResult> {
    struct HitCandidate<'a> {
        size: f64,
        order: usize,
        layer: LayerId,
        points: &'a [(f64, f64)],
        bbox: BBox,
    }
    let mut best: Option<HitCandidate<'_>> = None;
    for (layer, points) in candidates(list, index, hidden, point_dbu, tol_dbu) {
        if points.len() < 3 {
            continue;
        }
        let Some(bbox) = points_bbox(points) else {
            continue;
        };
        let hit = point_in_polygon(point_dbu, points)
            || nearest_edge_point(point_dbu, points).is_some_and(|(_, d2)| d2 <= tol_dbu * tol_dbu);
        if !hit {
            continue;
        }
        let order = looks.get(layer.0 as usize).map_or(usize::MAX, |l| l.order);
        let size = bbox.width() * bbox.height();
        let better = best
            .as_ref()
            .is_none_or(|c| size < c.size || (size <= c.size && order >= c.order));
        if better {
            best = Some(HitCandidate {
                size,
                order,
                layer,
                points,
                bbox,
            });
        }
    }
    let HitCandidate {
        layer,
        points,
        bbox,
        ..
    } = best?;
    let (layer_name, gds) = layout
        .layer(layer)
        .map_or_else(|| (String::new(), None), |l| (l.name.clone(), l.gds));
    let area_dbu2 = polygon_area(points);
    let area_um2 = area_dbu2 * layout.dbu_um * layout.dbu_um;
    Some(HitResult {
        layer,
        layer_name,
        gds,
        bbox,
        points: points.to_vec(),
        area_um2,
    })
}

/// Snap `point_dbu` to the nearest visible polygon vertex (preferred) or edge within `tol_dbu`.
/// `index` must be [`SpatialIndex::for_display`] of the same `list`.
#[must_use]
pub fn snap_display(
    list: &DisplayList,
    index: &SpatialIndex,
    hidden: &HashSet<LayerId>,
    point_dbu: (f64, f64),
    tol_dbu: f64,
) -> Option<(f64, f64)> {
    let tol2 = tol_dbu * tol_dbu;
    let mut best_vertex: Option<((f64, f64), f64)> = None;
    let mut best_edge: Option<((f64, f64), f64)> = None;

    for (_, points) in candidates(list, index, hidden, point_dbu, tol_dbu) {
        if points.len() < 2 {
            continue;
        }
        for &p in points {
            let dx = p.0 - point_dbu.0;
            let dy = p.1 - point_dbu.1;
            let d2 = dx * dx + dy * dy;
            if d2 <= tol2 && best_vertex.is_none_or(|(_, b)| d2 < b) {
                best_vertex = Some((p, d2));
            }
        }
        if best_vertex.is_none()
            && let Some((proj, d2)) = nearest_edge_point(point_dbu, points)
            && d2 <= tol2
            && best_edge.is_none_or(|(_, b)| d2 < b)
        {
            best_edge = Some((proj, d2));
        }
    }

    best_vertex.or(best_edge).map(|(p, _)| p)
}

fn nearest_edge_point(p: (f64, f64), pts: &[(f64, f64)]) -> Option<((f64, f64), f64)> {
    if pts.len() < 2 {
        return None;
    }
    let mut best: Option<((f64, f64), f64)> = None;
    for (a, b) in edges(pts) {
        let abx = b.0 - a.0;
        let aby = b.1 - a.1;
        let len2 = abx * abx + aby * aby;
        let t = if len2 > f64::EPSILON {
            (((p.0 - a.0) * abx + (p.1 - a.1) * aby) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let proj = (a.0 + t * abx, a.1 + t * aby);
        let dx = p.0 - proj.0;
        let dy = p.1 - proj.1;
        let d2 = dx * dx + dy * dy;
        if best.is_none_or(|(_, bd)| d2 < bd) {
            best = Some((proj, d2));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Layer;

    #[test]
    fn spatial_index_finds_overlapping_entries() {
        let items: Vec<(BBox, usize)> = (0..100)
            .map(|i| {
                let x = f64::from(i * 10);
                (
                    BBox {
                        x0: x,
                        y0: 0.0,
                        x1: x + 5.0,
                        y1: 5.0,
                    },
                    usize::try_from(i).unwrap_or(0),
                )
            })
            .collect();
        let index = SpatialIndex::build(items);
        let mut hits = Vec::new();
        index.query_point(252.0, 2.5, 1.0, &mut hits);
        assert_eq!(hits, vec![25]);
    }

    #[test]
    fn hit_test_and_snap_work_on_visible_polygons() {
        let mut layout = Layout {
            name: "t".to_owned(),
            dbu_um: 0.001,
            ..Layout::default()
        };
        let layer = layout.intern_layer(Layer {
            gds: Some((68, 20)),
            name: "68/20 met1".to_owned(),
        });
        let boundary = layout.intern_layer(Layer {
            gds: Some((235, 4)),
            name: "235/4".to_owned(),
        });
        let list = DisplayList {
            items: vec![
                DisplayItem::Polygon {
                    layer,
                    points: vec![(0.0, 0.0), (1000.0, 0.0), (1000.0, 2000.0), (0.0, 2000.0)],
                },
                // A cell boundary drawn over everything, as layers without a style are.
                DisplayItem::Polygon {
                    layer: boundary,
                    points: vec![
                        (-50.0, -50.0),
                        (5000.0, -50.0),
                        (5000.0, 5000.0),
                        (-50.0, 5000.0),
                    ],
                },
            ],
            bbox: None,
            truncated: false,
        };
        let hidden = HashSet::new();
        let index = SpatialIndex::for_display(&list);
        let hit = hit_test_display(&layout, &list, &index, &[], &hidden, (500.0, 500.0), 10.0);
        assert!(hit.is_some());
        if let Some(h) = hit {
            assert_eq!(h.layer_name, "68/20 met1");
            assert!((h.area_um2 - 2.0).abs() < 1e-9);
        }
        // A hidden layer can be neither picked nor snapped to.
        let hide = HashSet::from([layer, boundary]);
        assert!(
            hit_test_display(&layout, &list, &index, &[], &hide, (500.0, 500.0), 10.0).is_none()
        );
        assert!(snap_display(&list, &index, &hide, (1004.0, 3.0), 10.0).is_none());
        // Vertex snap beats edge snap
        assert_eq!(
            snap_display(&list, &index, &hidden, (1004.0, 3.0), 10.0),
            Some((1000.0, 0.0))
        );
        // Edge snap on horizontal segment
        assert_eq!(
            snap_display(&list, &index, &hidden, (500.0, 4.0), 10.0),
            Some((500.0, 0.0))
        );
    }
}
