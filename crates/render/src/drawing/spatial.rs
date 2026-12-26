// SPDX-License-Identifier: GPL-3.0-or-later
//! Static flat 2D Bounding Volume Hierarchy ([`Bvh2d`]) and pre-indexed
//! display lists ([`IndexedScene`]) for $O(\log N)$ viewport culling, cached
//! wire junctions, hit-testing, and magnetic wire snapping on large circuits.

use std::collections::BTreeMap;

use lunarschem_core::{Document, Graphics, Instance, Point, transform_symbol_point};

use crate::bbox::{BoundingBox, HasBounds, symbol_body_bounds};
use crate::resolver::SymbolResolver;
use crate::scene::{Scene2d, draw_item_bounds};

const BVH_LEAF_SIZE: usize = 8;
const MAX_BVH_DEPTH: usize = 64;

#[derive(Debug, Clone)]
enum BvhNode {
    Leaf {
        bounds: BoundingBox,
        start: usize,
        len: usize,
    },
    Interior {
        bounds: BoundingBox,
        left: usize,
        right: usize,
    },
}

impl BvhNode {
    const fn bounds(&self) -> BoundingBox {
        match *self {
            Self::Leaf { bounds, .. } | Self::Interior { bounds, .. } => bounds,
        }
    }
}

struct BuildTask {
    node_idx: usize,
    start: usize,
    end: usize,
    depth: usize,
}

/// Zero-dependency static flat 2D axis-aligned Bounding Volume Hierarchy (BVH).
///
/// Built iteratively in $O(N \log N)$ time using median centroid partitioning so
/// degenerate/coincident inputs never overflow the call stack.
#[derive(Debug, Clone, Default)]
pub struct Bvh2d<T> {
    nodes: Vec<BvhNode>,
    entries: Vec<(BoundingBox, T)>,
}

impl<T> Bvh2d<T> {
    /// Build a [`Bvh2d`] from `(bounds, payload)` pairs.
    #[must_use]
    pub fn build(mut entries: Vec<(BoundingBox, T)>) -> Self {
        if entries.is_empty() {
            return Self {
                nodes: Vec::new(),
                entries,
            };
        }

        let placeholder_bounds = entries.first().map_or_else(
            || BoundingBox {
                min: Point::new(0.0, 0.0),
                max: Point::new(0.0, 0.0),
            },
            |(b, _)| *b,
        );

        let mut nodes = Vec::with_capacity(entries.len().saturating_mul(2).min(4096));
        nodes.push(BvhNode::Leaf {
            bounds: placeholder_bounds,
            start: 0,
            len: 0,
        });

        let mut stack = Vec::with_capacity(MAX_BVH_DEPTH);
        stack.push(BuildTask {
            node_idx: 0,
            start: 0,
            end: entries.len(),
            depth: 0,
        });

        while let Some(task) = stack.pop() {
            let Some(slice) = entries.get_mut(task.start..task.end) else {
                continue;
            };
            let Some((first_box, _)) = slice.first() else {
                continue;
            };
            let mut bounds = *first_box;
            let first_center = first_box.center();
            let mut min_cx = first_center.x;
            let mut max_cx = first_center.x;
            let mut min_cy = first_center.y;
            let mut max_cy = first_center.y;

            for (b, _) in slice.iter().skip(1) {
                bounds = bounds.union(*b);
                let c = b.center();
                min_cx = min_cx.min(c.x);
                max_cx = max_cx.max(c.x);
                min_cy = min_cy.min(c.y);
                max_cy = max_cy.max(c.y);
            }

            let count = task.end.saturating_sub(task.start);
            let span_x = max_cx - min_cx;
            let span_y = max_cy - min_cy;
            let degenerate = span_x <= 1e-9 && span_y <= 1e-9;

            if count <= BVH_LEAF_SIZE || task.depth >= MAX_BVH_DEPTH || degenerate {
                if let Some(slot) = nodes.get_mut(task.node_idx) {
                    *slot = BvhNode::Leaf {
                        bounds,
                        start: task.start,
                        len: count,
                    };
                }
                continue;
            }

            let split_x = span_x >= span_y;
            let mid_rel = count / 2;
            slice.select_nth_unstable_by(mid_rel, |a, b| {
                let ca = a.0.center();
                let cb = b.0.center();
                if split_x {
                    ca.x.total_cmp(&cb.x).then_with(|| ca.y.total_cmp(&cb.y))
                } else {
                    ca.y.total_cmp(&cb.y).then_with(|| ca.x.total_cmp(&cb.x))
                }
            });

            let mid = task.start + mid_rel;
            let left_idx = nodes.len();
            nodes.push(BvhNode::Leaf {
                bounds,
                start: 0,
                len: 0,
            });
            let right_idx = nodes.len();
            nodes.push(BvhNode::Leaf {
                bounds,
                start: 0,
                len: 0,
            });

            if let Some(slot) = nodes.get_mut(task.node_idx) {
                *slot = BvhNode::Interior {
                    bounds,
                    left: left_idx,
                    right: right_idx,
                };
            }

            stack.push(BuildTask {
                node_idx: right_idx,
                start: mid,
                end: task.end,
                depth: task.depth + 1,
            });
            stack.push(BuildTask {
                node_idx: left_idx,
                start: task.start,
                end: mid,
                depth: task.depth + 1,
            });
        }

        Self { nodes, entries }
    }

