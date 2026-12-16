// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive canvas overlays: hover/selection highlights, directional marquee boxes,
//! full-viewport wire crosshairs/snap cursors/junction dots, and tool ghost previews.

use std::collections::BTreeMap;

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use ferroschem_core::{Document, Graphics, Point, Rotation, Schematic, Symbol};
use ferroschem_engine::{SelectionSet, default_selection_pivot, preview_rubberband_wires};
use ferroschem_render::stroke_font::{
    measure_text_height, measure_text_width, readable_text_layout,
};
use ferroschem_render::{
    BoundingBox, Camera2d, HasBounds, IndexedScene, SymbolResolver, Transform2d,
    instance_label_boxes, symbol_body_bounds, transform_symbol_point,
};

use crate::app::types::{DragLabelState, OpBadge, PlaceToolState, UiConnectivityCache};
use crate::canvas::clipboard::{PasteToolState, UiRubberbandMode, d4_to_move_params};
use crate::canvas::paint::{paint_dashed_or_solid_segment, paint_scaled_canvas_text, to_pos2};
use crate::canvas::snap::{HitTarget, SnapKind, point_to_segment_distance};

/// The colour of highlight `index`, cycling through the palette's eight.
#[must_use]
pub(crate) fn highlight_color(colors: &[Color32; 8], index: u8) -> Color32 {
    colors[usize::from(index) % colors.len()]
}

/// Paint multi-net color-coded glow overlays on wires, pins, and label instances.
pub(crate) fn paint_highlighted_nets(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    camera: &Camera2d,
    connectivity: Option<&UiConnectivityCache>,
    (highlighted_nets, selected_net): (&BTreeMap<String, u8>, Option<&str>),
    (selection, highlights): (Color32, &[Color32; 8]),
) {
    let (Some(sch), Some(conn)) = (doc.as_schematic(), connectivity) else {
        return;
    };
    if highlighted_nets.is_empty() && selected_net.is_none() {
        return;
    }

    let paint_net = |net_name: &str, col: Color32, width: f32| {
        let halo = Stroke::new(width + 3.0, col.linear_multiply(0.28));
        let core = Stroke::new(width, col);
        for (wi_str, w_net) in &conn.wire_to_net {
            if w_net == net_name
                && let Ok(wi) = wi_str.parse::<usize>()
                && let Some(w) = sch.wires.get(wi)
            {
                let sa = to_pos2(camera.world_to_screen(w.a));
                let sb = to_pos2(camera.world_to_screen(w.b));
                painter.line_segment([sa, sb], halo);
                painter.line_segment([sa, sb], core);
            }
        }
        for pn in &conn.pin_to_net {
            if pn.net == net_name
                && let Some(inst) = sch.instances.get(pn.instance_index)
                && let Some(sym) = inst
                    .embedded_symbol
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&inst.symbol))
                && let Some(pin) = sym.pins.get(pn.pin_index)
            {
                let wp = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
                let sp = to_pos2(camera.world_to_screen(wp));
                painter.circle_filled(sp, 4.5, col);
                painter.circle_stroke(sp, 7.5, Stroke::new(1.5_f32, col));
            }
        }
        for port in &conn.ports {
            if port.net == net_name
                && let Some(inst) = sch.instances.get(port.instance_index)
            {
                let sp = to_pos2(camera.world_to_screen(inst.pos));
                painter.circle_stroke(sp, 8.0, Stroke::new(1.8_f32, col));
            }
        }
    };

    if let Some(sel) = selected_net
        && !highlighted_nets.contains_key(sel)
    {
        paint_net(sel, selection, 2.5);
    }
    for (net_name, &color_idx) in highlighted_nets {
        paint_net(net_name, highlight_color(highlights, color_idx), 3.2);
    }
}

pub(crate) fn paint_selection_highlights(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
    camera: &Camera2d,
    highlight: Color32,
) {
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

    let doc_graphics = match doc {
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
            &sch.graphics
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
            &sym.graphics
        }
    };

    paint_graphic_boxes(doc_graphics, selection, &paint_box);
}

fn paint_graphic_boxes(
    graphics: &Graphics,
    selection: &SelectionSet,
    paint_box: &dyn Fn(BoundingBox),
) {
    for &idx in &selection.lines {
        if let Some(wb) = graphics
            .lines
            .get(idx)
            .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
        {
            paint_box(wb);
        }
    }
    for &idx in &selection.rects {
        if let Some(wb) = graphics
            .rects
            .get(idx)
            .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
        {
            paint_box(wb);
        }
    }
    for &idx in &selection.arcs {
        if let Some(wb) = graphics
            .arcs
            .get(idx)
            .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
        {
            paint_box(wb);
        }
    }
    for &idx in &selection.polygons {
        if let Some(wb) = graphics
            .polygons
            .get(idx)
            .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
        {
            paint_box(wb);
        }
    }
    for &idx in &selection.texts {
        if let Some(wb) = graphics
            .texts
            .get(idx)
            .and_then(|item| item.bounds().map(|b| b.pad(6.0)))
        {
            paint_box(wb);
        }
    }
}

