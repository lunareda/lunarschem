// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometric hit-testing and magnetic wire snapping (`Pin`,
//! `WireEndpoint`, `WireBody`, `Grid`, and orthogonal alignment assist).

use ferroschem_core::{Document, Graphics, Instance, Point, transform_symbol_point};
use ferroschem_render::{BoundingBox, HasBounds, SymbolResolver, symbol_body_bounds};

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
pub(crate) fn resolve_wire_snap(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    world_pt: Point,
    zoom: f64,
    snap_to_grid: bool,
    grid_spacing: f64,
    active_start: Option<Point>,
) -> (Point, SnapKind) {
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
        let dist = (world_pt.x - arc.center.x).hypot(world_pt.y - arc.center.y);
        if (dist - arc.radius).abs() <= tol && angle_in_arc(world_pt, arc) {
            return HitTarget::Arc(idx);
        }
    }
    for (idx, poly) in graphics.polygons.iter().enumerate() {
        let edge_hit = poly
            .points
            .windows(2)
            .any(|seg| point_to_segment_distance(world_pt, seg[0], seg[1]) <= tol);
        if edge_hit {
            return HitTarget::Polygon(idx);
        }
        if poly.props.get("fill").is_some_and(|v| v == "true")
            && HasBounds::bounds(poly).is_some_and(|b| b.contains(world_pt))
        {
            return HitTarget::Polygon(idx);
        }
    }
    for (idx, rect) in graphics.rects.iter().enumerate() {
        if let Some(b) = BoundingBox::from_points(rect.a, rect.b)
            && b.pad(tol).contains(world_pt)
        {
            let on_edge = (world_pt.x - b.min.x).abs() <= tol
                || (world_pt.x - b.max.x).abs() <= tol
                || (world_pt.y - b.min.y).abs() <= tol
                || (world_pt.y - b.max.y).abs() <= tol;
            if on_edge || b.contains(world_pt) {
                return HitTarget::Rect(idx);
            }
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
}