    /// Return `true` when the BVH contains no indexed entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of indexed entries stored in the BVH.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Overall world-space bounding box of the root node, or `None` when empty.
    #[must_use]
    pub fn bounds(&self) -> Option<BoundingBox> {
        self.nodes.first().map(BvhNode::bounds)
    }

    /// Visit every indexed entry whose bounding box intersects `query`.
    pub fn query_box(&self, query: BoundingBox, mut visit: impl FnMut(&BoundingBox, &T)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = Vec::with_capacity(MAX_BVH_DEPTH);
        stack.push(0usize);

        while let Some(idx) = stack.pop() {
            let Some(node) = self.nodes.get(idx) else {
                continue;
            };
            if !node.bounds().intersects(&query) {
                continue;
            }
            match *node {
                BvhNode::Leaf { start, len, .. } => {
                    if let Some(slice) = self.entries.get(start..start.saturating_add(len)) {
                        for (bbox, payload) in slice {
                            if bbox.intersects(&query) {
                                visit(bbox, payload);
                            }
                        }
                    }
                }
                BvhNode::Interior { left, right, .. } => {
                    stack.push(right);
                    stack.push(left);
                }
            }
        }
    }
}

/// Document entity variant stored in [`IndexedScene::entity_bvh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexedEntity {
    Instance(usize),
    Wire(usize),
    Pin(usize),
    Line(usize),
    Rect(usize),
    Arc(usize),
    Polygon(usize),
    Text(usize),
}

/// World-space placed symbol pin entry stored in [`IndexedScene::pin_bvh`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldPinEntry {
    pub instance_idx: usize,
    pub pin_idx: usize,
    pub pos: Point,
}

/// Pre-indexed [`Scene2d`] display list and spatial acceleration structures for
/// large-circuit viewport culling, cached wire junctions, hit-testing, and wire snapping.
#[derive(Debug, Clone)]
pub struct IndexedScene {
    pub scene: Scene2d,
    pub item_bounds: Vec<Option<BoundingBox>>,
    pub item_bvh: Bvh2d<usize>,
    pub wire_junctions: Vec<Point>,
    pub junction_bvh: Bvh2d<usize>,
    pub entity_bvh: Bvh2d<IndexedEntity>,
    pub pin_bvh: Bvh2d<WorldPinEntry>,
    pub wire_bvh: Bvh2d<usize>,
    /// The factor the scene's text was drawn at ([`crate::SceneOptions::text_scale`]), so
    /// that label hit boxes match the text on screen. 1.0 unless [`Self::with_text_scale`].
    pub text_scale: f64,
}

