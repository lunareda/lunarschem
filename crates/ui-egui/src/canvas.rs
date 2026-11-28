// SPDX-License-Identifier: GPL-3.0-or-later
//! Full-bleed `egui` schematic/symbol viewport canvas rendering [`Scene2d`] with
//! pan, cursor-anchored zoom, layer visibility filtering, click/Shift+click
//! hit-testing, and directional marquee box selection.

use egui::{
    Align2, Color32, CornerRadius, FontId, Key, PointerButton, Pos2, Rect, Shape, Stroke,
    StrokeKind,
};
use ferroschem_core::{Document, LayerRole, Point, Rotation};
use ferroschem_engine::SelectionSet;
use ferroschem_render::options::{MAX_GRID_LINES_PER_AXIS, adaptive_grid_step};
use ferroschem_render::stroke_font::{
    layout_text_segments, measure_text_height, measure_text_width, readable_text_layout,
};
use ferroschem_render::{
    BoundingBox, Camera2d, Color, DrawItem, HasBounds, Scene2d, SymbolResolver, ViewportRect,
    symbol_body_bounds, transform_symbol_point,
};

/// Single geometric hit result from clicking on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitTarget {
    #[default]
    None,
    Instance(usize),
    Wire(usize),
    Pin(usize),
}

/// Frame-by-frame interaction output from [`draw_canvas`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CanvasOutput {
    pub hovered_world: Option<Point>,
    pub clicked_hit: Option<(HitTarget, bool)>,
    pub marquee_box: Option<(Point, Point, bool, bool)>,
    pub panned: bool,
    pub zoomed: bool,
}

/// Compute the unoccluded central canvas [`ViewportRect`] inside `canvas_rect` after
/// accounting for floating top ribbon, bottom pill, left browser, and right inspector.
#[must_use]
pub fn compute_unoccluded_viewport(
    canvas_rect: Rect,
    top_inset: f32,
    bottom_inset: f32,
    left_panel_width: f32,
    right_panel_width: f32,
) -> Option<ViewportRect> {
    let left = canvas_rect.left() + left_panel_width.max(0.0);
    let right = canvas_rect.right() - right_panel_width.max(0.0);
    let top = canvas_rect.top() + top_inset.max(0.0);
    let bottom = canvas_rect.bottom() - bottom_inset.max(0.0);

    let width = right - left;
    let height = bottom - top;
    if width >= 64.0 && height >= 64.0 {
        ViewportRect::new(
            f64::from(left),
            f64::from(top),
            f64::from(width),
            f64::from(height),
        )
    } else {
        ViewportRect::new(
            f64::from(canvas_rect.left()),
            f64::from(canvas_rect.top()),
            f64::from(canvas_rect.width().max(1.0)),
            f64::from(canvas_rect.height().max(1.0)),
        )
    }
}

