// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust SVG vector exporter for [`Scene2d`].

use std::fmt::Write;

use ferroschem_core::Point;

use crate::bbox::BoundingBox;
use crate::camera::{Camera2d, ViewportRect, YAxisDirection};
use crate::options::{
    MAX_GRID_LINES_PER_AXIS, RenderError, RenderOptions, adaptive_grid_step,
    validate_and_resolve_camera,
};
use crate::palette::Color;
use crate::scene::{DrawItem, Scene2d, StrokeStyle};
use crate::stroke_font::{measure_text_height, measure_text_width, readable_text_layout};

/// Render a [`Scene2d`] into a standalone SVG 1.1 document string.
pub fn render_svg(scene: &Scene2d, opts: &RenderOptions) -> Result<String, RenderError> {
    let (viewport, camera) = validate_and_resolve_camera(scene, opts)?;
    let mut out = String::with_capacity(4096);

    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">",
        opts.width, opts.height, opts.width, opts.height
    );
    let _ = writeln!(
        out,
        "  <rect width=\"{}\" height=\"{}\" fill=\"{}\" />",
        opts.width,
        opts.height,
        scene.background.to_svg_hex()
    );

    if opts.show_grid {
        write_grid(
            &mut out,
            scene.grid_color,
            viewport,
            &camera,
            opts.grid_spacing,
        );
    }

    for item in &scene.items {
        write_item(&mut out, item, &camera);
    }

    let _ = writeln!(out, "</svg>");
    Ok(out)
}

fn scaled_stroke_width(base: f64, zoom: f64) -> f64 {
    (base * zoom.sqrt()).clamp(1.0, 4.0)
}

fn write_stroke_attrs(out: &mut String, stroke: &StrokeStyle, zoom: f64) {
    let width = scaled_stroke_width(stroke.width, zoom);
    let _ = write!(
        out,
        "stroke=\"{}\" stroke-width=\"{width:.2}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"",
        stroke.color.to_svg_hex()
    );
    if stroke.color.a < 255 {
        let _ = write!(out, " stroke-opacity=\"{:.3}\"", stroke.color.alpha_f64());
    }
    if let Some(dash) = stroke.dash {
        let d = (dash * zoom.sqrt()).clamp(2.0, 24.0);
        let _ = write!(out, " stroke-dasharray=\"{d:.2} {d:.2}\"");
    }
}

fn write_fill_attrs(out: &mut String, fill: Option<Color>) {
    match fill {
        Some(c) if c.a == 255 => {
            let _ = write!(out, " fill=\"{}\"", c.to_svg_hex());
        }
        Some(c) => {
            let _ = write!(
                out,
                " fill=\"{}\" fill-opacity=\"{:.3}\"",
                c.to_svg_hex(),
                c.alpha_f64()
            );
        }
        None => {
            let _ = write!(out, " fill=\"none\"");
        }
    }
}

fn write_grid(
    out: &mut String,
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

    let _ = writeln!(
        out,
        "  <g stroke=\"{}\" stroke-width=\"1\" opacity=\"0.55\">",
        color.to_svg_hex()
    );

    let mut x = (visible.min.x / step).floor() * step;
    for _ in 0..MAX_GRID_LINES_PER_AXIS {
        if x > visible.max.x {
            break;
        }
        let sx = camera.world_to_screen(Point::new(x, 0.0)).x;
        let _ = writeln!(
            out,
            "    <line x1=\"{sx:.2}\" y1=\"0\" x2=\"{sx:.2}\" y2=\"{:.2}\" />",
            viewport.height
        );
        x += step;
    }

    let mut y = (visible.min.y / step).floor() * step;
    for _ in 0..MAX_GRID_LINES_PER_AXIS {
        if y > visible.max.y {
            break;
        }
        let sy = camera.world_to_screen(Point::new(0.0, y)).y;
        let _ = writeln!(
            out,
            "    <line x1=\"0\" y1=\"{sy:.2}\" x2=\"{:.2}\" y2=\"{sy:.2}\" />",
            viewport.width
        );
        y += step;
    }

    let _ = writeln!(out, "  </g>");
}