impl IndexedScene {
    /// The same index, for a scene whose text was drawn at `text_scale`.
    #[must_use]
    pub const fn with_text_scale(mut self, text_scale: f64) -> Self {
        self.text_scale = text_scale;
        self
    }

    /// Build an [`IndexedScene`] wrapping `scene` and spatially indexing `doc` + `resolver`.
    #[must_use]
    pub fn build(scene: Scene2d, doc: &Document, resolver: &dyn SymbolResolver) -> Self {
        let mut item_bounds = Vec::with_capacity(scene.items.len());
        let mut item_entries = Vec::with_capacity(scene.items.len());
        for (idx, item) in scene.items.iter().enumerate() {
            let bbox = draw_item_bounds(item);
            item_bounds.push(bbox);
            if let Some(b) = bbox {
                item_entries.push((b, idx));
            }
        }
        let item_bvh = Bvh2d::build(item_entries);

        let mut entity_entries = Vec::new();
        let mut pin_entries = Vec::new();
        let mut wire_entries = Vec::new();

        match doc {
            Document::Schematic(sch) => {
                entity_entries.reserve(sch.wires.len() + sch.instances.len());
                wire_entries.reserve(sch.wires.len());
                for (idx, wire) in sch.wires.iter().enumerate() {
                    if let Some(b) = BoundingBox::from_points(wire.a, wire.b) {
                        wire_entries.push((b, idx));
                        entity_entries.push((b, IndexedEntity::Wire(idx)));
                    }
                }
                for (inst_idx, inst) in sch.instances.iter().enumerate() {
                    if let Some(b) = instance_world_bounds(inst, resolver) {
                        entity_entries.push((b, IndexedEntity::Instance(inst_idx)));
                    }
                    let sym = lunarschem_core::resolve_instance_symbol(inst, resolver);
                    if let Some(sym) = sym {
                        for (pin_idx, pin) in sym.pins.iter().enumerate() {
                            let wp = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
                            if let Some(b) = BoundingBox::from_point(wp) {
                                pin_entries.push((
                                    b,
                                    WorldPinEntry {
                                        instance_idx: inst_idx,
                                        pin_idx,
                                        pos: wp,
                                    },
                                ));
                            }
                        }
                    }
                }
                push_graphics_entities(&sch.graphics, &mut entity_entries);
            }
            Document::Symbol(sym) => {
                for (idx, pin) in sym.pins.iter().enumerate() {
                    if let Some(b) = HasBounds::bounds(pin) {
                        entity_entries.push((b, IndexedEntity::Pin(idx)));
                    }
                }
                push_graphics_entities(&sym.graphics, &mut entity_entries);
            }
        }

        let wire_bvh = Bvh2d::build(wire_entries);
        let wire_junctions = compute_wire_junctions(doc, &wire_bvh);
        let junction_entries = wire_junctions
            .iter()
            .enumerate()
            .filter_map(|(idx, &pt)| BoundingBox::from_point(pt).map(|b| (b, idx)))
            .collect();

        Self {
            scene,
            item_bounds,
            item_bvh,
            wire_junctions,
            junction_bvh: Bvh2d::build(junction_entries),
            entity_bvh: Bvh2d::build(entity_entries),
            pin_bvh: Bvh2d::build(pin_entries),
            wire_bvh,
            text_scale: 1.0,
        }
    }

    /// Populate `out` with indices of [`Scene2d::items`] intersecting `viewport_world`,
    /// sorted in original scene draw order.
    pub fn query_visible_items(&self, viewport_world: BoundingBox, out: &mut Vec<usize>) {
        out.clear();
        self.item_bvh
            .query_box(viewport_world, |_, &idx| out.push(idx));
        out.sort_unstable();
    }

