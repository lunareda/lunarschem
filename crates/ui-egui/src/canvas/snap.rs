// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometric hit-testing and magnetic wire snapping (`Pin`,
//! `WireEndpoint`, `WireBody`, `Grid`, and orthogonal alignment assist).

use std::collections::BTreeSet;

use lunarschem_core::{Document, Graphics, Instance, Point};
use lunarschem_render::{
    BoundingBox, HasBounds, IndexedEntity, IndexedScene, SymbolResolver, instance_label_boxes,
    instance_world_bounds, symbol_body_bounds,
};

/// Single geometric hit result from clicking on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitTarget {
    #[default]
    None,
    Instance(usize),
    /// Repositionable `@prop` label `(instance_idx, symbol_text_idx)` on an instance.
    InstanceLabel(usize, usize),
    Wire(usize),
    Pin(usize),
    Line(usize),
    Rect(usize),
    Arc(usize),
    Polygon(usize),
    Text(usize),
}

/// Magnetic snap target category during wire drawing and placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SnapKind {
    Pin,
    WireEndpoint,
    WireBody,
    Grid,
    #[default]
    Free,
}

pub(crate) fn point_to_segment_distance(p: Point, a: Point, b: Point) -> f64 {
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

fn snap_world_if(pt: Point, snap: bool, step: f64) -> Point {
    if snap {
        pt.snap_to_grid(step).unwrap_or(pt)
    } else {
        pt
    }
}

/// Whether `at`, `dist` from the pointer, is the start the wire is being drawn away from. It holds the
/// pointer no longer, or a wire of one grid step could not end.
fn leaves_start(at: Point, dist: f64, start: Option<Point>, grid_spacing: f64) -> bool {
    start == Some(at) && dist > grid_spacing / 2.0
}

/// Resolve the snapped coordinate and target category for magnetic orthogonal wiring.
///
/// Priority order:
/// 1. Symbol pin center within `14.0 / zoom`
/// 2. Existing wire endpoint within `12.0 / zoom`
/// 3. Existing wire body (T-junction snap) within `8.0 / zoom`
/// 4. Grid point (when `snap_to_grid` is enabled)
/// 5. Freehand orthogonal alignment assist (`6.0 / zoom` against `active_start`)
#[cfg(test)]
pub(crate) fn resolve_wire_snap(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    world_pt: Point,
    zoom: f64,
    snap_to_grid: bool,
    grid_spacing: f64,
    active_start: Option<Point>,
) -> (Point, SnapKind) {
    use lunarschem_core::transform_symbol_point;
    let z = zoom.max(0.05);
    if let Document::Schematic(sch) = doc {
        let pin_tol = 14.0 / z;
        let mut best_pin: Option<(Point, f64)> = None;
        for inst in &sch.instances {
            let sym = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol));
            let Some(sym) = sym else { continue };
            for pin in &sym.pins {
                let world_pin = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
                let dist = (world_pt.x - world_pin.x).hypot(world_pt.y - world_pin.y);
                if dist <= pin_tol
                    && !leaves_start(world_pin, dist, active_start, grid_spacing)
                    && best_pin.is_none_or(|(_, d)| dist < d)
                {
                    best_pin = Some((world_pin, dist));
                }
            }
        }
        if let Some((pin_pt, _)) = best_pin {
            return (pin_pt, SnapKind::Pin);
        }

        let ep_tol = 12.0 / z;
        let mut best_ep: Option<(Point, f64)> = None;
        for wire in &sch.wires {
            for ep in [wire.a, wire.b] {
                let dist = (world_pt.x - ep.x).hypot(world_pt.y - ep.y);
                if dist <= ep_tol
                    && !leaves_start(ep, dist, active_start, grid_spacing)
                    && best_ep.is_none_or(|(_, d)| dist < d)
                {
                    best_ep = Some((ep, dist));
                }
            }
        }
        if let Some((ep, _)) = best_ep {
            return (ep, SnapKind::WireEndpoint);
        }

        let body_tol = 8.0 / z;
        let mut best_wire: Option<(Point, Point, f64)> = None;
        for wire in &sch.wires {
            let dist = point_to_segment_distance(world_pt, wire.a, wire.b);
            if dist <= body_tol && best_wire.is_none_or(|(_, _, d)| dist < d) {
                best_wire = Some((wire.a, wire.b, dist));
            }
        }
        if let Some((a, b, _)) = best_wire {
            let projected = project_onto_wire(
                a,
                b,
                world_pt,
                body_tol,
                snap_to_grid,
                grid_spacing,
                active_start,
            );
            return (projected, SnapKind::WireBody);
        }
    }

    if snap_to_grid {
        return (snap_world_if(world_pt, true, grid_spacing), SnapKind::Grid);
    }

    if let Some(start) = active_start {
        let align_tol = 6.0 / z;
        let dx = (world_pt.x - start.x).abs();
        let dy = (world_pt.y - start.y).abs();
        if dx <= align_tol && dx <= dy {
            return (Point::new(start.x, world_pt.y), SnapKind::Free);
        }
        if dy <= align_tol {
            return (Point::new(world_pt.x, start.y), SnapKind::Free);
        }
    }

    (world_pt, SnapKind::Free)
}

