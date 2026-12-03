// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive canvas overlays: hover/selection highlights, directional marquee boxes,
//! full-viewport wire crosshairs/snap cursors/junction dots, and tool ghost previews.

use std::collections::BTreeMap;

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use ferroschem_core::{Document, Point, Rotation, Schematic, Symbol};
use ferroschem_engine::SelectionSet;
use ferroschem_render::{
    BoundingBox, Camera2d, HasBounds, SymbolResolver, symbol_body_bounds, transform_symbol_point,
};

use crate::canvas_paint::{paint_dashed_or_solid_segment, to_pos2};
use crate::canvas_snap::{HitTarget, SnapKind, point_to_segment_distance};
use crate::types::{OpBadge, PlaceToolState, UiConnectivityCache, WireElbowMode};

pub(crate) fn paint_selection_highlights(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
    camera: &Camera2d,
) {
    let highlight = Color32::from_rgb(0x38, 0xbd, 0xf8);
    let paint_box = |wb: BoundingBox| {
        let Some(sb) = camera.world_to_screen_bounds(&wb) else {
            return;
        };
        let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max)).expand(4.0);
        painter.rect(
            rect,
            CornerRadius::same(4),
            highlight.linear_multiply(0.14),
            Stroke::new(1.5_f32, highlight),
            StrokeKind::Outside,
        );
    };

    match doc {
        Document::Schematic(sch) => {
            for &idx in &selection.instances {
                if let Some(inst) = sch.instances.get(idx) {
                    let sym = inst
                        .embedded_symbol
                        .as_ref()
                        .or_else(|| resolver.resolve_symbol(&inst.symbol));
                    if let Some(wb) = sym
                        .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
                        .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
                        .or_else(|| BoundingBox::from_point(inst.pos).map(|b| b.pad(10.0)))
                    {
                        paint_box(wb);
                    }
                }
            }
            for &idx in &selection.wires {
                if let Some(wb) = sch
                    .wires
                    .get(idx)
                    .and_then(|w| w.bounds().map(|b| b.pad(4.0)))
                {
                    paint_box(wb);
                }
            }
        }
        Document::Symbol(sym) => {
            for &idx in &selection.pins {
                if let Some(wb) = sym
                    .pins
                    .get(idx)
                    .and_then(|p| HasBounds::bounds(p).map(|b| b.pad(4.0)))
                {
                    paint_box(wb);
                }
            }
        }
    }
}

pub(crate) fn paint_hover_highlight(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    target: HitTarget,
    camera: &Camera2d,
) {
    let hover = Color32::from_rgb(0x93, 0xc5, 0xfd);
    let paint_box = |wb: BoundingBox| {
        let Some(sb) = camera.world_to_screen_bounds(&wb) else {
            return;
        };
        let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max)).expand(3.0);
        painter.rect(
            rect,
            CornerRadius::same(4),
            hover.linear_multiply(0.08),
            Stroke::new(1.0_f32, hover),
            StrokeKind::Outside,
        );
    };

    match (doc, target) {
        (Document::Schematic(sch), HitTarget::Instance(idx)) => {
            if let Some(inst) = sch.instances.get(idx) {
                let sym = inst
                    .embedded_symbol
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&inst.symbol));
                if let Some(wb) = sym
                    .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
                    .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
                    .or_else(|| BoundingBox::from_point(inst.pos).map(|b| b.pad(10.0)))
                {
                    paint_box(wb);
                }
            }
        }
        (Document::Schematic(sch), HitTarget::Wire(idx)) => {
            if let Some(wb) = sch
                .wires
                .get(idx)
                .and_then(|w| w.bounds().map(|b| b.pad(4.0)))
            {
                paint_box(wb);
            }
        }
        (Document::Symbol(sym), HitTarget::Pin(idx)) => {
            if let Some(wb) = sym
                .pins
                .get(idx)
                .and_then(|p| HasBounds::bounds(p).map(|b| b.pad(4.0)))
            {
                paint_box(wb);
            }
        }
        _ => {}
    }
}