fn write_item(out: &mut String, item: &DrawItem, camera: &Camera2d) {
    match item {
        DrawItem::Line { a, b, stroke, .. } => {
            let sa = camera.world_to_screen(*a);
            let sb = camera.world_to_screen(*b);
            let _ = write!(
                out,
                "  <line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" ",
                sa.x, sa.y, sb.x, sb.y
            );
            write_stroke_attrs(out, stroke, camera.zoom);
            let _ = writeln!(out, " />");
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
            let _ = write!(
                out,
                "  <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" ",
                sb.min.x,
                sb.min.y,
                sb.width(),
                sb.height()
            );
            write_fill_attrs(out, *fill);
            let _ = write!(out, " ");
            write_stroke_attrs(out, stroke, camera.zoom);
            let _ = writeln!(out, " />");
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
            let _ = write!(
                out,
                "  <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" ",
                sb.min.x,
                sb.min.y,
                sb.width().max(2.0),
                sb.height().max(2.0)
            );
            write_fill_attrs(out, Some(*fill));
            let _ = write!(out, " ");
            write_stroke_attrs(out, stroke, camera.zoom);
            let _ = writeln!(out, " />");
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
            let sc = camera.world_to_screen(*center);
            let r_px = radius * camera.zoom;
            if sweep_angle_deg.abs() >= 360.0 {
                let _ = write!(
                    out,
                    "  <circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{r_px:.2}\" ",
                    sc.x, sc.y
                );
                write_fill_attrs(out, *fill);
                let _ = write!(out, " ");
                write_stroke_attrs(out, stroke, camera.zoom);
                let _ = writeln!(out, " />");
            } else {
                let a0 = start_angle_deg.to_radians();
                let a1 = (start_angle_deg + sweep_angle_deg).to_radians();
                let p0 = camera.world_to_screen(Point::new(
                    center.x + radius * a0.cos(),
                    center.y - radius * a0.sin(),
                ));
                let p1 = camera.world_to_screen(Point::new(
                    center.x + radius * a1.cos(),
                    center.y - radius * a1.sin(),
                ));
                let large_arc = u8::from(sweep_angle_deg.abs() > 180.0);
                let mut sweep_flag = u8::from(*sweep_angle_deg < 0.0);
                if camera.y_axis == YAxisDirection::Up {
                    sweep_flag = 1 - sweep_flag;
                }
                let _ = write!(
                    out,
                    "  <path d=\"M {:.2} {:.2} A {r_px:.2} {r_px:.2} 0 {large_arc} {sweep_flag} {:.2} {:.2}\" ",
                    p0.x, p0.y, p1.x, p1.y
                );
                write_fill_attrs(out, *fill);
                let _ = write!(out, " ");
                write_stroke_attrs(out, stroke, camera.zoom);
                let _ = writeln!(out, " />");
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
            let tag = if *closed { "polygon" } else { "polyline" };
            let _ = write!(out, "  <{tag} points=\"");
            for (idx, &pt) in points.iter().enumerate() {
                let sp = camera.world_to_screen(pt);
                if idx > 0 {
                    let _ = write!(out, " ");
                }
                let _ = write!(out, "{:.2},{:.2}", sp.x, sp.y);
            }
            let _ = write!(out, "\" ");
            write_fill_attrs(out, if *closed { *fill } else { None });
            let _ = write!(out, " ");
            write_stroke_attrs(out, stroke, camera.zoom);
            let _ = writeln!(out, " />");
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
            let sp = camera.world_to_screen(*pos);
            let px_size = (font_size * camera.zoom).clamp(4.0, 240.0);
            let width_px = measure_text_width(content, px_size);
            let height_px = measure_text_height(content, px_size);
            let (display_rot, x_shift, y_shift) =
                readable_text_layout(*rot, *flip, width_px, height_px);
            let angle = display_rot.degrees();
            if content.contains('\n') {
                let _ = write!(
                    out,
                    "  <text x=\"{x_shift:.2}\" y=\"{y_shift:.2}\" transform=\"translate({:.2} {:.2}) rotate({angle})\" fill=\"{}\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"{px_size:.2}\" text-anchor=\"start\" dominant-baseline=\"hanging\">",
                    sp.x,
                    sp.y,
                    color.to_svg_hex()
                );
                let mut lines = content.split('\n');
                if let Some(first_line) = lines.next() {
                    let _ = write!(out, "<tspan x=\"{x_shift:.2}\" dy=\"0\">");
                    write_xml_escaped(out, first_line);
                    let _ = write!(out, "</tspan>");
                    for line in lines {
                        let _ = write!(out, "<tspan x=\"{x_shift:.2}\" dy=\"1.45em\">");
                        write_xml_escaped(out, line);
                        let _ = write!(out, "</tspan>");
                    }
                }
                let _ = writeln!(out, "</text>");
            } else {
                let _ = write!(
                    out,
                    "  <text x=\"{x_shift:.2}\" y=\"{y_shift:.2}\" transform=\"translate({:.2} {:.2}) rotate({angle})\" fill=\"{}\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"{px_size:.2}\" text-anchor=\"start\" dominant-baseline=\"hanging\">",
                    sp.x,
                    sp.y,
                    color.to_svg_hex()
                );
                write_xml_escaped(out, content);
                let _ = writeln!(out, "</text>");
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
            let sc = camera.world_to_screen(*pos);
            let hex = color.to_svg_hex();
            let _ = writeln!(
                out,
                "  <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"none\" stroke=\"{hex}\" stroke-width=\"1.2\" stroke-dasharray=\"4 3\" />",
                sb.min.x,
                sb.min.y,
                sb.width(),
                sb.height()
            );
            let _ = writeln!(
                out,
                "  <line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{hex}\" stroke-width=\"1\" />",
                sc.x - 5.0,
                sc.y,
                sc.x + 5.0,
                sc.y
            );
            let _ = writeln!(
                out,
                "  <line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{hex}\" stroke-width=\"1\" />",
                sc.x,
                sc.y - 5.0,
                sc.x,
                sc.y + 5.0
            );
            let text = label.as_deref().unwrap_or(symbol.as_str());
            let px_size = (10.0 * camera.zoom).clamp(8.0, 24.0);
            let _ = write!(
                out,
                "  <text x=\"{:.2}\" y=\"{:.2}\" fill=\"{hex}\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"{px_size:.2}\" text-anchor=\"middle\" dominant-baseline=\"hanging\">",
                sc.x,
                sb.max.y + 3.0
            );
            write_xml_escaped(out, text);
            let _ = writeln!(out, "</text>");
        }
    }
}

fn write_xml_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{
        Arc, LayerRole, Line, Pin, PinDirection, Properties, Rotation, Symbol, Text,
    };

    use crate::palette::{LayerPalette, PalettePreset};
    use crate::scene::SceneOptions;

    use super::*;

    #[test]
    fn renders_symbol_svg_with_escaped_text_and_valid_envelope() -> Result<(), RenderError> {
        let mut sym = Symbol::default();
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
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
            start_angle: 0.0,
            arc_angle: 180.0,
            props: Properties::default(),
        });
        sym.graphics.texts.push(Text {
            text: "R1 <1k & 5%>".to_owned(),
            pos: Point::new(10.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });
        sym.graphics.texts.push(Text {
            text: "Line One\nLine Two".to_owned(),
            pos: Point::new(10.0, 20.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });

        let palette = LayerPalette::from_preset(PalettePreset::LightCad);
        let scene = Scene2d::from_symbol(&sym, &palette, &SceneOptions::default());
        let svg = render_svg(
            &scene,
            &RenderOptions {
                width: 400,
                height: 300,
                show_grid: true,
                ..RenderOptions::default()
            },
        )?;

        assert!(
            svg.starts_with(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"400\" height=\"300\""
            )
        );
        assert!(svg.trim_end().ends_with("</svg>"));
        assert!(svg.contains("#f8fafc"));
        assert!(svg.contains("<path d=\"M "));
        assert!(svg.contains("R1 &lt;1k &amp; 5%&gt;"));
        assert!(svg.contains("dy=\"1.45em\""));
        assert!(svg.contains("opacity=\"0.55\""));
        Ok(())
    }

    #[test]
    fn rejects_zero_or_oversized_dimensions() {
        let scene = Scene2d::default();
        let err = render_svg(
            &scene,
            &RenderOptions {
                width: 0,
                height: 600,
                ..RenderOptions::default()
            },
        );
        assert!(matches!(err, Err(RenderError::InvalidDimensions { .. })));
    }
}
