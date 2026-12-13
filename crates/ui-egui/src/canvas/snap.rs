// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometric hit-testing and magnetic wire snapping (`Pin`,
//! `WireEndpoint`, `WireBody`, `Grid`, and orthogonal alignment assist).

use ferroschem_core::{Document, Graphics, Instance, Point};
use ferroschem_render::{
    BoundingBox, HasBounds, IndexedEntity, IndexedScene, SymbolResolver, instance_world_bounds,
    symbol_body_bounds,
};

/// Single geometric hit result from clicking on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitTarget {
    #[default]
    None,
    Instance(usize),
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
    use ferroschem_core::transform_symbol_point;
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
                if dist <= pin_tol && best_pin.is_none_or(|(_, d)| dist < d) {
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
                if dist <= ep_tol && best_ep.is_none_or(|(_, d)| dist < d) {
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
/// 2. Instance containing the point inside its unpadded symbol body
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
                .find(|(_, inst)| inst_box(inst).is_some_and(|b| b.contains(world_pt)))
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
            let mut strict_inst: Option<usize> = None;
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
                            if b.contains(world_pt) && strict_inst.is_none_or(|bi| idx < bi) {
                                strict_inst = Some(idx);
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
            if let Some(inst_idx) = strict_inst {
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

fn hit_test_arc(arc: &ferroschem_core::Arc, world_pt: Point, tol: f64) -> bool {
    let dist = (world_pt.x - arc.center.x).hypot(world_pt.y - arc.center.y);
    (dist - arc.radius).abs() <= tol && angle_in_arc(world_pt, arc)
}

fn hit_test_polygon(poly: &ferroschem_core::Polygon, world_pt: Point, tol: f64) -> bool {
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

fn hit_test_rect(rect: &ferroschem_core::Rect, world_pt: Point, tol: f64) -> bool {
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

fn angle_in_arc(pt: Point, arc: &ferroschem_core::Arc) -> bool {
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
mod tests {
    use ferroschem_core::{
        MemoryLibrary, Pin, PinDirection, Properties, Rotation, Schematic, Symbol, Wire,
    };
    use ferroschem_render::EmptyResolver;

    use super::*;

    #[test]
    fn hit_test_selects_instances_and_wires() {
        let mut sch = Schematic::default();
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(100.0, 0.0),
            props: Properties::default(),
        });
        sch.instances.push(Instance {
            symbol: "res.sym".to_owned(),
            pos: Point::new(200.0, 50.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });
        let doc = Document::Schematic(sch);
        assert_eq!(
            hit_test_document(&doc, &EmptyResolver, Point::new(202.0, 51.0), 8.0),
            HitTarget::Instance(0)
        );
        assert_eq!(
            hit_test_document(&doc, &EmptyResolver, Point::new(50.0, 3.0), 8.0),
            HitTarget::Wire(0)
        );
        assert_eq!(
            hit_test_document(&doc, &EmptyResolver, Point::new(500.0, 500.0), 8.0),
            HitTarget::None
        );
    }

    #[test]
    fn hit_test_prioritizes_small_wire_near_component_pin() {
        let mut sch = Schematic::default();
        sch.wires.push(Wire {
            a: Point::new(120.0, -40.0),
            b: Point::new(120.0, -10.0),
            props: Properties::default(),
        });
        sch.instances.push(Instance {
            symbol: "capa.sym".to_owned(),
            pos: Point::new(120.0, 20.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });
        let doc = Document::Schematic(sch);
        assert_eq!(
            hit_test_document(&doc, &EmptyResolver, Point::new(120.0, -25.0), 12.0),
            HitTarget::Wire(0)
        );
        assert_eq!(
            hit_test_document(&doc, &EmptyResolver, Point::new(120.0, 20.0), 12.0),
            HitTarget::Instance(0)
        );
    }

    #[test]
    fn wire_snap_prioritizes_pin_over_coarse_grid_and_projects_t_junctions() {
        let mut lib = MemoryLibrary::new();
        let mut sym = Symbol::default();
        sym.pins.push(Pin {
            name: "P".to_owned(),
            dir: PinDirection::InOut,
            pos: Point::new(30.0, 0.0),
            size: Point::new(5.0, 5.0),
            props: Properties::default(),
        });
        lib.insert_symbol("devices/res.sym", sym);

        let mut sch = Schematic::default();
        sch.instances.push(Instance {
            symbol: "devices/res.sym".to_owned(),
            pos: Point::new(40.0, -40.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(100.0, 0.0),
            props: Properties::default(),
        });
        let doc = Document::Schematic(sch);

        // Magnetic pin snap resolves (70, -40) even when grid spacing is a coarse 20.0.
        assert_eq!(
            resolve_wire_snap(&doc, &lib, Point::new(71.2, -38.9), 1.0, true, 20.0, None),
            (Point::new(70.0, -40.0), SnapKind::Pin)
        );

        // Wire body T-junction snap projects onto horizontal wire cleanly with grid snap on.
        assert_eq!(
            resolve_wire_snap(&doc, &lib, Point::new(37.0, 2.5), 1.0, true, 10.0, None),
            (Point::new(40.0, 0.0), SnapKind::WireBody)
        );

        // Orthogonal assist removes tiny 1px jitter when freehand routing.
        assert_eq!(
            resolve_wire_snap(
                &doc,
                &lib,
                Point::new(201.0, 80.0),
                1.0,
                false,
                10.0,
                Some(Point::new(200.0, -40.0)),
            ),
            (Point::new(200.0, 80.0), SnapKind::Free)
        );
    }

    fn make_snap_test_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.graphics.lines.push(ferroschem_core::Line {
            layer: ferroschem_core::LayerRole::SymbolBody,
            a: Point::new(0.0, -20.0),
            b: Point::new(0.0, 20.0),
            props: Properties::default(),
        });
        sym.graphics.rects.push(ferroschem_core::Rect {
            layer: ferroschem_core::LayerRole::SymbolBody,
            a: Point::new(-8.0, -12.0),
            b: Point::new(8.0, 12.0),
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

    #[test]
    fn indexed_hit_test_and_wire_snap_match_linear_reference_across_grid_and_200_instances() {
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("devices/res.sym", make_snap_test_symbol());

        let mut sch = Schematic::default();
        // Instances (including rotated & flipped)
        sch.instances.push(Instance {
            symbol: "devices/res.sym".to_owned(),
            pos: Point::new(40.0, 40.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });
        sch.instances.push(Instance {
            symbol: "devices/res.sym".to_owned(),
            pos: Point::new(140.0, 40.0),
            rot: Rotation::Deg90,
            flip: true,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });

        // Wires forming a T-junction at (90, 20) and an abutting pin wire at (40, 20)
        sch.wires.push(Wire {
            a: Point::new(40.0, 0.0),
            b: Point::new(40.0, 20.0),
            props: Properties::default(),
        });
        sch.wires.push(Wire {
            a: Point::new(40.0, 0.0),
            b: Point::new(160.0, 0.0),
            props: Properties::default(),
        });
        sch.wires.push(Wire {
            a: Point::new(90.0, 0.0),
            b: Point::new(90.0, 60.0),
            props: Properties::default(),
        });

        // Graphics of every variant: Text, Line, Arc, Polygon, Rect
        sch.graphics.texts.push(ferroschem_core::Text {
            text: "NOTE".to_owned(),
            pos: Point::new(220.0, 20.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.3,
            yscale: 0.3,
            layer: ferroschem_core::LayerRole::Text,
            props: Properties::default(),
        });
        sch.graphics.lines.push(ferroschem_core::Line {
            layer: ferroschem_core::LayerRole::SymbolBody,
            a: Point::new(220.0, 80.0),
            b: Point::new(260.0, 80.0),
            props: Properties::default(),
        });
        sch.graphics.arcs.push(ferroschem_core::Arc {
            layer: ferroschem_core::LayerRole::SymbolBody,
            center: Point::new(240.0, 140.0),
            radius: 20.0,
            start_angle: 0.0,
            arc_angle: 180.0,
            props: Properties::default(),
        });
        sch.graphics.polygons.push(ferroschem_core::Polygon {
            layer: ferroschem_core::LayerRole::SymbolBody,
            points: vec![
                Point::new(300.0, 40.0),
                Point::new(330.0, 40.0),
                Point::new(315.0, 70.0),
            ],
            props: Properties::default(),
        });
        sch.graphics.rects.push(ferroschem_core::Rect {
            layer: ferroschem_core::LayerRole::SymbolBody,
            a: Point::new(300.0, 100.0),
            b: Point::new(340.0, 130.0),
            props: Properties::default(),
        });

        let doc = Document::Schematic(sch.clone());
        let scene = ferroschem_render::Scene2d::from_schematic_with_resolver(
            &sch,
            &ferroschem_render::LayerPalette::default(),
            &ferroschem_render::SceneOptions::default(),
            &lib,
            None,
            "",
        );
        let indexed = IndexedScene::build(scene, &doc, &lib);

        // Dense grid + targeted probes covering instances, pins, wires, T-junctions,
        // every graphic primitive, and empty space.
        let mut probe_points = vec![
            Point::new(40.0, 40.0),   // instance 0 center
            Point::new(40.0, 20.0),   // instance 0 pin P + wire 0 endpoint
            Point::new(40.0, 60.0),   // instance 0 pin M
            Point::new(140.0, 40.0),  // instance 1 center
            Point::new(40.0, 10.0),   // wire 0 body near pin
            Point::new(90.0, 0.0),    // T-junction
            Point::new(90.0, 30.0),   // vertical wire body
            Point::new(222.0, 22.0),  // text
            Point::new(240.0, 81.0),  // line
            Point::new(240.0, 120.0), // arc
            Point::new(315.0, 41.0),  // polygon edge
            Point::new(320.0, 115.0), // rect
            Point::new(500.0, 500.0), // empty space
        ];
        for gx in (0..=360).step_by(20) {
            for gy in (-10..=160).step_by(20) {
                probe_points.push(Point::new(f64::from(gx), f64::from(gy)));
            }
        }

        for pt in &probe_points {
            for tol in [6.0, 10.0, 14.0] {
                let expected_hit = hit_test_document(&doc, &lib, *pt, tol);
                let actual_hit = hit_test_indexed(&indexed, &doc, &lib, *pt, tol);
                assert_eq!(
                    actual_hit, expected_hit,
                    "hit_test mismatch at {pt:?} tol={tol}"
                );
            }
            for (snap_grid, active_start) in [(true, None), (false, Some(Point::new(90.0, -40.0)))]
            {
                let expected_snap =
                    resolve_wire_snap(&doc, &lib, *pt, 1.0, snap_grid, 10.0, active_start);
                let actual_snap = resolve_wire_snap_indexed(
                    &indexed,
                    &doc,
                    *pt,
                    1.0,
                    snap_grid,
                    10.0,
                    active_start,
                );
                assert_eq!(
                    actual_snap, expected_snap,
                    "wire_snap mismatch at {pt:?} snap_grid={snap_grid}"
                );
            }
        }

        // 200-instance + 200-wire schematic parity check.
        let mut large_sch = Schematic::default();
        for i in 0..200usize {
            let x = (i % 20) as f64 * 80.0;
            let y = (i / 20) as f64 * 80.0;
            large_sch.instances.push(Instance {
                symbol: "devices/res.sym".to_owned(),
                pos: Point::new(x, y),
                rot: Rotation::Deg0,
                flip: false,
                props: Properties::default(),
                raw_text: None,
                embedded_symbol: None,
            });
            large_sch.wires.push(Wire {
                a: Point::new(x, y - 40.0),
                b: Point::new(x, y - 20.0),
                props: Properties::default(),
            });
        }
        let large_doc = Document::Schematic(large_sch.clone());
        let large_scene = ferroschem_render::Scene2d::from_schematic_with_resolver(
            &large_sch,
            &ferroschem_render::LayerPalette::default(),
            &ferroschem_render::SceneOptions::default(),
            &lib,
            None,
            "",
        );
        let large_indexed = IndexedScene::build(large_scene, &large_doc, &lib);

        for row in 0..10 {
            for col in 0..10 {
                let cx = f64::from(col * 160);
                let cy = f64::from(row * 80);
                for probe in [
                    Point::new(cx, cy),
                    Point::new(cx, cy - 20.0),
                    Point::new(cx, cy - 30.0),
                    Point::new(cx + 35.0, cy + 35.0),
                ] {
                    assert_eq!(
                        hit_test_indexed(&large_indexed, &large_doc, &lib, probe, 10.0),
                        hit_test_document(&large_doc, &lib, probe, 10.0),
                        "200-instance hit_test mismatch at {probe:?}"
                    );
                    assert_eq!(
                        resolve_wire_snap_indexed(
                            &large_indexed,
                            &large_doc,
                            probe,
                            1.0,
                            true,
                            10.0,
                            None
                        ),
                        resolve_wire_snap(&large_doc, &lib, probe, 1.0, true, 10.0, None),
                        "200-instance wire_snap mismatch at {probe:?}"
                    );
                }
            }
        }
    }
}