pub(crate) fn paint_marquee_preview(
    painter: &egui::Painter,
    camera: &Camera2d,
    anchor_world: Point,
    curr_screen: Pos2,
) {
    let start_screen = to_pos2(camera.world_to_screen(anchor_world));
    let rect = Rect::from_two_pos(start_screen, curr_screen);
    let crossing = curr_screen.x < start_screen.x;
    let color = if crossing {
        Color32::from_rgb(0x34, 0xd3, 0x99)
    } else {
        Color32::from_rgb(0x38, 0xbd, 0xf8)
    };
    painter.rect_filled(rect, CornerRadius::ZERO, color.linear_multiply(0.12));
    if crossing {
        let stroke = Stroke::new(1.2_f32, color);
        for [a, b] in [
            [rect.left_top(), rect.right_top()],
            [rect.right_top(), rect.right_bottom()],
            [rect.right_bottom(), rect.left_bottom()],
            [rect.left_bottom(), rect.left_top()],
        ] {
            paint_dashed_or_solid_segment(painter, a, b, stroke, Some(6.0), 1.0);
        }
    } else {
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.2_f32, color),
            StrokeKind::Inside,
        );
    }
}

pub(crate) fn paint_wire_crosshairs(
    painter: &egui::Painter,
    canvas_rect: Rect,
    camera: &Camera2d,
    world_pt: Point,
    color: Color32,
) {
    let sc = to_pos2(camera.world_to_screen(world_pt));
    let stroke = Stroke::new(1.0_f32, color.linear_multiply(0.28));
    if canvas_rect.y_range().contains(sc.y) {
        painter.line_segment(
            [
                Pos2::new(canvas_rect.left(), sc.y),
                Pos2::new(canvas_rect.right(), sc.y),
            ],
            stroke,
        );
    }
    if canvas_rect.x_range().contains(sc.x) {
        painter.line_segment(
            [
                Pos2::new(sc.x, canvas_rect.top()),
                Pos2::new(sc.x, canvas_rect.bottom()),
            ],
            stroke,
        );
    }
}

