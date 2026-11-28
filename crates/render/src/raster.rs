// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust offscreen PNG rasterizer powered by `tiny-skia` (`wasm32`-clean).

use ferroschem_core::{Point, Rotation};
use tiny_skia::{
    Color as SkiaColor, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap,
    Rect as SkiaRect, Stroke, StrokeDash, Transform,
};

use crate::bbox::{BoundingBox, transform_symbol_point};
use crate::camera::{Camera2d, ViewportRect};
use crate::options::{
    MAX_GRID_LINES_PER_AXIS, RenderError, RenderOptions, adaptive_grid_step,
    validate_and_resolve_camera,
};
use crate::palette::Color;
use crate::scene::{DrawItem, Scene2d, StrokeStyle};
use crate::stroke_font::{
    layout_text_segments, measure_text_height, measure_text_width, readable_text_layout,
};

/// Rasterize a [`Scene2d`] into PNG-encoded bytes (`tiny-skia` + `png`).
pub fn render_png(scene: &Scene2d, opts: &RenderOptions) -> Result<Vec<u8>, RenderError> {
    let (viewport, camera) = validate_and_resolve_camera(scene, opts)?;
    let Some(mut pixmap) = Pixmap::new(opts.width, opts.height) else {
        return Err(RenderError::InvalidDimensions {
            width: opts.width,
            height: opts.height,
            max: crate::options::MAX_RENDER_DIM,
        });
    };

    pixmap.fill(to_skia_color(scene.background));

    if opts.show_grid {
        draw_grid(
            &mut pixmap,
            scene.grid_color,
            viewport,
            &camera,
            opts.grid_spacing,
        );
    }

    for item in &scene.items {
        draw_item(&mut pixmap, item, &camera);
    }

    pixmap
        .encode_png()
        .map_err(|err| RenderError::EncodeFailed(err.to_string()))
}