/// BVH-accelerated equivalent of [`resolve_wire_snap`] using [`IndexedScene::pin_bvh`] and
/// [`IndexedScene::wire_bvh`].
pub(crate) fn resolve_wire_snap_indexed(
    indexed: &IndexedScene,
    doc: &Document,
    world_pt: Point,
    zoom: f64,
    snap_to_grid: bool,
    grid_spacing: f64,
    active_start: Option<Point>,
) -> (Point, SnapKind) {
    let z = zoom.max(0.05);
    if let Document::Schematic(sch) = doc {
        let pin_tol = 14.0 / z;
        if let Some(pin_query) = BoundingBox::from_point(world_pt).map(|b| b.pad(pin_tol)) {
            let mut best_pin: Option<(Point, f64, usize, usize)> = None;
            indexed.pin_bvh.query_box(pin_query, |_, entry| {
                let dist = (world_pt.x - entry.pos.x).hypot(world_pt.y - entry.pos.y);
                if dist <= pin_tol
                    && !leaves_start(entry.pos, dist, active_start, grid_spacing)
                    && best_pin.is_none_or(|(_, d, bi, bp)| {
                        dist < d || (dist == d && (entry.instance_idx, entry.pin_idx) < (bi, bp))
                    })
                {
                    best_pin = Some((entry.pos, dist, entry.instance_idx, entry.pin_idx));
                }
            });
            if let Some((pin_pt, _, _, _)) = best_pin {
                return (pin_pt, SnapKind::Pin);
            }
        }

        let ep_tol = 12.0 / z;
        if let Some(ep_query) = BoundingBox::from_point(world_pt).map(|b| b.pad(ep_tol)) {
            let mut best_ep: Option<(Point, f64, usize, usize)> = None;
            indexed.wire_bvh.query_box(ep_query, |_, &wire_idx| {
                if let Some(wire) = sch.wires.get(wire_idx) {
                    for (ep_idx, ep) in [wire.a, wire.b].into_iter().enumerate() {
                        let dist = (world_pt.x - ep.x).hypot(world_pt.y - ep.y);
                        if dist <= ep_tol
                            && !leaves_start(ep, dist, active_start, grid_spacing)
                            && best_ep.is_none_or(|(_, d, bw, be)| {
                                dist < d || (dist == d && (wire_idx, ep_idx) < (bw, be))
                            })
                        {
                            best_ep = Some((ep, dist, wire_idx, ep_idx));
                        }
                    }
                }
            });
            if let Some((ep, _, _, _)) = best_ep {
                return (ep, SnapKind::WireEndpoint);
            }
        }

        let body_tol = 8.0 / z;
        if let Some(body_query) = BoundingBox::from_point(world_pt).map(|b| b.pad(body_tol)) {
            let mut best_wire: Option<(Point, Point, f64, usize)> = None;
            indexed.wire_bvh.query_box(body_query, |_, &wire_idx| {
                if let Some(wire) = sch.wires.get(wire_idx) {
                    let dist = point_to_segment_distance(world_pt, wire.a, wire.b);
                    if dist <= body_tol
                        && best_wire
                            .is_none_or(|(_, _, d, bw)| dist < d || (dist == d && wire_idx < bw))
                    {
                        best_wire = Some((wire.a, wire.b, dist, wire_idx));
                    }
                }
            });
            if let Some((a, b, _, _)) = best_wire {
                let projected = project_onto_wire(
                    a,
                    b,
                    world_pt,
                    body_tol,
                    snap_to_grid,
                    grid_spacing,
                    active_start,
                );
                return (projected, SnapKind::WireBody);
            }
        }
    }

    if snap_to_grid {
        return (snap_world_if(world_pt, true, grid_spacing), SnapKind::Grid);
    }

    if let Some(start) = active_start {
        let align_tol = 6.0 / z;
        let dx = (world_pt.x - start.x).abs();
        let dy = (world_pt.y - start.y).abs();
        if dx <= align_tol && dx <= dy {
            return (Point::new(start.x, world_pt.y), SnapKind::Free);
        }
        if dy <= align_tol {
            return (Point::new(world_pt.x, start.y), SnapKind::Free);
        }
    }

    (world_pt, SnapKind::Free)
}