pub(crate) fn paint_snap_cursor(
    painter: &egui::Painter,
    camera: &Camera2d,
    world_pt: Point,
    kind: SnapKind,
    color: Color32,
) {
    let sc = to_pos2(camera.world_to_screen(world_pt));
    match kind {
        SnapKind::Pin => {
            let pin_color = Color32::from_rgb(0x34, 0xd3, 0x99);
            painter.circle_stroke(sc, 6.0, Stroke::new(1.8_f32, pin_color));
            let inner = Rect::from_center_size(sc, egui::Vec2::splat(6.5));
            painter.rect_stroke(
                inner,
                CornerRadius::ZERO,
                Stroke::new(1.2_f32, pin_color),
                StrokeKind::Middle,
            );
        }
        SnapKind::WireEndpoint | SnapKind::WireBody => {
            let junc_color = Color32::from_rgb(0xfb, 0xbf, 0x24);
            painter.circle_filled(sc, 4.0, junc_color);
            painter.circle_stroke(sc, 7.0, Stroke::new(1.5_f32, junc_color));
        }
        SnapKind::Grid | SnapKind::Free => {
            let stroke = Stroke::new(1.2_f32, color);
            painter.circle_stroke(sc, 4.5, stroke);
            painter.line_segment(
                [Pos2::new(sc.x - 7.0, sc.y), Pos2::new(sc.x + 7.0, sc.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(sc.x, sc.y - 7.0), Pos2::new(sc.x, sc.y + 7.0)],
                stroke,
            );
        }
    }
}

pub(crate) fn paint_wire_junctions(
    painter: &egui::Painter,
    doc: &Document,
    camera: &Camera2d,
    color: Color32,
) {
    let Document::Schematic(sch) = doc else {
        return;
    };
    if sch.wires.len() < 2 {
        return;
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

    let radius = (2.8 * camera.zoom.sqrt()).clamp(2.5, 5.5) as f32;
    for &(pt, count) in counts.values() {
        let mut is_junction = count >= 3;
        if !is_junction {
            for wire in &sch.wires {
                let da = (pt.x - wire.a.x).hypot(pt.y - wire.a.y);
                let db = (pt.x - wire.b.x).hypot(pt.y - wire.b.y);
                if da > 1e-4 && db > 1e-4 && point_to_segment_distance(pt, wire.a, wire.b) <= 1e-4 {
                    is_junction = true;
                    break;
                }
            }
        }
        if is_junction {
            let sc = to_pos2(camera.world_to_screen(pt));
            painter.circle_filled(sc, radius, color);
        }
    }
}

pub(crate) fn paint_wire_preview(
    painter: &egui::Painter,
    camera: &Camera2d,
    start: Point,
    end: Point,
    elbow: WireElbowMode,
    color: Color32,
) {
    let stroke = Stroke::new(2.0_f32, color);
    let sa = to_pos2(camera.world_to_screen(start));
    let sb = to_pos2(camera.world_to_screen(end));
    if (start.x - end.x).abs() <= 1e-6 || (start.y - end.y).abs() <= 1e-6 {
        painter.line_segment([sa, sb], stroke);
    } else {
        let elbow_world = match elbow {
            WireElbowMode::HorizontalFirst => Point::new(end.x, start.y),
            WireElbowMode::VerticalFirst => Point::new(start.x, end.y),
        };
        let se = to_pos2(camera.world_to_screen(elbow_world));
        painter.line_segment([sa, se], stroke);
        painter.line_segment([se, sb], stroke);
        painter.circle_filled(se, 3.0, color);
    }
    painter.circle_filled(sa, 3.5, color);
    painter.circle_filled(sb, 3.5, color);
}

fn pin_touches_target(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    wp: Point,
    ignore_selection: Option<&SelectionSet>,
) -> bool {
    for (idx, wire) in sch.wires.iter().enumerate() {
        if ignore_selection.is_some_and(|s| s.wires.contains(&idx)) {
            continue;
        }
        if point_to_segment_distance(wp, wire.a, wire.b) <= 1e-3 {
            return true;
        }
    }
    for (idx, inst) in sch.instances.iter().enumerate() {
        if ignore_selection.is_some_and(|s| s.instances.contains(&idx)) {
            continue;
        }
        let Some(sym) = inst
            .embedded_symbol
            .as_ref()
            .or_else(|| resolver.resolve_symbol(&inst.symbol))
        else {
            continue;
        };
        for pin in &sym.pins {
            let other = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
            if (wp.x - other.x).hypot(wp.y - other.y) <= 1e-3 {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn paint_symbol_ghost(
    painter: &egui::Painter,
    camera: &Camera2d,
    sym: &Symbol,
    pos: Point,
    rot: Rotation,
    flip: bool,
    color: Color32,
    sch_ctx: Option<(&Schematic, &dyn SymbolResolver, Option<&SelectionSet>)>,
) {
    let body_stroke = Stroke::new(1.6_f32, color.linear_multiply(0.95));
    let pin_col = Color32::from_rgb(0xf4, 0x72, 0xb6);
    let contact_col = Color32::from_rgb(0x34, 0xd3, 0x99);

    for line in &sym.graphics.lines {
        let wa = transform_symbol_point(line.a, pos, rot, flip);
        let wb = transform_symbol_point(line.b, pos, rot, flip);
        painter.line_segment(
            [
                to_pos2(camera.world_to_screen(wa)),
                to_pos2(camera.world_to_screen(wb)),
            ],
            body_stroke,
        );
    }
    for rect_prim in &sym.graphics.rects {
        let wa = transform_symbol_point(rect_prim.a, pos, rot, flip);
        let wb = transform_symbol_point(rect_prim.b, pos, rot, flip);
        let sr = Rect::from_two_pos(
            to_pos2(camera.world_to_screen(wa)),
            to_pos2(camera.world_to_screen(wb)),
        );
        painter.rect_stroke(sr, CornerRadius::ZERO, body_stroke, StrokeKind::Middle);
    }
    for poly in &sym.graphics.polygons {
        if poly.points.len() >= 2 {
            let pts: Vec<Pos2> = poly
                .points
                .iter()
                .map(|&p| {
                    let wp = transform_symbol_point(p, pos, rot, flip);
                    to_pos2(camera.world_to_screen(wp))
                })
                .collect();
            painter.add(Shape::line(pts, body_stroke));
        }
    }
    for arc in &sym.graphics.arcs {
        let steps = 24usize;
        let start = arc.start_angle.to_radians();
        let sweep = arc.arc_angle.to_radians();
        let pts: Vec<Pos2> = (0..=steps)
            .map(|k| {
                let ang = start + sweep * (k as f64 / steps as f64);
                let local = Point::new(
                    arc.center.x + arc.radius * ang.cos(),
                    arc.center.y - arc.radius * ang.sin(),
                );
                let wp = transform_symbol_point(local, pos, rot, flip);
                to_pos2(camera.world_to_screen(wp))
            })
            .collect();
        painter.add(Shape::line(pts, body_stroke));
    }

    for pin in &sym.pins {
        let wp = transform_symbol_point(pin.pos, pos, rot, flip);
        let sp = to_pos2(camera.world_to_screen(wp));
        let touching =
            sch_ctx.is_some_and(|(sch, resolver, sel)| pin_touches_target(sch, resolver, wp, sel));
        if touching {
            painter.circle_filled(sp, 3.5, contact_col);
            painter.circle_stroke(sp, 6.5, Stroke::new(1.6_f32, contact_col));
        } else {
            let side = (pin.size.x.max(pin.size.y) * camera.zoom).clamp(5.0, 12.0) as f32;
            let pin_rect = Rect::from_center_size(sp, egui::Vec2::splat(side));
            painter.rect(
                pin_rect,
                CornerRadius::ZERO,
                pin_col.linear_multiply(0.35),
                Stroke::new(1.5_f32, pin_col),
                StrokeKind::Middle,
            );
        }
    }
}

pub(crate) fn paint_place_ghost(
    painter: &egui::Painter,
    doc: &Document,
    camera: &Camera2d,
    resolver: &dyn SymbolResolver,
    state: &PlaceToolState,
    pos: Point,
    color: Color32,
) {
    if state.symbol.is_empty() {
        return;
    }
    let ghost_col = color.linear_multiply(0.85);
    let outline_stroke = Stroke::new(1.0_f32, ghost_col.linear_multiply(0.75));
    let sch_ctx = doc.as_schematic().map(|sch| (sch, resolver, None));

    if let Some(sym) = resolver.resolve_symbol(&state.symbol) {
        paint_symbol_ghost(
            painter, camera, sym, pos, state.rot, state.flip, ghost_col, sch_ctx,
        );
        if let Some(wb) = symbol_body_bounds(sym)
            .or_else(|| sym.bounds())
            .and_then(|b| b.transform(pos, state.rot, state.flip))
            && let Some(sb) = camera.world_to_screen_bounds(&wb)
        {
            let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max)).expand(2.0);
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                outline_stroke,
                StrokeKind::Outside,
            );
        }
    } else if let Some(wb) = BoundingBox::from_point(pos).map(|b| b.pad(10.0))
        && let Some(sb) = camera.world_to_screen_bounds(&wb)
    {
        let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max));
        painter.rect_stroke(rect, CornerRadius::ZERO, outline_stroke, StrokeKind::Middle);
    }
}

pub(crate) fn paint_drag_move_ghost(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
    camera: &Camera2d,
    delta: Point,
    color: Color32,
) {
    let Some(sch) = doc.as_schematic() else {
        return;
    };
    let wire_stroke = Stroke::new(1.8_f32, color);
    let outline_stroke = Stroke::new(1.0_f32, color.linear_multiply(0.6));
    for &idx in &selection.wires {
        if let Some(w) = sch.wires.get(idx) {
            let sa = to_pos2(camera.world_to_screen(Point::new(w.a.x + delta.x, w.a.y + delta.y)));
            let sb = to_pos2(camera.world_to_screen(Point::new(w.b.x + delta.x, w.b.y + delta.y)));
            paint_dashed_or_solid_segment(painter, sa, sb, wire_stroke, Some(6.0), 1.0);
        }
    }
    let sch_ctx = Some((sch, resolver, Some(selection)));
    for &idx in &selection.instances {
        if let Some(inst) = sch.instances.get(idx) {
            let shifted = Point::new(inst.pos.x + delta.x, inst.pos.y + delta.y);
            let sym = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol));
            if let Some(sym) = sym {
                paint_symbol_ghost(
                    painter, camera, sym, shifted, inst.rot, inst.flip, color, sch_ctx,
                );
            }
            if let Some(wb) = sym
                .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
                .and_then(|b| b.transform(shifted, inst.rot, inst.flip))
                .or_else(|| BoundingBox::from_point(shifted).map(|b| b.pad(10.0)))
                && let Some(sb) = camera.world_to_screen_bounds(&wb)
            {
                let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max)).expand(3.0);
                painter.rect(
                    rect,
                    CornerRadius::same(4),
                    color.linear_multiply(0.06),
                    outline_stroke,
                    StrokeKind::Outside,
                );
            }
        }
    }
}

