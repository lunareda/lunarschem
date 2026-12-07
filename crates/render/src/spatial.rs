// SPDX-License-Identifier: GPL-3.0-or-later
//! Static flat 2D Bounding Volume Hierarchy ([`Bvh2d`]) and pre-indexed
//! display lists ([`IndexedScene`]) for $O(\log N)$ viewport culling, cached
//! wire junctions, hit-testing, and magnetic wire snapping on large circuits.

use std::collections::BTreeMap;

use ferroschem_core::{Document, Graphics, Instance, Point, transform_symbol_point};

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
}

impl IndexedScene {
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
                    let sym = inst
                        .embedded_symbol
                        .as_ref()
                        .or_else(|| resolver.resolve_symbol(&inst.symbol));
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
    inst.embedded_symbol
        .as_ref()
        .or_else(|| resolver.resolve_symbol(&inst.symbol))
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

#[cfg(test)]
mod tests {
    use ferroschem_core::{
        Arc as CoreArc, LayerRole, Line, Pin, PinDirection, Polygon, Properties, Rect, Rotation,
        Schematic, Symbol, Text, Wire,
    };

    use super::*;
    use crate::palette::LayerPalette;
    use crate::resolver::MemoryLibrary;
    use crate::scene::{Scene2d, SceneOptions};

    fn make_test_resistor_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.graphics.lines.push(Line {
            layer: LayerRole::SymbolBody,
            a: Point::new(0.0, -20.0),
            b: Point::new(0.0, 20.0),
            props: Properties::default(),
        });
        sym.graphics.rects.push(Rect {
            layer: LayerRole::SymbolBody,
            a: Point::new(-6.0, -12.0),
            b: Point::new(6.0, 12.0),
            props: Properties::default(),
        });
        sym.pins.push(Pin {
            name: "P".to_owned(),
            dir: PinDirection::InOut,
            pos: Point::new(0.0, -20.0),
            size: Point::new(5.0, 5.0),
            props: Properties::default(),
        });
        sym.pins.push(Pin {
            name: "M".to_owned(),
            dir: PinDirection::InOut,
            pos: Point::new(0.0, 20.0),
            size: Point::new(5.0, 5.0),
            props: Properties::default(),
        });
        sym
    }

    fn make_instance(symbol: &str, x: f64, y: f64, name: &str) -> Instance {
        let mut props = Properties::default();
        props.set("name", name);
        props.set("value", "1k");
        Instance {
            symbol: symbol.to_owned(),
            pos: Point::new(x, y),
            rot: Rotation::Deg0,
            flip: false,
            props,
            raw_text: None,
            embedded_symbol: None,
        }
    }

    #[test]
    fn bvh_empty_and_degenerate_coincident_boxes_query_safely() -> Result<(), &'static str> {
        let empty = Bvh2d::<usize>::build(Vec::new());
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert!(empty.bounds().is_none());

        let probe = BoundingBox::from_points(Point::new(-10.0, -10.0), Point::new(10.0, 10.0))
            .ok_or("valid probe box")?;
        let mut empty_hits = Vec::new();
        empty.query_box(probe, |_, &idx| empty_hits.push(idx));
        assert!(empty_hits.is_empty());

        let coincident = BoundingBox::from_points(Point::new(10.0, -20.0), Point::new(20.0, -10.0))
            .ok_or("valid coincident box")?;
        let entries: Vec<(BoundingBox, usize)> = (0..120).map(|i| (coincident, i)).collect();
        let bvh = Bvh2d::build(entries);
        assert!(!bvh.is_empty());
        assert_eq!(bvh.len(), 120);
        assert_eq!(bvh.bounds(), Some(coincident));

        let hit_query = BoundingBox::from_points(Point::new(15.0, -15.0), Point::new(25.0, -5.0))
            .ok_or("valid hit query")?;
        let mut hits = Vec::new();
        bvh.query_box(hit_query, |_, &idx| hits.push(idx));
        hits.sort_unstable();
        assert_eq!(hits, (0..120).collect::<Vec<_>>());