fn to_color32(c: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

fn to_pos2(p: Point) -> Pos2 {
    Pos2::new(p.x as f32, p.y as f32)
}

fn to_point(p: Pos2) -> Point {
    Point::new(f64::from(p.x), f64::from(p.y))
}

fn scaled_stroke_width(base: f64, zoom: f64) -> f32 {
    (base * zoom.sqrt()).clamp(1.0, 4.0) as f32
}

/// Draw the full-bleed schematic/symbol canvas and process pointer pan, zoom, and selection.
#[allow(clippy::too_many_arguments)]
pub fn draw_canvas(
    ui: &mut egui::Ui,
    scene: &Scene2d,
    camera: &mut Camera2d,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    hidden_layers: &[LayerRole],
    show_grid: bool,
    grid_spacing: f64,
    selection: &SelectionSet,
    marquee_anchor: &mut Option<Point>,
) -> CanvasOutput {
    let canvas_rect = ui.available_rect_before_wrap();
    let response = ui.interact(
        canvas_rect,
        ui.id().with("schematic_canvas"),
        egui::Sense::click_and_drag(),
    );
    let painter = ui.painter_at(canvas_rect);

    painter.rect_filled(
        canvas_rect,
        CornerRadius::ZERO,
        to_color32(scene.background),
    );

    let mut out = CanvasOutput::default();
    let shift_held = ui.input(|i| i.modifiers.shift);
    let pan_modifier = ui.input(|i| i.modifiers.alt || i.key_down(Key::Space));

    let pan_drag = response.dragged_by(PointerButton::Middle)
        || response.dragged_by(PointerButton::Secondary)
        || (response.dragged_by(PointerButton::Primary) && pan_modifier);

    if pan_drag {
        let delta = response.drag_delta();
        if delta.x.abs() > 0.0 || delta.y.abs() > 0.0 {
            camera.pan_by_screen(to_point(delta.to_pos2()));
            out.panned = true;
        }
        *marquee_anchor = None;
    } else if response.dragged_by(PointerButton::Primary) && marquee_anchor.is_none() {
        let start_pos = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| response.interact_pointer_pos())
            .unwrap_or(canvas_rect.center());
        *marquee_anchor = Some(camera.screen_to_world(to_point(start_pos)));
    }

    if response.drag_stopped_by(PointerButton::Primary)
        && let Some(start_world) = marquee_anchor.take()
        && let Some(end_pos) = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()))
    {
        let start_screen = to_pos2(camera.world_to_screen(start_world));
        if start_screen.distance(end_pos) >= 4.0 {
            let end_world = camera.screen_to_world(to_point(end_pos));
            let crossing = end_world.x < start_world.x;
            out.marquee_box = Some((start_world, end_world, crossing, shift_held));
        }
    }

    if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.01
            && let Some(hover_pos) = response.hover_pos()
        {
            let factor = (1.0 + f64::from(scroll_y) * 0.002).clamp(0.5, 2.0);
            camera.zoom_at_screen_point(factor, to_point(hover_pos));
            out.zoomed = true;
        }
    }

    if let Some(hover_pos) = response.hover_pos() {
        out.hovered_world = Some(camera.screen_to_world(to_point(hover_pos)));
    }

    if response.clicked_by(PointerButton::Primary)
        && let Some(click_pos) = response.interact_pointer_pos()
    {
        *marquee_anchor = None;
        let world_click = camera.screen_to_world(to_point(click_pos));
        let tol_world = 12.0 / camera.zoom.max(0.05);
        out.clicked_hit = Some((
            hit_test_document(doc, resolver, world_click, tol_world),
            shift_held,
        ));
    }

    if show_grid
        && let Some(vp) = ViewportRect::new(
            f64::from(canvas_rect.left()),
            f64::from(canvas_rect.top()),
            f64::from(canvas_rect.width().max(1.0)),
            f64::from(canvas_rect.height().max(1.0)),
        )
    {
        paint_grid(&painter, scene.grid_color, vp, camera, grid_spacing);
    }

    for item in &scene.items {
        if item_layer(item).is_some_and(|layer| hidden_layers.contains(&layer)) {
            continue;
        }
        paint_item(&painter, item, camera);
    }

    paint_selection_highlights(&painter, doc, resolver, selection, camera);

    if let Some(anchor_world) = *marquee_anchor
        && let Some(curr_pos) = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
    {
        paint_marquee_preview(&painter, camera, anchor_world, curr_pos);
    }

    out
}