/// Highlight all wires belonging to `net_name` and paint a probe badge next to the cursor.
pub(crate) fn paint_probed_net_highlight(
    painter: &egui::Painter,
    doc: &Document,
    conn: &UiConnectivityCache,
    net_name: &str,
    cursor_world: Point,
    camera: &Camera2d,
) {
    let probe_col = Color32::from_rgb(0xf5, 0x9e, 0x0b);
    if let Some(sch) = doc.as_schematic() {
        let glow = Stroke::new(4.0_f32, probe_col.linear_multiply(0.45));
        let core = Stroke::new(2.0_f32, probe_col);
        for (wire_idx_str, w_net) in &conn.wire_to_net {
            if w_net == net_name
                && let Ok(idx) = wire_idx_str.parse::<usize>()
                && let Some(wire) = sch.wires.get(idx)
            {
                let sa = to_pos2(camera.world_to_screen(wire.a));
                let sb = to_pos2(camera.world_to_screen(wire.b));
                painter.line_segment([sa, sb], glow);
                painter.line_segment([sa, sb], core);
            }
        }
    }
    let sp = to_pos2(camera.world_to_screen(cursor_world));
    let badge_text = format!("V({net_name})");
    let galley = painter.layout_no_wrap(badge_text, FontId::monospace(11.0), Color32::WHITE);
    let pad = Vec2::new(6.0, 3.0);
    let rect = Rect::from_min_size(
        Pos2::new(sp.x + 12.0, sp.y - 20.0),
        galley.size() + pad * 2.0,
    );
    painter.rect(
        rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(24, 28, 38, 230),
        Stroke::new(1.0_f32, probe_col),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, Color32::from_rgb(0xfb, 0xbf, 0x24));
}

/// Render DC operating-point voltage pill badges on `LayerRole::SimAnnotation`.
pub(crate) fn paint_op_badges(painter: &egui::Painter, camera: &Camera2d, badges: &[OpBadge]) {
    for badge in badges {
        let sp = to_pos2(camera.world_to_screen(badge.world_pos));
        let (bg, border, fg) = if badge.stale {
            (
                Color32::from_rgba_unmultiplied(36, 36, 44, 195),
                Color32::from_rgb(160, 120, 72),
                Color32::from_rgb(200, 180, 140),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(18, 34, 46, 225),
                Color32::from_rgb(56, 189, 248),
                Color32::from_rgb(186, 230, 253),
            )
        };
        let galley = painter.layout_no_wrap(badge.label.clone(), FontId::monospace(10.0), fg);
        let pad = Vec2::new(5.0, 2.0);
        let rect = Rect::from_center_size(sp, galley.size() + pad * 2.0);
        painter.rect(
            rect,
            CornerRadius::same(4),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        painter.galley(
            Pos2::new(rect.left() + pad.x, rect.top() + pad.y),
            galley,
            fg,
        );
    }
}