fn project_onto_wire(
    a: Point,
    b: Point,
    world_pt: Point,
    body_tol: f64,
    snap_to_grid: bool,
    grid_spacing: f64,
    active_start: Option<Point>,
) -> Point {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    if dy.abs() <= 1e-6 && dx.abs() > 1e-6 {
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let x = if let Some(start) = active_start
            && start.x >= min_x - 1e-6
            && start.x <= max_x + 1e-6
            && (world_pt.x - start.x).abs() <= body_tol
        {
            start.x
        } else if snap_to_grid {
            snap_world_if(world_pt, true, grid_spacing)
                .x
                .clamp(min_x, max_x)
        } else {
            world_pt.x.clamp(min_x, max_x)
        };
        return Point::new(x, a.y);
    }
    if dx.abs() <= 1e-6 && dy.abs() > 1e-6 {
        let min_y = a.y.min(b.y);
        let max_y = a.y.max(b.y);
        let y = if let Some(start) = active_start
            && start.y >= min_y - 1e-6
            && start.y <= max_y + 1e-6
            && (world_pt.y - start.y).abs() <= body_tol
        {
            start.y
        } else if snap_to_grid {
            snap_world_if(world_pt, true, grid_spacing)
                .y
                .clamp(min_y, max_y)
        } else {
            world_pt.y.clamp(min_y, max_y)
        };
        return Point::new(a.x, y);
    }

    let len_sq = dx * dx + dy * dy;
    if len_sq <= f64::EPSILON {
        return a;
    }
    let t = (((world_pt.x - a.x) * dx + (world_pt.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    Point::new(a.x + t * dx, a.y + t * dy)
}

/// Hit-test a world-space click against instances/wires (in a schematic) or pins (in a symbol).
///
/// Uses a 4-tier priority order in schematics so short wires abutting component pins are easy
/// to select without stealing interior component clicks:
/// 1. Wire within tight tolerance (`7/12 * tol`) and outside any unpadded instance body
/// 2. Instance containing the point inside its unpadded symbol body; where several do, the smallest,
///    so a net label drawn over a block can be picked
/// 3. Wire within standard tolerance (`10/12 * tol`)
/// 4. Instance within a small padded halo (`0.5 * tol`)
#[must_use]
pub fn hit_test_document(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    world_pt: Point,
    tolerance_world: f64,
) -> HitTarget {
    match doc {
        Document::Schematic(sch) => {
            let wire_tight = tolerance_world * (7.0 / 12.0);
            let wire_loose = tolerance_world * (10.0 / 12.0);
            let inst_pad = tolerance_world * 0.5;

            let best_wire = sch
                .wires
                .iter()
                .enumerate()
                .filter_map(|(idx, wire)| {
                    let dist = point_to_segment_distance(world_pt, wire.a, wire.b);
                    (dist <= wire_loose).then_some((idx, dist))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));

            let inst_box = |inst: &Instance| {
                inst.embedded_symbol
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&inst.symbol))
                    .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
                    .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
                    .or_else(|| BoundingBox::from_point(inst.pos).map(|b| b.pad(8.0)))
            };

            let strict_inst = sch
                .instances
                .iter()
                .enumerate()
                .filter_map(|(idx, inst)| {
                    let body = inst_box(inst).filter(|b| b.contains(world_pt))?;
                    Some((idx, box_area(&body)))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(idx, _)| idx);

            if let Some((wire_idx, dist)) = best_wire
                && dist <= wire_tight
                && strict_inst.is_none()
            {
                return HitTarget::Wire(wire_idx);
            }
            if let Some(inst_idx) = strict_inst {
                return HitTarget::Instance(inst_idx);
            }
            if let Some((wire_idx, _)) = best_wire {
                return HitTarget::Wire(wire_idx);
            }
            for (idx, inst) in sch.instances.iter().enumerate() {
                if inst_box(inst).is_some_and(|b| b.pad(inst_pad).contains(world_pt)) {
                    return HitTarget::Instance(idx);
                }
            }
            hit_test_graphics(&sch.graphics, world_pt, tolerance_world)
        }
        Document::Symbol(sym) => {
            for (idx, pin) in sym.pins.iter().enumerate() {
                if HasBounds::bounds(pin).is_some_and(|b| b.pad(tolerance_world).contains(world_pt))
                {
                    return HitTarget::Pin(idx);
                }
            }
            hit_test_graphics(&sym.graphics, world_pt, tolerance_world)
        }
    }
}

/// Interactive canvas hit-test aware of movable component labels (`HitTarget::InstanceLabel`).
///
/// Prioritizes wires & component bodies (`hit_test_indexed`) so dragging a component never
/// accidentally grabs its label, except when clicking directly on an already-selected
/// component's label (outside pins) or on a label protruding outside the component body.
#[must_use]
pub fn hit_test_canvas(
    indexed: &IndexedScene,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    world_pt: Point,
    tolerance_world: f64,
    selected_instances: &BTreeSet<usize>,
) -> HitTarget {
    if let Document::Schematic(sch) = doc {
        let label_pad = (tolerance_world * 0.6).max(4.0);
        // If an instance is already selected, clicking directly on one of its protruding/non-pin
        // labels allows easy grabbing even near its body halo.
        for &inst_idx in selected_instances {
            if let Some((ti, _)) = hit_label_on_instance(
                sch,
                inst_idx,
                resolver,
                world_pt,
                label_pad,
                indexed.text_scale,
            ) {
                return HitTarget::InstanceLabel(inst_idx, ti);
            }
        }
    }

    let base = hit_test_indexed(indexed, doc, resolver, world_pt, tolerance_world);
    if let Document::Schematic(sch) = doc
        && matches!(base, HitTarget::None)
    {
        let label_pad = (tolerance_world * 0.7).max(5.0);
        if let Some(query) = BoundingBox::from_point(world_pt).map(|b| b.pad(label_pad + 120.0)) {
            let mut candidate: Option<(usize, usize)> = None;
            indexed.entity_bvh.query_box(query, |_, entity| {
                if let IndexedEntity::Instance(inst_idx) = *entity
                    && let Some((ti, _)) = hit_label_on_instance(
                        sch,
                        inst_idx,
                        resolver,
                        world_pt,
                        label_pad,
                        indexed.text_scale,
                    )
                    && candidate.is_none_or(|(bi, _)| inst_idx < bi)
                {
                    candidate = Some((inst_idx, ti));
                }
            });
            if let Some((inst_idx, ti)) = candidate {
                return HitTarget::InstanceLabel(inst_idx, ti);
            }
        }
    }
    base
}

fn hit_label_on_instance(
    sch: &lunarschem_core::Schematic,
    inst_idx: usize,
    resolver: &dyn SymbolResolver,
    world_pt: Point,
    pad: f64,
    text_scale: f64,
) -> Option<(usize, BoundingBox)> {
    let inst = sch.instances.get(inst_idx)?;
    let sym = lunarschem_core::resolve_instance_symbol(inst, resolver)?;
    let has_body_geometry = !sym.graphics.lines.is_empty()
        || !sym.graphics.rects.is_empty()
        || !sym.graphics.arcs.is_empty()
        || !sym.graphics.polygons.is_empty()
        || sym.pins.len() > 1;
    if !has_body_geometry {
        return None;
    }
    for lb in instance_label_boxes(inst, sym, None, "", text_scale) {
        if lb.bounds.pad(pad).contains(world_pt) {
            return Some((lb.text_idx, lb.bounds));
        }
    }
    None
}

fn box_area(b: &BoundingBox) -> f64 {
    (b.max.x - b.min.x) * (b.max.y - b.min.y)
}

/// BVH-accelerated equivalent of [`hit_test_document`] using [`IndexedScene::entity_bvh`].
#[must_use]
pub fn hit_test_indexed(
    indexed: &IndexedScene,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    world_pt: Point,
    tolerance_world: f64,
) -> HitTarget {
    let query_pad = tolerance_world.max(8.0);
    let Some(query) = BoundingBox::from_point(world_pt).map(|b| b.pad(query_pad)) else {
        return HitTarget::None;
    };

    match doc {
        Document::Schematic(sch) => {
            let wire_tight = tolerance_world * (7.0 / 12.0);
            let wire_loose = tolerance_world * (10.0 / 12.0);
            let inst_pad = tolerance_world * 0.5;
            let text_pad = query_pad;

            let mut best_wire: Option<(usize, f64)> = None;
            let mut strict_inst: Option<(usize, f64)> = None;
            let mut padded_inst: Option<usize> = None;
            let mut best_text: Option<usize> = None;
            let mut best_line: Option<usize> = None;
            let mut best_arc: Option<usize> = None;
            let mut best_polygon: Option<usize> = None;
            let mut best_rect: Option<usize> = None;

            indexed
                .entity_bvh
                .query_box(query, |_, entity| match *entity {
                    IndexedEntity::Wire(idx) => {
                        if let Some(wire) = sch.wires.get(idx) {
                            let dist = point_to_segment_distance(world_pt, wire.a, wire.b);
                            if dist <= wire_loose
                                && best_wire
                                    .is_none_or(|(bi, bd)| dist < bd || (dist == bd && idx < bi))
                            {
                                best_wire = Some((idx, dist));
                            }
                        }
                    }
                    IndexedEntity::Instance(idx) => {
                        if let Some(inst) = sch.instances.get(idx)
                            && let Some(b) = instance_world_bounds(inst, resolver)
                        {
                            let area = box_area(&b);
                            if b.contains(world_pt)
                                && strict_inst.is_none_or(|(bi, best)| (area, idx) < (best, bi))
                            {
                                strict_inst = Some((idx, area));
                            }
                            if b.pad(inst_pad).contains(world_pt)
                                && padded_inst.is_none_or(|bi| idx < bi)
                            {
                                padded_inst = Some(idx);
                            }
                        }
                    }
                    IndexedEntity::Text(idx) => {
                        if let Some(text) = sch.graphics.texts.get(idx)
                            && HasBounds::bounds(text)
                                .is_some_and(|b| b.pad(text_pad).contains(world_pt))
                            && best_text.is_none_or(|bi| idx < bi)
                        {
                            best_text = Some(idx);
                        }
                    }
                    IndexedEntity::Line(idx) => {
                        if let Some(line) = sch.graphics.lines.get(idx)
                            && point_to_segment_distance(world_pt, line.a, line.b)
                                <= tolerance_world
                            && best_line.is_none_or(|bi| idx < bi)
                        {
                            best_line = Some(idx);
                        }
                    }
                    IndexedEntity::Arc(idx) => {
                        if let Some(arc) = sch.graphics.arcs.get(idx)
                            && hit_test_arc(arc, world_pt, tolerance_world)
                            && best_arc.is_none_or(|bi| idx < bi)
                        {
                            best_arc = Some(idx);
                        }
                    }
                    IndexedEntity::Polygon(idx) => {
                        if let Some(poly) = sch.graphics.polygons.get(idx)
                            && hit_test_polygon(poly, world_pt, tolerance_world)
                            && best_polygon.is_none_or(|bi| idx < bi)
                        {
                            best_polygon = Some(idx);
                        }
                    }
                    IndexedEntity::Rect(idx) => {
                        if let Some(rect) = sch.graphics.rects.get(idx)
                            && hit_test_rect(rect, world_pt, tolerance_world)
                            && best_rect.is_none_or(|bi| idx < bi)
                        {
                            best_rect = Some(idx);
                        }
                    }
                    IndexedEntity::Pin(_) => {}
                });

            if let Some((wire_idx, dist)) = best_wire
                && dist <= wire_tight
                && strict_inst.is_none()
            {
                return HitTarget::Wire(wire_idx);
            }
            if let Some((inst_idx, _)) = strict_inst {
                return HitTarget::Instance(inst_idx);
            }
            if let Some((wire_idx, _)) = best_wire {
                return HitTarget::Wire(wire_idx);
            }
            if let Some(inst_idx) = padded_inst {
                return HitTarget::Instance(inst_idx);
            }
            first_graphic_hit(best_text, best_line, best_arc, best_polygon, best_rect)
        }
        Document::Symbol(sym) => {
            let text_pad = query_pad;
            let mut best_pin: Option<usize> = None;
            let mut best_text: Option<usize> = None;
            let mut best_line: Option<usize> = None;
            let mut best_arc: Option<usize> = None;
            let mut best_polygon: Option<usize> = None;
            let mut best_rect: Option<usize> = None;

            indexed
                .entity_bvh
                .query_box(query, |_, entity| match *entity {
                    IndexedEntity::Pin(idx) => {
                        if let Some(pin) = sym.pins.get(idx)
                            && HasBounds::bounds(pin)
                                .is_some_and(|b| b.pad(tolerance_world).contains(world_pt))
                            && best_pin.is_none_or(|bi| idx < bi)
                        {
                            best_pin = Some(idx);
                        }
                    }
                    IndexedEntity::Text(idx) => {
                        if let Some(text) = sym.graphics.texts.get(idx)
                            && HasBounds::bounds(text)
                                .is_some_and(|b| b.pad(text_pad).contains(world_pt))
                            && best_text.is_none_or(|bi| idx < bi)
                        {
                            best_text = Some(idx);
                        }
                    }
                    IndexedEntity::Line(idx) => {
                        if let Some(line) = sym.graphics.lines.get(idx)
                            && point_to_segment_distance(world_pt, line.a, line.b)
                                <= tolerance_world
                            && best_line.is_none_or(|bi| idx < bi)
                        {
                            best_line = Some(idx);
                        }
                    }
                    IndexedEntity::Arc(idx) => {
                        if let Some(arc) = sym.graphics.arcs.get(idx)
                            && hit_test_arc(arc, world_pt, tolerance_world)
                            && best_arc.is_none_or(|bi| idx < bi)
                        {
                            best_arc = Some(idx);
                        }
                    }
                    IndexedEntity::Polygon(idx) => {
                        if let Some(poly) = sym.graphics.polygons.get(idx)
                            && hit_test_polygon(poly, world_pt, tolerance_world)
                            && best_polygon.is_none_or(|bi| idx < bi)
                        {
                            best_polygon = Some(idx);
                        }
                    }
                    IndexedEntity::Rect(idx) => {
                        if let Some(rect) = sym.graphics.rects.get(idx)
                            && hit_test_rect(rect, world_pt, tolerance_world)
                            && best_rect.is_none_or(|bi| idx < bi)
                        {
                            best_rect = Some(idx);
                        }
                    }
                    IndexedEntity::Instance(_) | IndexedEntity::Wire(_) => {}
                });

            if let Some(pin_idx) = best_pin {
                return HitTarget::Pin(pin_idx);
            }
            first_graphic_hit(best_text, best_line, best_arc, best_polygon, best_rect)
        }
    }
}

const fn first_graphic_hit(
    text: Option<usize>,
    line: Option<usize>,
    arc: Option<usize>,
    polygon: Option<usize>,
    rect: Option<usize>,
) -> HitTarget {
    if let Some(i) = text {
        return HitTarget::Text(i);
    }
    if let Some(i) = line {
        return HitTarget::Line(i);
    }
    if let Some(i) = arc {
        return HitTarget::Arc(i);
    }
    if let Some(i) = polygon {
        return HitTarget::Polygon(i);
    }
    if let Some(i) = rect {
        return HitTarget::Rect(i);
    }
    HitTarget::None
}

fn hit_test_arc(arc: &lunarschem_core::Arc, world_pt: Point, tol: f64) -> bool {
    let dist = (world_pt.x - arc.center.x).hypot(world_pt.y - arc.center.y);
    (dist - arc.radius).abs() <= tol && angle_in_arc(world_pt, arc)
}

fn hit_test_polygon(poly: &lunarschem_core::Polygon, world_pt: Point, tol: f64) -> bool {
    let edge_hit = poly
        .points
        .windows(2)
        .any(|seg| point_to_segment_distance(world_pt, seg[0], seg[1]) <= tol);
    if edge_hit {
        return true;
    }
    poly.props.get("fill").is_some_and(|v| v == "true")
        && HasBounds::bounds(poly).is_some_and(|b| b.contains(world_pt))
}

fn hit_test_rect(rect: &lunarschem_core::Rect, world_pt: Point, tol: f64) -> bool {
    if let Some(b) = BoundingBox::from_points(rect.a, rect.b)
        && b.pad(tol).contains(world_pt)
    {
        let on_edge = (world_pt.x - b.min.x).abs() <= tol
            || (world_pt.x - b.max.x).abs() <= tol
            || (world_pt.y - b.min.y).abs() <= tol
            || (world_pt.y - b.max.y).abs() <= tol;
        return on_edge || b.contains(world_pt);
    }
    false
}

fn hit_test_graphics(graphics: &Graphics, world_pt: Point, tol: f64) -> HitTarget {
    let text_pad = tol.max(8.0);
    for (idx, text) in graphics.texts.iter().enumerate() {
        if HasBounds::bounds(text).is_some_and(|b| b.pad(text_pad).contains(world_pt)) {
            return HitTarget::Text(idx);
        }
    }
    for (idx, line) in graphics.lines.iter().enumerate() {
        if point_to_segment_distance(world_pt, line.a, line.b) <= tol {
            return HitTarget::Line(idx);
        }
    }
    for (idx, arc) in graphics.arcs.iter().enumerate() {
        if hit_test_arc(arc, world_pt, tol) {
            return HitTarget::Arc(idx);
        }
    }
    for (idx, poly) in graphics.polygons.iter().enumerate() {
        if hit_test_polygon(poly, world_pt, tol) {
            return HitTarget::Polygon(idx);
        }
    }
    for (idx, rect) in graphics.rects.iter().enumerate() {
        if hit_test_rect(rect, world_pt, tol) {
            return HitTarget::Rect(idx);
        }
    }
    HitTarget::None
}

fn angle_in_arc(pt: Point, arc: &lunarschem_core::Arc) -> bool {
    if arc.arc_angle.abs() >= 360.0 {
        return true;
    }
    let dx = pt.x - arc.center.x;
    let dy = -(pt.y - arc.center.y);
    if dx.hypot(dy) <= 1e-6 {
        return false;
    }
    let angle = dy.atan2(dx).to_degrees().rem_euclid(360.0);
    let (start, sweep) = if arc.arc_angle < 0.0 {
        (arc.start_angle + arc.arc_angle, -arc.arc_angle)
    } else {
        (arc.start_angle, arc.arc_angle)
    };
    let s = start.rem_euclid(360.0);
    let rel = (angle - s).rem_euclid(360.0);
    rel <= sweep + 8.0 || (360.0 - rel) <= 8.0
}

#[cfg(test)]
mod tests;