fn paint_marquee_preview(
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

const fn item_layer(item: &DrawItem) -> Option<LayerRole> {
    match item {
        DrawItem::Line { layer, .. }
        | DrawItem::Rect { layer, .. }
        | DrawItem::Arc { layer, .. }
        | DrawItem::Polygon { layer, .. }
        | DrawItem::Text { layer, .. } => Some(*layer),
        DrawItem::PinMarker { .. } => Some(LayerRole::Pin),
        DrawItem::InstancePlaceholder { .. } => Some(LayerRole::SymbolBody),
    }
}

fn paint_grid(
    painter: &egui::Painter,
    color: Color,
    viewport: ViewportRect,
    camera: &Camera2d,
    grid_spacing: f64,
) {
    let Some(step) = adaptive_grid_step(grid_spacing, camera.zoom, 12.0) else {
        return;
    };
    let Some(visible) = camera.visible_world_bounds(viewport) else {
        return;
    };
    let stroke = Stroke::new(1.0_f32, to_color32(color.with_alpha(140)));

    let mut x = (visible.min.x / step).floor() * step;
    for _ in 0..MAX_GRID_LINES_PER_AXIS {
        if x > visible.max.x {
            break;
        }
        let sx = camera.world_to_screen(Point::new(x, 0.0)).x as f32;
        painter.line_segment(
            [
                Pos2::new(sx, viewport.y as f32),
                Pos2::new(sx, (viewport.y + viewport.height) as f32),
            ],
            stroke,
        );
        x += step;
    }

    let mut y = (visible.min.y / step).floor() * step;
    for _ in 0..MAX_GRID_LINES_PER_AXIS {
        if y > visible.max.y {
            break;
        }
        let sy = camera.world_to_screen(Point::new(0.0, y)).y as f32;
        painter.line_segment(
            [
                Pos2::new(viewport.x as f32, sy),
                Pos2::new((viewport.x + viewport.width) as f32, sy),
            ],
            stroke,
        );
        y += step;
    }
}

fn paint_dashed_or_solid_segment(
    painter: &egui::Painter,
    a: Pos2,
    b: Pos2,
    stroke: Stroke,
    dash_world: Option<f64>,
    zoom: f64,
) {
    let Some(dash) = dash_world else {
        painter.line_segment([a, b], stroke);
        return;
    };
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx.hypot(dy);
    let dash_px = ((dash * zoom.sqrt()).clamp(3.0, 20.0)) as f32;
    if len <= dash_px || dash_px <= 0.0 {
        painter.line_segment([a, b], stroke);
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let mut dist = 0.0_f32;
    let mut draw_on = true;
    for _ in 0..512 {
        if dist >= len {
            break;
        }
        let next = (dist + dash_px).min(len);
        if draw_on {
            let p0 = Pos2::new(a.x + ux * dist, a.y + uy * dist);
            let p1 = Pos2::new(a.x + ux * next, a.y + uy * next);
            painter.line_segment([p0, p1], stroke);
        }
        dist = next;
        draw_on = !draw_on;
    }
}

fn paint_item(painter: &egui::Painter, item: &DrawItem, camera: &Camera2d) {
    match item {
        DrawItem::Line { a, b, stroke, .. } => {
            let sa = to_pos2(camera.world_to_screen(*a));
            let sb = to_pos2(camera.world_to_screen(*b));
            let eg_stroke = Stroke::new(
                scaled_stroke_width(stroke.width, camera.zoom),
                to_color32(stroke.color),
            );
            paint_dashed_or_solid_segment(painter, sa, sb, eg_stroke, stroke.dash, camera.zoom);
        }
        DrawItem::Rect {
            min,
            max,
            stroke,
            fill,
            ..
        } => {
            let Some(sb) = BoundingBox::from_points(
                camera.world_to_screen(*min),
                camera.world_to_screen(*max),
            ) else {
                return;
            };
            let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max));
            let fill_col = fill.map(to_color32).unwrap_or(Color32::TRANSPARENT);
            let eg_stroke = Stroke::new(
                scaled_stroke_width(stroke.width, camera.zoom),
                to_color32(stroke.color),
            );
            painter.rect(
                rect,
                CornerRadius::ZERO,
                fill_col,
                eg_stroke,
                StrokeKind::Middle,
            );
        }
        DrawItem::PinMarker {
            min,
            max,
            stroke,
            fill,
            ..
        } => {
            let Some(sb) = BoundingBox::from_points(
                camera.world_to_screen(*min),
                camera.world_to_screen(*max),
            ) else {
                return;
            };
            let rect = Rect::from_min_max(
                to_pos2(sb.min),
                Pos2::new(
                    (sb.max.x as f32).max(sb.min.x as f32 + 2.0),
                    (sb.max.y as f32).max(sb.min.y as f32 + 2.0),
                ),
            );
            let eg_stroke = Stroke::new(
                scaled_stroke_width(stroke.width, camera.zoom),
                to_color32(stroke.color),
            );
            painter.rect(
                rect,
                CornerRadius::ZERO,
                to_color32(*fill),
                eg_stroke,
                StrokeKind::Middle,
            );
        }
        DrawItem::Arc {
            center,
            radius,
            start_angle_deg,
            sweep_angle_deg,
            stroke,
            fill,
            ..
        } => {
            if !radius.is_finite() || *radius <= 0.0 {
                return;
            }
            let eg_stroke = Stroke::new(
                scaled_stroke_width(stroke.width, camera.zoom),
                to_color32(stroke.color),
            );
            let fill_col = fill.map(to_color32).unwrap_or(Color32::TRANSPARENT);
            if sweep_angle_deg.abs() >= 360.0 {
                let sc = to_pos2(camera.world_to_screen(*center));
                let r_px = (radius * camera.zoom) as f32;
                painter.circle(sc, r_px, fill_col, eg_stroke);
            } else {
                let steps = ((sweep_angle_deg.abs() / 5.0).ceil() as usize).clamp(4, 96);
                let mut pts = Vec::with_capacity(steps + 1);
                for i in 0..=steps {
                    let t = (i as f64) / (steps as f64);
                    let rad = (start_angle_deg + sweep_angle_deg * t).to_radians();
                    let world =
                        Point::new(center.x + radius * rad.cos(), center.y - radius * rad.sin());
                    pts.push(to_pos2(camera.world_to_screen(world)));
                }
                painter.add(Shape::line(pts, eg_stroke));
            }
        }
        DrawItem::Polygon {
            points,
            closed,
            stroke,
            fill,
            ..
        } => {
            if points.len() < 2 {
                return;
            }
            let screen_pts: Vec<Pos2> = points
                .iter()
                .map(|&p| to_pos2(camera.world_to_screen(p)))
                .collect();
            let eg_stroke = Stroke::new(
                scaled_stroke_width(stroke.width, camera.zoom),
                to_color32(stroke.color),
            );
            if *closed {
                let fill_col = fill.map(to_color32).unwrap_or(Color32::TRANSPARENT);
                painter.add(Shape::convex_polygon(screen_pts, fill_col, eg_stroke));
            } else {
                painter.add(Shape::line(screen_pts, eg_stroke));
            }
        }
        DrawItem::Text {
            content,
            pos,
            rot,
            flip,
            font_size,
            color,
            ..
        } => {
            let px_size = (font_size * camera.zoom).clamp(4.0, 240.0);
            let width = measure_text_width(content, *font_size);
            let height = measure_text_height(content, *font_size);
            let (display_rot, x_shift, y_shift) = readable_text_layout(*rot, *flip, width, height);
            let col = to_color32(*color);

            if display_rot == Rotation::Deg0 {
                let anchor_world =
                    transform_symbol_point(Point::new(x_shift, y_shift), *pos, display_rot, false);
                let sp = to_pos2(camera.world_to_screen(anchor_world));
                painter.text(
                    sp,
                    Align2::LEFT_TOP,
                    content,
                    FontId::monospace(px_size as f32),
                    col,
                );
            } else {
                let text_stroke = Stroke::new((px_size * 0.085).clamp(1.0, 2.5) as f32, col);
                layout_text_segments(content, *font_size, |a, b| {
                    let wa = transform_symbol_point(
                        Point::new(a.x + x_shift, a.y + y_shift),
                        *pos,
                        display_rot,
                        false,
                    );
                    let wb = transform_symbol_point(
                        Point::new(b.x + x_shift, b.y + y_shift),
                        *pos,
                        display_rot,
                        false,
                    );
                    painter.line_segment(
                        [
                            to_pos2(camera.world_to_screen(wa)),
                            to_pos2(camera.world_to_screen(wb)),
                        ],
                        text_stroke,
                    );
                });
            }
        }
        DrawItem::InstancePlaceholder {
            symbol,
            label,
            pos,
            color,
        } => {
            let Some(world_box) = BoundingBox::from_point(*pos).map(|b| b.pad(10.0)) else {
                return;
            };
            let Some(sb) = camera.world_to_screen_bounds(&world_box) else {
                return;
            };
            let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max));
            let col = to_color32(*color);
            painter.rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(1.2_f32, col),
                StrokeKind::Middle,
            );
            let sc = to_pos2(camera.world_to_screen(*pos));
            painter.line_segment(
                [Pos2::new(sc.x - 5.0, sc.y), Pos2::new(sc.x + 5.0, sc.y)],
                Stroke::new(1.0_f32, col),
            );
            painter.line_segment(
                [Pos2::new(sc.x, sc.y - 5.0), Pos2::new(sc.x, sc.y + 5.0)],
                Stroke::new(1.0_f32, col),
            );
            let text = label.as_deref().unwrap_or(symbol.as_str());
            painter.text(
                Pos2::new(sc.x, rect.bottom() + 3.0),
                Align2::CENTER_TOP,
                text,
                FontId::monospace((10.0 * camera.zoom).clamp(8.0, 20.0) as f32),
                col,
            );
        }
    }
}