    /// Populate `out` with cached wire junction points intersecting `viewport_world`.
    pub fn query_visible_junctions(&self, viewport_world: BoundingBox, out: &mut Vec<Point>) {
        out.clear();
        self.junction_bvh.query_box(viewport_world, |_, &idx| {
            if let Some(&pt) = self.wire_junctions.get(idx) {
                out.push(pt);
            }
        });
    }
}

/// Compute the world-space hit/index bounding box of a placed schematic [`Instance`].
#[must_use]
pub fn instance_world_bounds(
    inst: &Instance,
    resolver: &dyn SymbolResolver,
) -> Option<BoundingBox> {
    lunarschem_core::resolve_instance_symbol(inst, resolver)
        .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
        .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
        .or_else(|| BoundingBox::from_point(inst.pos).map(|b| b.pad(8.0)))
}

fn push_graphics_entities(graphics: &Graphics, entries: &mut Vec<(BoundingBox, IndexedEntity)>) {
    for (idx, text) in graphics.texts.iter().enumerate() {
        if let Some(b) = HasBounds::bounds(text) {
            entries.push((b, IndexedEntity::Text(idx)));
        }
    }
    for (idx, line) in graphics.lines.iter().enumerate() {
        if let Some(b) = HasBounds::bounds(line) {
            entries.push((b, IndexedEntity::Line(idx)));
        }
    }
    for (idx, arc) in graphics.arcs.iter().enumerate() {
        if let Some(b) = HasBounds::bounds(arc) {
            entries.push((b, IndexedEntity::Arc(idx)));
        }
    }
    for (idx, poly) in graphics.polygons.iter().enumerate() {
        if let Some(b) = HasBounds::bounds(poly) {
            entries.push((b, IndexedEntity::Polygon(idx)));
        }
    }
    for (idx, rect) in graphics.rects.iter().enumerate() {
        if let Some(b) = HasBounds::bounds(rect) {
            entries.push((b, IndexedEntity::Rect(idx)));
        }
    }
}

fn point_to_segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f64::EPSILON {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a.x + t * dx;
    let proj_y = a.y + t * dy;
    (p.x - proj_x).hypot(p.y - proj_y)
}

fn compute_wire_junctions(doc: &Document, wire_bvh: &Bvh2d<usize>) -> Vec<Point> {
    let Document::Schematic(sch) = doc else {
        return Vec::new();
    };
    if sch.wires.len() < 2 {
        return Vec::new();
    }

    let quant = |p: Point| ((p.x * 1000.0).round() as i64, (p.y * 1000.0).round() as i64);
    let mut counts: BTreeMap<(i64, i64), (Point, usize)> = BTreeMap::new();
    for wire in &sch.wires {
        for pt in [wire.a, wire.b] {
            if !pt.is_finite() {
                continue;
            }
            let entry = counts.entry(quant(pt)).or_insert((pt, 0));
            entry.1 += 1;
        }
    }

    let mut junctions = Vec::new();
    for &(pt, count) in counts.values() {
        if count >= 3 {
            junctions.push(pt);
            continue;
        }
        let Some(query) = BoundingBox::from_point(pt).map(|b| b.pad(1e-3)) else {
            continue;
        };
        let mut is_t_junction = false;
        wire_bvh.query_box(query, |_, &wire_idx| {
            if is_t_junction {
                return;
            }
            if let Some(wire) = sch.wires.get(wire_idx) {
                let da = (pt.x - wire.a.x).hypot(pt.y - wire.a.y);
                let db = (pt.x - wire.b.x).hypot(pt.y - wire.b.y);
                if da > 1e-4 && db > 1e-4 && point_to_segment_distance(pt, wire.a, wire.b) <= 1e-4 {
                    is_t_junction = true;
                }
            }
        });
        if is_t_junction {
            junctions.push(pt);
        }
    }
    junctions
}
