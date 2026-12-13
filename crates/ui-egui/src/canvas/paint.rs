// SPDX-License-Identifier: GPL-3.0-or-later
//! Low-level `egui::Painter` primitives for `Scene2d` display items and adaptive grid lines.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, StrokeKind};
use ferroschem_core::{LayerRole, Point, Rotation};
use ferroschem_render::options::{MAX_GRID_LINES_PER_AXIS, adaptive_grid_step};
use ferroschem_render::stroke_font::{
    layout_text_segments, measure_text_height, measure_text_width, readable_text_layout,
};
use ferroschem_render::{
    BoundingBox, Camera2d, Color, DrawItem, ViewportRect, transform_symbol_point,
};

pub(crate) fn to_color32(c: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

pub(crate) fn to_pos2(p: Point) -> Pos2 {
    Pos2::new(p.x as f32, p.y as f32)
}

pub(crate) fn to_point(p: Pos2) -> Point {
    Point::new(f64::from(p.x), f64::from(p.y))
}

fn scaled_stroke_width(base: f64, zoom: f64) -> f32 {
    (base * zoom.sqrt()).clamp(1.0, 4.0) as f32
}

pub(crate) const fn item_layer(item: &DrawItem) -> Option<LayerRole> {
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

/// Interactive canvas Level-of-Detail (LOD) check: skip unreadable sub-pixel details when
/// zoomed far out while keeping wires and instance placeholders visible.
pub(crate) fn should_skip_lod(
    item: &DrawItem,
    item_bounds: Option<BoundingBox>,
    zoom: f64,
) -> bool {
    match item {
        DrawItem::InstancePlaceholder { .. } => false,
        DrawItem::Text { font_size, .. } => font_size * zoom < 3.5,
        DrawItem::PinMarker { .. } => {
            item_bounds.is_some_and(|b| b.width().max(b.height()) * zoom < 1.5)
        }
        DrawItem::Line { layer, .. }
        | DrawItem::Rect { layer, .. }
        | DrawItem::Arc { layer, .. }
        | DrawItem::Polygon { layer, .. } => {
            if *layer == LayerRole::Wire {
                false
            } else {
                item_bounds.is_some_and(|b| b.width().max(b.height()) * zoom < 1.0)
            }
        }
    }
}

pub(crate) fn paint_grid(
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

pub(crate) fn paint_dashed_or_solid_segment(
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

/// Below this screen size, turned text is drawn with the font rather than stroke glyphs.
const SMALL_ROTATED_TEXT_PX: f64 = 10.0;

pub(crate) fn paint_item(painter: &egui::Painter, item: &DrawItem, camera: &Camera2d) {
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
            } else if px_size < SMALL_ROTATED_TEXT_PX {
                // Stroke glyphs blur into a blob this small, so draw the font turned instead.
                let local = |x: f64| {
                    let w = transform_symbol_point(
                        Point::new(x + x_shift, y_shift),
                        *pos,
                        display_rot,
                        false,
                    );
                    to_pos2(camera.world_to_screen(w))
                };
                let anchor = local(0.0);
                let along = local(1.0) - anchor;
                let galley =
                    painter.layout_no_wrap(content.clone(), FontId::monospace(px_size as f32), col);
                painter.add(
                    egui::epaint::TextShape::new(anchor, galley, col)
                        .with_angle(along.y.atan2(along.x)),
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