/// Highlight a selected component label and draw a subtle leader line to its component origin.
pub(crate) fn paint_selected_label_highlight(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    selected_label: (usize, usize),
    camera: &Camera2d,
    color: Color32,
) {
    let Document::Schematic(sch) = doc else {
        return;
    };
    let Some(inst) = sch.instances.get(selected_label.0) else {
        return;
    };
    let Some(sym) = ferroschem_core::resolve_instance_symbol(inst, resolver) else {
        return;
    };
    let Some(lb) = instance_label_boxes(inst, sym, None, "")
        .into_iter()
        .find(|l| l.text_idx == selected_label.1)
    else {
        return;
    };
    let Some(sb) = camera.world_to_screen_bounds(&lb.bounds) else {
        return;
    };
    let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max)).expand(3.0);
    let orig = to_pos2(camera.world_to_screen(inst.pos));
    paint_dashed_or_solid_segment(
        painter,
        orig,
        rect.center(),
        Stroke::new(1.0_f32, color.linear_multiply(0.55)),
        Some(4.0),
        1.0,
    );
    painter.rect(
        rect,
        CornerRadius::same(3),
        color.linear_multiply(0.14),
        Stroke::new(1.5_f32, color),
        StrokeKind::Outside,
    );
}

/// Draw a live preview ghost + leader line while dragging one component label.
pub(crate) fn paint_drag_label_ghost(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    drag: DragLabelState,
    delta: Point,
    camera: &Camera2d,
    color: Color32,
) {
    let Document::Schematic(sch) = doc else {
        return;
    };
    let Some(inst) = sch.instances.get(drag.instance_idx) else {
        return;
    };
    let Some(sym) = ferroschem_core::resolve_instance_symbol(inst, resolver) else {
        return;
    };
    let Some(lb) = instance_label_boxes(inst, sym, None, "")
        .into_iter()
        .find(|l| l.text_idx == drag.label_index)
    else {
        return;
    };
    let new_anchor = Point::new(lb.anchor.x + delta.x, lb.anchor.y + delta.y);
    let px_size = (lb.font_size * camera.zoom).clamp(4.0, 240.0);
    let w = measure_text_width(&lb.content, lb.font_size);
    let h = measure_text_height(&lb.content, lb.font_size);
    let (display_rot, x_shift, y_shift) = readable_text_layout(lb.rot, lb.flip, w, h);
    let local = |x: f64| {
        let pt = transform_symbol_point(
            Point::new(x + x_shift, y_shift),
            new_anchor,
            display_rot,
            false,
        );
        to_pos2(camera.world_to_screen(pt))
    };
    let anchor = local(0.0);
    let along = local(1.0) - anchor;
    let angle = along.y.atan2(along.x);
    paint_scaled_canvas_text(painter, &lb.content, anchor, angle, px_size as f32, color);

    let shifted_bounds = BoundingBox {
        min: Point::new(lb.bounds.min.x + delta.x, lb.bounds.min.y + delta.y),
        max: Point::new(lb.bounds.max.x + delta.x, lb.bounds.max.y + delta.y),
    };
    if let Some(sb) = camera.world_to_screen_bounds(&shifted_bounds) {
        let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max)).expand(3.0);
        let orig = to_pos2(camera.world_to_screen(inst.pos));
        paint_dashed_or_solid_segment(
            painter,
            orig,
            rect.center(),
            Stroke::new(1.1_f32, color.linear_multiply(0.7)),
            Some(4.0),
            1.0,
        );
        painter.rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.2_f32, color),
            StrokeKind::Outside,
        );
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
        (Document::Schematic(sch), HitTarget::InstanceLabel(idx, lbl_idx)) => {
            if let Some(inst) = sch.instances.get(idx)
                && let Some(sym) = ferroschem_core::resolve_instance_symbol(inst, resolver)
                && let Some(lb) = instance_label_boxes(inst, sym, None, "")
                    .into_iter()
                    .find(|l| l.text_idx == lbl_idx)
            {
                paint_box(lb.bounds);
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
        (doc, HitTarget::Line(idx)) => {
            if let Some(wb) = doc_graphics(doc)
                .lines
                .get(idx)
                .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
            {
                paint_box(wb);
            }
        }
        (doc, HitTarget::Rect(idx)) => {
            if let Some(wb) = doc_graphics(doc)
                .rects
                .get(idx)
                .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
            {
                paint_box(wb);
            }
        }
        (doc, HitTarget::Arc(idx)) => {
            if let Some(wb) = doc_graphics(doc)
                .arcs
                .get(idx)
                .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
            {
                paint_box(wb);
            }
        }
        (doc, HitTarget::Polygon(idx)) => {
            if let Some(wb) = doc_graphics(doc)
                .polygons
                .get(idx)
                .and_then(|item| item.bounds().map(|b| b.pad(4.0)))
            {
                paint_box(wb);
            }
        }
        (doc, HitTarget::Text(idx)) => {
            if let Some(wb) = doc_graphics(doc)
                .texts
                .get(idx)
                .and_then(|item| item.bounds().map(|b| b.pad(6.0)))
            {
                paint_box(wb);
            }
        }
        _ => {}
    }
}