fn to_skia_color(c: Color) -> SkiaColor {
    SkiaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

fn make_paint(c: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(to_skia_color(c));
    paint.anti_alias = true;
    paint
}

fn make_stroke(style: &StrokeStyle, zoom: f64) -> Stroke {
    let width = (style.width * zoom.sqrt()).clamp(1.0, 4.0) as f32;
    let dash = style.dash.and_then(|d| {
        let px = (d * zoom.sqrt()).clamp(2.0, 24.0) as f32;
        StrokeDash::new(vec![px, px], 0.0)
    });
    Stroke {
        width,
        miter_limit: 4.0,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        dash,
    }
}

fn stroke_segment(pixmap: &mut Pixmap, a: Point, b: Point, paint: &Paint<'_>, stroke: &Stroke) {
    let mut pb = PathBuilder::new();
    pb.move_to(a.x as f32, a.y as f32);
    pb.line_to(b.x as f32, b.y as f32);
    if let Some(path) = pb.finish() {
        pixmap.stroke_path(&path, paint, stroke, Transform::identity(), None);
    }
}

fn draw_grid(
    pixmap: &mut Pixmap,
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

    let paint = make_paint(color.with_alpha(140));
    let stroke = Stroke {
        width: 1.0,
        ..Stroke::default()
    };

    let mut x = (visible.min.x / step).floor() * step;
    for _ in 0..MAX_GRID_LINES_PER_AXIS {
        if x > visible.max.x {
            break;
        }
        let sx = camera.world_to_screen(Point::new(x, 0.0)).x;
        stroke_segment(
            pixmap,
            Point::new(sx, 0.0),
            Point::new(sx, viewport.height),
            &paint,
            &stroke,
        );
        x += step;
    }

    let mut y = (visible.min.y / step).floor() * step;
    for _ in 0..MAX_GRID_LINES_PER_AXIS {
        if y > visible.max.y {
            break;
        }
        let sy = camera.world_to_screen(Point::new(0.0, y)).y;
        stroke_segment(
            pixmap,
            Point::new(0.0, sy),
            Point::new(viewport.width, sy),
            &paint,
            &stroke,
        );
        y += step;
    }
}

fn draw_item(pixmap: &mut Pixmap, item: &DrawItem, camera: &Camera2d) {
    match item {
        DrawItem::Line { a, b, stroke, .. } => {
            let paint = make_paint(stroke.color);
            let sk_stroke = make_stroke(stroke, camera.zoom);
            stroke_segment(
                pixmap,
                camera.world_to_screen(*a),
                camera.world_to_screen(*b),
                &paint,
                &sk_stroke,
            );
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
            let Some(rect) = SkiaRect::from_ltrb(
                sb.min.x as f32,
                sb.min.y as f32,
                sb.max.x.max(sb.min.x + 1.0) as f32,
                sb.max.y.max(sb.min.y + 1.0) as f32,
            ) else {
                return;
            };
            if let Some(fill_color) = fill {
                let fill_paint = make_paint(*fill_color);
                pixmap.fill_rect(rect, &fill_paint, Transform::identity(), None);
            }
            let path = PathBuilder::from_rect(rect);
            let stroke_paint = make_paint(stroke.color);
            let sk_stroke = make_stroke(stroke, camera.zoom);
            pixmap.stroke_path(
                &path,
                &stroke_paint,
                &sk_stroke,
                Transform::identity(),
                None,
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
            let Some(rect) = SkiaRect::from_ltrb(
                sb.min.x as f32,
                sb.min.y as f32,
                sb.max.x.max(sb.min.x + 2.0) as f32,
                sb.max.y.max(sb.min.y + 2.0) as f32,
            ) else {
                return;
            };
            let fill_paint = make_paint(*fill);
            pixmap.fill_rect(rect, &fill_paint, Transform::identity(), None);
            let path = PathBuilder::from_rect(rect);
            let stroke_paint = make_paint(stroke.color);
            let sk_stroke = make_stroke(stroke, camera.zoom);
            pixmap.stroke_path(
                &path,
                &stroke_paint,
                &sk_stroke,
                Transform::identity(),
                None,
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
            let path = if sweep_angle_deg.abs() >= 360.0 {
                let sc = camera.world_to_screen(*center);
                let r_px = (radius * camera.zoom) as f32;
                PathBuilder::from_circle(sc.x as f32, sc.y as f32, r_px)
            } else {
                build_arc_path(*center, *radius, *start_angle_deg, *sweep_angle_deg, camera)
            };
            let Some(path) = path else {
                return;
            };
            if let Some(fill_color) = fill {
                let fill_paint = make_paint(*fill_color);
                pixmap.fill_path(
                    &path,
                    &fill_paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            let stroke_paint = make_paint(stroke.color);
            let sk_stroke = make_stroke(stroke, camera.zoom);
            pixmap.stroke_path(
                &path,
                &stroke_paint,
                &sk_stroke,
                Transform::identity(),
                None,
            );
        }
        DrawItem::Polygon {
            points,
            closed,
            stroke,
            fill,
            ..
        } => {
            let Some((first, rest)) = points.split_first() else {
                return;
            };
            if rest.is_empty() {
                return;
            }
            let mut pb = PathBuilder::new();
            let s0 = camera.world_to_screen(*first);
            pb.move_to(s0.x as f32, s0.y as f32);
            for &pt in rest {
                let sp = camera.world_to_screen(pt);
                pb.line_to(sp.x as f32, sp.y as f32);
            }
            if *closed {
                pb.close();
            }
            let Some(path) = pb.finish() else {
                return;
            };
            if *closed && let Some(fill_color) = fill {
                let fill_paint = make_paint(*fill_color);
                pixmap.fill_path(
                    &path,
                    &fill_paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            let stroke_paint = make_paint(stroke.color);
            let sk_stroke = make_stroke(stroke, camera.zoom);
            pixmap.stroke_path(
                &path,
                &stroke_paint,
                &sk_stroke,
                Transform::identity(),
                None,
            );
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
            draw_vector_text(
                pixmap, content, *pos, *rot, *flip, *font_size, *color, camera,
            );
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
            if let Some(rect) = SkiaRect::from_ltrb(
                sb.min.x as f32,
                sb.min.y as f32,
                sb.max.x as f32,
                sb.max.y as f32,
            ) {
                let path = PathBuilder::from_rect(rect);
                let paint = make_paint(*color);
                let dashed = Stroke {
                    width: 1.2,
                    dash: StrokeDash::new(vec![4.0, 3.0], 0.0),
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &dashed, Transform::identity(), None);
            }
            let sc = camera.world_to_screen(*pos);
            let paint = make_paint(*color);
            let solid = Stroke {
                width: 1.0,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            stroke_segment(
                pixmap,
                Point::new(sc.x - 5.0, sc.y),
                Point::new(sc.x + 5.0, sc.y),
                &paint,
                &solid,
            );
            stroke_segment(
                pixmap,
                Point::new(sc.x, sc.y - 5.0),
                Point::new(sc.x, sc.y + 5.0),
                &paint,
                &solid,
            );
            let text = label.as_deref().unwrap_or(symbol.as_str());
            let label_pos = Point::new(pos.x, world_box.max.y + 3.0);
            draw_vector_text(
                pixmap,
                text,
                label_pos,
                Rotation::Deg0,
                false,
                8.0,
                *color,
                camera,
            );
        }
    }
}

fn build_arc_path(
    center: Point,
    radius: f64,
    start_deg: f64,
    sweep_deg: f64,
    camera: &Camera2d,
) -> Option<Path> {
    let steps = ((sweep_deg.abs() / 5.0).ceil() as usize).clamp(4, 144);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let t = (i as f64) / (steps as f64);
        let rad = (start_deg + sweep_deg * t).to_radians();
        let world = Point::new(center.x + radius * rad.cos(), center.y - radius * rad.sin());
        let screen = camera.world_to_screen(world);
        if i == 0 {
            pb.move_to(screen.x as f32, screen.y as f32);
        } else {
            pb.line_to(screen.x as f32, screen.y as f32);
        }
    }
    pb.finish()
}

#[allow(clippy::too_many_arguments)]
fn draw_vector_text(
    pixmap: &mut Pixmap,
    content: &str,
    pos: Point,
    rot: Rotation,
    flip: bool,
    font_size: f64,
    color: Color,
    camera: &Camera2d,
) {
    let width = measure_text_width(content, font_size);
    let height = measure_text_height(content, font_size);
    let (display_rot, x_shift, y_shift) = readable_text_layout(rot, flip, width, height);
    let paint = make_paint(color);
    let px_size = font_size * camera.zoom;
    let stroke = Stroke {
        width: (px_size * 0.085).clamp(1.0, 2.8) as f32,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    layout_text_segments(content, font_size, |a, b| {
        let local_a = Point::new(a.x + x_shift, a.y + y_shift);
        let local_b = Point::new(b.x + x_shift, b.y + y_shift);
        let wa = transform_symbol_point(local_a, pos, display_rot, false);
        let wb = transform_symbol_point(local_b, pos, display_rot, false);
        stroke_segment(
            pixmap,
            camera.world_to_screen(wa),
            camera.world_to_screen(wb),
            &paint,
            &stroke,
        );
    });
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{Arc, LayerRole, Line, Pin, PinDirection, Properties, Symbol, Text};

    use crate::palette::{LayerPalette, PalettePreset};
    use crate::scene::SceneOptions;

    use super::*;

    fn sample_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
        sym.pins
            .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
        sym.graphics.lines.push(Line {
            layer: LayerRole::SymbolBody,
            a: Point::new(0.0, -30.0),
            b: Point::new(0.0, 30.0),
            props: Properties::default(),
        });
        sym.graphics.arcs.push(Arc {
            layer: LayerRole::SymbolBody,
            center: Point::new(0.0, 0.0),
            radius: 15.0,
            start_angle: 270.0,
            arc_angle: 360.0,
            props: Properties::default(),
        });
        sym.graphics.texts.push(Text {
            text: "V1".to_owned(),
            pos: Point::new(20.0, -10.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });
        sym
    }

    #[test]
    fn renders_valid_non_blank_png_for_all_presets() -> Result<(), RenderError> {
        let sym = sample_symbol();
        for preset in [
            PalettePreset::DarkIc,
            PalettePreset::LightCad,
            PalettePreset::Paper,
        ] {
            let palette = LayerPalette::from_preset(preset);
            let scene = Scene2d::from_symbol(&sym, &palette, &SceneOptions::default());
            let bytes = render_png(
                &scene,
                &RenderOptions {
                    width: 320,
                    height: 240,
                    show_grid: true,
                    ..RenderOptions::default()
                },
            )?;

            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(bytes.len() > 200);
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_png_dimensions() {
        let scene = Scene2d::default();
        assert!(matches!(
            render_png(
                &scene,
                &RenderOptions {
                    width: 0,
                    height: 100,
                    ..RenderOptions::default()
                }
            ),
            Err(RenderError::InvalidDimensions { .. })
        ));
    }
}