        let miss_query =
            BoundingBox::from_points(Point::new(100.0, 100.0), Point::new(120.0, 120.0))
                .ok_or("valid miss query")?;
        let mut misses = Vec::new();
        bvh.query_box(miss_query, |_, &idx| misses.push(idx));
        assert!(misses.is_empty());
        Ok(())
    }

    #[test]
    fn bvh_query_box_matches_linear_scan_and_preserves_scene_draw_order() -> Result<(), &'static str>
    {
        let mut entries = Vec::with_capacity(240);
        for i in 0..240usize {
            let cx = ((i * 37) % 193) as f64 * 10.0 - 900.0;
            let cy = ((i * 73) % 151) as f64 * 10.0 - 700.0;
            let half_w = if i % 11 == 0 {
                0.0
            } else {
                ((i % 7) + 1) as f64 * 8.0
            };
            let half_h = if i % 13 == 0 {
                0.0
            } else {
                ((i % 5) + 1) as f64 * 6.0
            };
            let bbox = BoundingBox::from_points(
                Point::new(cx - half_w, cy - half_h),
                Point::new(cx + half_w, cy + half_h),
            )
            .ok_or("valid generated box")?;
            entries.push((bbox, i));
        }

        let bvh = Bvh2d::build(entries.clone());
        assert_eq!(bvh.len(), entries.len());

        let queries = [
            BoundingBox::from_points(Point::new(-500.0, -400.0), Point::new(100.0, 150.0))
                .ok_or("q0")?,
            BoundingBox::from_points(Point::new(-950.0, -750.0), Point::new(-850.0, -600.0))
                .ok_or("q1")?,
            BoundingBox::from_points(Point::new(0.0, -700.0), Point::new(20.0, 700.0))
                .ok_or("q2")?,
            BoundingBox::from_points(Point::new(5000.0, 5000.0), Point::new(5100.0, 5100.0))
                .ok_or("q3")?,
            BoundingBox::from_point(Point::new(0.0, 0.0)).ok_or("q4")?,
        ];

        for q in queries {
            let mut got = Vec::new();
            bvh.query_box(q, |_, &idx| got.push(idx));
            got.sort_unstable();

            let expected: Vec<usize> = entries
                .iter()
                .filter_map(|(b, idx)| b.intersects(&q).then_some(*idx))
                .collect();
            assert_eq!(got, expected);
        }

        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("res.sym", make_test_resistor_symbol());

        let mut sch = Schematic::default();
        for idx in 0..16usize {
            let x = (idx % 4) as f64 * 120.0;
            let y = (idx / 4) as f64 * 120.0;
            sch.instances
                .push(make_instance("res.sym", x, y, &format!("R{idx}")));
            sch.wires.push(Wire {
                a: Point::new(x, y - 40.0),
                b: Point::new(x, y - 20.0),
                props: Properties::default(),
            });
        }
        sch.graphics.lines.push(Line {
            layer: LayerRole::Wire,
            a: Point::new(-20.0, -20.0),
            b: Point::new(40.0, 40.0),
            props: Properties::default(),
        });
        sch.graphics.arcs.push(CoreArc {
            layer: LayerRole::SymbolBody,
            center: Point::new(120.0, 120.0),
            radius: 15.0,
            start_angle: 0.0,
            arc_angle: 180.0,
            props: Properties::default(),
        });
        sch.graphics.polygons.push(Polygon {
            layer: LayerRole::SymbolBody,
            points: vec![
                Point::new(300.0, 300.0),
                Point::new(340.0, 300.0),
                Point::new(320.0, 330.0),
            ],
            props: Properties::default(),
        });
        sch.graphics.texts.push(Text {
            text: "TOP".to_owned(),
            pos: Point::new(10.0, -60.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.3,
            yscale: 0.3,
            layer: LayerRole::Text,
            props: Properties::default(),
        });

        let doc = Document::Schematic(sch.clone());
        let scene = Scene2d::from_schematic_with_resolver(
            &sch,
            &LayerPalette::default(),
            &SceneOptions::default(),
            &lib,
            None,
            "",
        );
        let indexed = IndexedScene::build(scene, &doc, &lib);

        let vp = BoundingBox::from_points(Point::new(-30.0, -70.0), Point::new(160.0, 160.0))
            .ok_or("valid viewport")?;
        let mut visible = Vec::new();
        indexed.query_visible_items(vp, &mut visible);

        assert!(!visible.is_empty());
        assert!(visible.windows(2).all(|w| w[0] < w[1]));

        let brute_force: Vec<usize> = indexed
            .item_bounds
            .iter()
            .enumerate()
            .filter_map(|(idx, b)| b.filter(|bb| bb.intersects(&vp)).map(|_| idx))
            .collect();
        assert_eq!(visible, brute_force);
        Ok(())
    }

    #[test]
    fn compute_wire_junctions_handles_t_cross_interior_and_non_touching_crossing()
    -> Result<(), &'static str> {
        let mk_wire = |ax: f64, ay: f64, bx: f64, by: f64| Wire {
            a: Point::new(ax, ay),
            b: Point::new(bx, by),
            props: Properties::default(),
        };

        // 1. 3-way T-junction meeting at (0, 0).
        let mut sch_t3 = Schematic::default();
        sch_t3.wires.push(mk_wire(-40.0, 0.0, 0.0, 0.0));
        sch_t3.wires.push(mk_wire(0.0, 0.0, 40.0, 0.0));
        sch_t3.wires.push(mk_wire(0.0, 0.0, 0.0, 40.0));
        let indexed_t3 = IndexedScene::build(
            Scene2d::default(),
            &Document::Schematic(sch_t3),
            &crate::resolver::EmptyResolver,
        );
        assert_eq!(indexed_t3.wire_junctions, vec![Point::new(0.0, 0.0)]);

        // 2. 4-way cross meeting at (50, 50).
        let mut sch_x4 = Schematic::default();
        sch_x4.wires.push(mk_wire(10.0, 50.0, 50.0, 50.0));
        sch_x4.wires.push(mk_wire(50.0, 50.0, 90.0, 50.0));
        sch_x4.wires.push(mk_wire(50.0, 10.0, 50.0, 50.0));
        sch_x4.wires.push(mk_wire(50.0, 50.0, 50.0, 90.0));
        let indexed_x4 = IndexedScene::build(
            Scene2d::default(),
            &Document::Schematic(sch_x4),
            &crate::resolver::EmptyResolver,
        );
        assert_eq!(indexed_x4.wire_junctions, vec![Point::new(50.0, 50.0)]);

        // 3. Interior T-junction on a continuous wire segment.
        let mut sch_interior = Schematic::default();
        sch_interior.wires.push(mk_wire(0.0, 100.0, 100.0, 100.0));
        sch_interior.wires.push(mk_wire(40.0, 100.0, 40.0, 140.0));
        let indexed_interior = IndexedScene::build(
            Scene2d::default(),
            &Document::Schematic(sch_interior),
            &crate::resolver::EmptyResolver,
        );
        assert_eq!(
            indexed_interior.wire_junctions,
            vec![Point::new(40.0, 100.0)]
        );

        // 4. Non-touching X-crossing must NOT produce a junction.
        let mut sch_cross = Schematic::default();
        sch_cross.wires.push(mk_wire(-50.0, 200.0, 50.0, 200.0));
        sch_cross.wires.push(mk_wire(0.0, 150.0, 0.0, 250.0));
        let indexed_cross = IndexedScene::build(
            Scene2d::default(),
            &Document::Schematic(sch_cross),
            &crate::resolver::EmptyResolver,
        );
        assert!(indexed_cross.wire_junctions.is_empty());

        // 5. query_visible_junctions filters to viewport.
        let mut sch_multi = Schematic::default();
        sch_multi.wires.push(mk_wire(-40.0, 0.0, 0.0, 0.0));
        sch_multi.wires.push(mk_wire(0.0, 0.0, 40.0, 0.0));
        sch_multi.wires.push(mk_wire(0.0, 0.0, 0.0, 40.0));
        sch_multi.wires.push(mk_wire(500.0, 500.0, 600.0, 500.0));
        sch_multi.wires.push(mk_wire(540.0, 500.0, 540.0, 560.0));
        let indexed_multi = IndexedScene::build(
            Scene2d::default(),
            &Document::Schematic(sch_multi),
            &crate::resolver::EmptyResolver,
        );
        assert_eq!(indexed_multi.wire_junctions.len(), 2);

        let vp = BoundingBox::from_points(Point::new(-50.0, -50.0), Point::new(50.0, 50.0))
            .ok_or("valid vp")?;
        let mut visible_j = Vec::new();
        indexed_multi.query_visible_junctions(vp, &mut visible_j);
        assert_eq!(visible_j, vec![Point::new(0.0, 0.0)]);
        Ok(())
    }

    #[test]
    fn large_1500_instance_1500_wire_schematic_achieves_over_90_percent_culling()
    -> Result<(), &'static str> {
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("res.sym", make_test_resistor_symbol());

        let mut sch = Schematic::default();
        sch.instances.reserve(1500);
        sch.wires.reserve(1500);

        const COLS: usize = 50;
        const ROWS: usize = 30;
        const PITCH_X: f64 = 120.0;
        const PITCH_Y: f64 = 100.0;

        let mut wire_count = 0usize;
        for row in 0..ROWS {
            for col in 0..COLS {
                let x = col as f64 * PITCH_X;
                let y = row as f64 * PITCH_Y;
                let idx = row * COLS + col;
                sch.instances
                    .push(make_instance("res.sym", x, y, &format!("R{idx}")));
                if wire_count < 1500 {
                    sch.wires.push(Wire {
                        a: Point::new(x, y - 40.0),
                        b: Point::new(x, y - 20.0),
                        props: Properties::default(),
                    });
                    wire_count += 1;
                }
            }
        }
        assert_eq!(sch.instances.len(), 1500);
        assert_eq!(sch.wires.len(), 1500);

        let doc = Document::Schematic(sch.clone());
        let scene = Scene2d::from_schematic_with_resolver(
            &sch,
            &LayerPalette::default(),
            &SceneOptions::default(),
            &lib,
            None,
            "",
        );
        let indexed = IndexedScene::build(scene, &doc, &lib);

        let total = indexed.scene.items.len();
        assert!(total > 1500, "expected >1500 scene items, got {total}");

        // Zoomed-in corner quadrant covering roughly 2x2 cells out of 50x30.
        let corner_vp =
            BoundingBox::from_points(Point::new(-40.0, -60.0), Point::new(180.0, 140.0))
                .ok_or("valid corner viewport")?;
        let mut visible = Vec::new();
        indexed.query_visible_items(corner_vp, &mut visible);

        assert!(!visible.is_empty());
        let culled = total.saturating_sub(visible.len());
        let cull_ratio = culled as f64 / total as f64;
        assert!(
            cull_ratio > 0.90,
            "expected >90% culling ratio, got {:.2}% (visible={}, total={})",
            cull_ratio * 100.0,
            visible.len(),
            total
        );
        Ok(())
    }
}