fn paint_selection_highlights(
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

/// Hit-test a world-space click against instances/wires (in a schematic) or pins (in a symbol).
#[must_use]
pub fn hit_test_document(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    world_pt: Point,
    tolerance_world: f64,
) -> HitTarget {
    match doc {
        Document::Schematic(sch) => {
            for (idx, inst) in sch.instances.iter().enumerate() {
                let inst_box = inst
                    .embedded_symbol
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&inst.symbol))
                    .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
                    .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
                    .or_else(|| BoundingBox::from_point(inst.pos).map(|b| b.pad(10.0)));
                if inst_box.is_some_and(|b| b.pad(tolerance_world).contains(world_pt)) {
                    return HitTarget::Instance(idx);
                }
            }
            for (idx, wire) in sch.wires.iter().enumerate() {
                if point_to_segment_distance(world_pt, wire.a, wire.b) <= tolerance_world {
                    return HitTarget::Wire(idx);
                }
            }
            HitTarget::None
        }
        Document::Symbol(sym) => {
            for (idx, pin) in sym.pins.iter().enumerate() {
                if HasBounds::bounds(pin).is_some_and(|b| b.pad(tolerance_world).contains(world_pt))
                {
                    return HitTarget::Pin(idx);
                }
            }
            HitTarget::None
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

#[cfg(test)]
mod tests {
    use ferroschem_core::{Instance, Properties, Schematic, Wire};
    use ferroschem_render::EmptyResolver;

    use super::*;

    #[test]
    fn unoccluded_viewport_subtracts_floating_panels_and_falls_back_cleanly() {
        let full = Rect::from_min_max(Pos2::new(0.0, 40.0), Pos2::new(1280.0, 760.0));
        let vp = compute_unoccluded_viewport(full, 48.0, 56.0, 260.0, 260.0);
        assert_eq!(vp, ViewportRect::new(260.0, 88.0, 760.0, 616.0));

        let tiny = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 100.0));
        assert_eq!(
            compute_unoccluded_viewport(tiny, 60.0, 60.0, 60.0, 60.0),
            ViewportRect::new(0.0, 0.0, 100.0, 100.0)
        );
    }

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
}