fn doc_graphics(doc: &Document) -> &Graphics {
    match doc {
        Document::Schematic(sch) => &sch.graphics,
        Document::Symbol(sym) => &sym.graphics,
    }
}

pub(crate) fn paint_marquee_preview(
    painter: &egui::Painter,
    camera: &Camera2d,
    anchor_world: Point,
    curr_screen: Pos2,
    window_color: Color32,
) {
    let start_screen = to_pos2(camera.world_to_screen(anchor_world));
    let rect = Rect::from_two_pos(start_screen, curr_screen);
    let crossing = curr_screen.x < start_screen.x;
    let color = if crossing {
        Color32::from_rgb(0x34, 0xd3, 0x99)
    } else {
        window_color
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
    indexed: &IndexedScene,
    visible_world: Option<BoundingBox>,
    camera: &Camera2d,
    color: Color32,
) -> usize {
    if indexed.wire_junctions.is_empty() {
        return 0;
    }

    let radius = (2.8 * camera.zoom.sqrt()).clamp(2.5, 5.5) as f32;
    let mut visible_pts: Vec<Point> = Vec::new();
    let points: &[Point] = if let Some(vis) = visible_world {
        indexed.query_visible_junctions(vis, &mut visible_pts);
        &visible_pts
    } else {
        &indexed.wire_junctions
    };

    for &pt in points {
        let sc = to_pos2(camera.world_to_screen(pt));
        painter.circle_filled(sc, radius, color);
    }
    points.len()
}

pub(crate) fn paint_wire_preview(
    painter: &egui::Painter,
    camera: &Camera2d,
    path: &[Point],
    color: Color32,
) {
    let stroke = Stroke::new(2.0_f32, color);
    let screen: Vec<Pos2> = path
        .iter()
        .map(|&p| to_pos2(camera.world_to_screen(p)))
        .collect();
    for pair in screen.windows(2) {
        painter.line_segment([pair[0], pair[1]], stroke);
    }
    let corners = screen.len().saturating_sub(1);
    for &corner in screen.iter().take(corners).skip(1) {
        painter.circle_filled(corner, 3.0, color);
    }
    if let (Some(&first), Some(&last)) = (screen.first(), screen.last()) {
        painter.circle_filled(first, 3.5, color);
        painter.circle_filled(last, 3.5, color);
    }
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_drag_move_ghost(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
    camera: &Camera2d,
    delta: Point,
    rot: Rotation,
    flip: bool,
    snap_grid: Option<f64>,
    rubberband: UiRubberbandMode,
    color: Color32,
) {
    let wire_stroke = Stroke::new(1.8_f32, color);
    let rb_stroke = Stroke::new(1.6_f32, Color32::from_rgb(0xfb, 0xbf, 0x24));
    let outline_stroke = Stroke::new(1.0_f32, color.linear_multiply(0.6));
    let pivot = default_selection_pivot(
        doc,
        resolver,
        selection,
        snap_grid.is_some(),
        snap_grid.unwrap_or(10.0),
    );
    let (rot_turns, flip_x, flip_y) = d4_to_move_params(rot, flip);
    let xform = ferroschem_engine::compose_group_transform(rot_turns, flip_x, flip_y);
    let map_pt = |pt: Point| -> Point {
        let moved = if xform.rot == Rotation::Deg0 && !xform.flip {
            Point::new(pt.x + delta.x, pt.y + delta.y)
        } else {
            let local = Point::new(pt.x - pivot.x, pt.y - pivot.y);
            let mapped = xform.apply_point(local);
            Point::new(pivot.x + mapped.x + delta.x, pivot.y + mapped.y + delta.y)
        };
        match snap_grid {
            Some(step) => moved.snap_to_grid(step).unwrap_or(moved),
            None => moved,
        }
    };

    for (a, b) in preview_rubberband_wires(
        doc,
        resolver,
        selection,
        pivot,
        rot_turns,
        flip_x,
        flip_y,
        delta.x,
        delta.y,
        snap_grid,
        rubberband.to_engine(),
    ) {
        let sa = to_pos2(camera.world_to_screen(a));
        let sb = to_pos2(camera.world_to_screen(b));
        paint_dashed_or_solid_segment(painter, sa, sb, rb_stroke, Some(5.0), 1.0);
    }

    let graphics = match doc {
        Document::Schematic(sch) => {
            for &idx in &selection.wires {
                if let Some(w) = sch.wires.get(idx) {
                    let sa = to_pos2(camera.world_to_screen(map_pt(w.a)));
                    let sb = to_pos2(camera.world_to_screen(map_pt(w.b)));
                    paint_dashed_or_solid_segment(painter, sa, sb, wire_stroke, Some(6.0), 1.0);
                }
            }
            let sch_ctx = Some((sch, resolver, Some(selection)));
            for &idx in &selection.instances {
                if let Some(inst) = sch.instances.get(idx) {
                    let child = Transform2d::new(
                        Point::new(inst.pos.x - pivot.x, inst.pos.y - pivot.y),
                        inst.rot,
                        inst.flip,
                    );
                    let composed = xform.compose(child);
                    let shifted = {
                        let raw = Point::new(
                            pivot.x + composed.origin.x + delta.x,
                            pivot.y + composed.origin.y + delta.y,
                        );
                        match snap_grid {
                            Some(step) => raw.snap_to_grid(step).unwrap_or(raw),
                            None => raw,
                        }
                    };
                    let sym = inst
                        .embedded_symbol
                        .as_ref()
                        .or_else(|| resolver.resolve_symbol(&inst.symbol));
                    if let Some(sym) = sym {
                        paint_symbol_ghost(
                            painter,
                            camera,
                            sym,
                            shifted,
                            composed.rot,
                            composed.flip,
                            color,
                            sch_ctx,
                        );
                    }
                    if let Some(wb) = sym
                        .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
                        .and_then(|b| b.transform(shifted, composed.rot, composed.flip))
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
            &sch.graphics
        }
        Document::Symbol(sym) => {
            for &idx in &selection.pins {
                if let Some(pin) = sym.pins.get(idx) {
                    let sp = to_pos2(camera.world_to_screen(map_pt(pin.pos)));
                    let side = (pin.size.x.max(pin.size.y) * camera.zoom).clamp(6.0, 14.0) as f32;
                    painter.rect_stroke(
                        Rect::from_center_size(sp, Vec2::splat(side)),
                        CornerRadius::ZERO,
                        wire_stroke,
                        StrokeKind::Middle,
                    );
                }
            }
            &sym.graphics
        }
    };

    for &idx in &selection.lines {
        if let Some(line) = graphics.lines.get(idx) {
            let sa = to_pos2(camera.world_to_screen(map_pt(line.a)));
            let sb = to_pos2(camera.world_to_screen(map_pt(line.b)));
            paint_dashed_or_solid_segment(painter, sa, sb, wire_stroke, Some(6.0), 1.0);
        }
    }
    for &idx in &selection.rects {
        if let Some(r) = graphics.rects.get(idx) {
            let sa = to_pos2(camera.world_to_screen(map_pt(r.a)));
            let sb = to_pos2(camera.world_to_screen(map_pt(r.b)));
            painter.rect_stroke(
                Rect::from_two_pos(sa, sb),
                CornerRadius::ZERO,
                wire_stroke,
                StrokeKind::Middle,
            );
        }
    }
    for &idx in &selection.arcs {
        if let Some(arc) = graphics.arcs.get(idx) {
            let sc = to_pos2(camera.world_to_screen(map_pt(arc.center)));
            let r_px = (arc.radius * camera.zoom) as f32;
            painter.circle_stroke(sc, r_px.max(2.0), wire_stroke);
        }
    }
    for &idx in &selection.polygons {
        if let Some(poly) = graphics.polygons.get(idx)
            && poly.points.len() >= 2
        {
            let pts: Vec<Pos2> = poly
                .points
                .iter()
                .map(|&p| to_pos2(camera.world_to_screen(map_pt(p))))
                .collect();
            painter.add(Shape::line(pts, wire_stroke));
        }
    }
    for &idx in &selection.texts {
        if let Some(t) = graphics.texts.get(idx) {
            let sp = to_pos2(camera.world_to_screen(map_pt(t.pos)));
            painter.circle_stroke(sp, 5.0, outline_stroke);
        }
    }
}

pub(crate) fn paint_paste_ghost(
    painter: &egui::Painter,
    doc: &Document,
    camera: &Camera2d,
    resolver: &dyn SymbolResolver,
    paste: &PasteToolState,
    cursor_world: Point,
    color: Color32,
) {
    let wire_stroke = Stroke::new(1.8_f32, color);
    let xform = Transform2d::new(Point::new(0.0, 0.0), paste.rot, paste.flip);
    let map_pt = |pt: Point| -> Point {
        let local = Point::new(pt.x - paste.anchor.x, pt.y - paste.anchor.y);
        let mapped = xform.apply_point(local);
        Point::new(cursor_world.x + mapped.x, cursor_world.y + mapped.y)
    };

    match &paste.preview_doc {
        Document::Schematic(src) => {
            for w in &src.wires {
                let sa = to_pos2(camera.world_to_screen(map_pt(w.a)));
                let sb = to_pos2(camera.world_to_screen(map_pt(w.b)));
                paint_dashed_or_solid_segment(painter, sa, sb, wire_stroke, Some(6.0), 1.0);
            }
            let sch_ctx = doc.as_schematic().map(|s| (s, resolver, None));
            for inst in &src.instances {
                let child = Transform2d::new(
                    Point::new(inst.pos.x - paste.anchor.x, inst.pos.y - paste.anchor.y),
                    inst.rot,
                    inst.flip,
                );
                let composed = xform.compose(child);
                let pos = Point::new(
                    cursor_world.x + composed.origin.x,
                    cursor_world.y + composed.origin.y,
                );
                if let Some(sym) = inst
                    .embedded_symbol
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&inst.symbol))
                {
                    paint_symbol_ghost(
                        painter,
                        camera,
                        sym,
                        pos,
                        composed.rot,
                        composed.flip,
                        color,
                        sch_ctx,
                    );
                } else {
                    let sp = to_pos2(camera.world_to_screen(pos));
                    painter.circle_stroke(sp, 8.0, wire_stroke);
                }
            }
            paint_paste_graphics(painter, camera, &src.graphics, &map_pt, wire_stroke);
        }
        Document::Symbol(src) => {
            for pin in &src.pins {
                let sp = to_pos2(camera.world_to_screen(map_pt(pin.pos)));
                painter.rect_stroke(
                    Rect::from_center_size(sp, Vec2::splat(8.0)),
                    CornerRadius::ZERO,
                    wire_stroke,
                    StrokeKind::Middle,
                );
            }
            paint_paste_graphics(painter, camera, &src.graphics, &map_pt, wire_stroke);
        }
    }
}

fn paint_paste_graphics(
    painter: &egui::Painter,
    camera: &Camera2d,
    g: &Graphics,
    map_pt: &dyn Fn(Point) -> Point,
    stroke: Stroke,
) {
    for l in &g.lines {
        painter.line_segment(
            [
                to_pos2(camera.world_to_screen(map_pt(l.a))),
                to_pos2(camera.world_to_screen(map_pt(l.b))),
            ],
            stroke,
        );
    }
    for r in &g.rects {
        painter.rect_stroke(
            Rect::from_two_pos(
                to_pos2(camera.world_to_screen(map_pt(r.a))),
                to_pos2(camera.world_to_screen(map_pt(r.b))),
            ),
            CornerRadius::ZERO,
            stroke,
            StrokeKind::Middle,
        );
    }
    for a in &g.arcs {
        let sc = to_pos2(camera.world_to_screen(map_pt(a.center)));
        painter.circle_stroke(sc, ((a.radius * camera.zoom) as f32).max(2.0), stroke);
    }
    for p in &g.polygons {
        if p.points.len() >= 2 {
            let pts: Vec<Pos2> = p
                .points
                .iter()
                .map(|&pt| to_pos2(camera.world_to_screen(map_pt(pt))))
                .collect();
            painter.add(Shape::line(pts, stroke));
        }
    }
}

/// Render DC operating-point voltage pill badges on `LayerRole::SimAnnotation`.
pub(crate) fn paint_op_badges(
    painter: &egui::Painter,
    camera: &Camera2d,
    badges: &[OpBadge],
    font_size: f32,
) {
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
        let galley = painter.layout_no_wrap(badge.label.clone(), FontId::monospace(font_size), fg);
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
