// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust deterministic PWA icon generator for `cargo xtask web`.
//!
//! Renders FerroSchem's geometric schematic-node + wire-junction emblem using
//! `tiny-skia` (no external ImageMagick/resvg CLI dependencies) in sync with
//! `apps/ferroschem-web/icons/icon.svg`.

use std::fs;
use std::path::{Path, PathBuf};

use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path as SkiaPath, PathBuilder, Pixmap, Stroke,
    Transform,
};

/// Output specification for a staged PWA PNG icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconSpec {
    pub filename: &'static str,
    pub size: u32,
    pub maskable: bool,
}

/// Complete set of raster PNG icons referenced by `manifest.webmanifest` and `index.html`.
pub const PWA_ICON_SPECS: &[IconSpec] = &[
    IconSpec {
        filename: "icon-192.png",
        size: 192,
        maskable: false,
    },
    IconSpec {
        filename: "icon-512.png",
        size: 512,
        maskable: false,
    },
    IconSpec {
        filename: "icon-maskable-512.png",
        size: 512,
        maskable: true,
    },
    IconSpec {
        filename: "apple-touch-icon-180.png",
        size: 180,
        maskable: true,
    },
];

fn bg_dark() -> Color {
    Color::from_rgba8(0x16, 0x1a, 0x22, 0xff)
}
fn card_border() -> Color {
    Color::from_rgba8(0x25, 0x2e, 0x3f, 0xff)
}
fn grid_dot() -> Color {
    Color::from_rgba8(0x2a, 0x33, 0x45, 0xff)
}
fn wire_amber() -> Color {
    Color::from_rgba8(0xe6, 0x9f, 0x50, 0xff)
}
fn pin_gold() -> Color {
    Color::from_rgba8(0xf4, 0xc0, 0x7a, 0xff)
}
fn node_cyan() -> Color {
    Color::from_rgba8(0x4c, 0xc9, 0xf0, 0xff)
}

/// Render FerroSchem's original emblem at `size x size` and encode as PNG bytes.
///
/// When `maskable` is `true`, the background fills the entire canvas edge-to-edge
/// and the foreground emblem scales to an 80% safe zone so adaptive OS masks do
/// not clip wire terminals.
pub fn render_icon_png(size: u32, maskable: bool) -> Result<Vec<u8>, String> {
    if size == 0 {
        return Err("icon size must be positive".to_owned());
    }
    let Some(mut pixmap) = Pixmap::new(size, size) else {
        return Err(format!("failed to allocate {size}x{size} icon pixmap"));
    };

    // Base fill: full-bleed for maskable icons, transparent outside the rounded
    // card for standard launcher icons.
    if maskable {
        pixmap.fill(bg_dark());
    } else {
        pixmap.fill(Color::TRANSPARENT);
        let card_xform = scale_from_512(size, 1.0);
        if let Some(card) = rounded_rect_path(20.0, 20.0, 472.0, 472.0, 96.0) {
            fill_path(&mut pixmap, &card, bg_dark(), card_xform);
            stroke_path(
                &mut pixmap,
                &card,
                card_border(),
                8.0,
                LineCap::Round,
                LineJoin::Round,
                card_xform,
            );
        }
    }

    let emblem_scale = if maskable { 0.80 } else { 1.0 };
    let xform = scale_from_512(size, emblem_scale);

    // Subtle schematic grid dots.
    const GRID_COORDS: &[(f32, f32)] = &[
        (128.0, 128.0),
        (256.0, 128.0),
        (384.0, 128.0),
        (128.0, 256.0),
        (384.0, 256.0),
        (128.0, 384.0),
        (256.0, 384.0),
        (384.0, 384.0),
    ];
    for &(cx, cy) in GRID_COORDS {
        if let Some(dot) = PathBuilder::from_circle(cx, cy, 6.0) {
            fill_path(&mut pixmap, &dot, grid_dot(), xform);
        }
    }

    // Orthogonal Manhattan traces.
    let mut trace_pb = PathBuilder::new();
    trace_pb.move_to(116.0, 256.0);
    trace_pb.line_to(220.0, 256.0);
    trace_pb.move_to(220.0, 256.0);
    trace_pb.line_to(220.0, 152.0);
    trace_pb.line_to(388.0, 152.0);
    trace_pb.move_to(220.0, 256.0);
    trace_pb.line_to(220.0, 360.0);
    trace_pb.line_to(388.0, 360.0);
    if let Some(traces) = trace_pb.finish() {
        stroke_path(
            &mut pixmap,
            &traces,
            wire_amber(),
            24.0,
            LineCap::Round,
            LineJoin::Round,
            xform,
        );
    }

    // Schematic diamond bridge accent on upper branch.
    let mut diamond_pb = PathBuilder::new();
    diamond_pb.move_to(304.0, 118.0);
    diamond_pb.line_to(338.0, 152.0);
    diamond_pb.line_to(304.0, 186.0);
    diamond_pb.line_to(270.0, 152.0);
    diamond_pb.close();
    if let Some(diamond) = diamond_pb.finish() {
        fill_path(&mut pixmap, &diamond, bg_dark(), xform);
        stroke_path(
            &mut pixmap,
            &diamond,
            wire_amber(),
            16.0,
            LineCap::Round,
            LineJoin::Round,
            xform,
        );
    }

    // Terminal pin pads.
    for &(rx, ry) in &[(96.0, 236.0), (368.0, 132.0), (368.0, 340.0)] {
        if let Some(pad) = rounded_rect_path(rx, ry, 40.0, 40.0, 8.0) {
            fill_path(&mut pixmap, &pad, pin_gold(), xform);
            stroke_path(
                &mut pixmap,
                &pad,
                bg_dark(),
                8.0,
                LineCap::Round,
                LineJoin::Round,
                xform,
            );
        }
    }

    // Cyan central junction node with dark inner ring.
    if let Some(outer) = PathBuilder::from_circle(220.0, 256.0, 34.0) {
        fill_path(&mut pixmap, &outer, node_cyan(), xform);
    }
    if let Some(inner) = PathBuilder::from_circle(220.0, 256.0, 14.0) {
        fill_path(&mut pixmap, &inner, bg_dark(), xform);
    }

    pixmap
        .encode_png()
        .map_err(|err| format!("failed to encode PNG icon: {err}"))
}

/// Copy `source_svg` and generate all [`PWA_ICON_SPECS`] PNGs inside `icons_dir`.
pub fn stage_icons(source_svg: &Path, icons_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(icons_dir)
        .map_err(|err| format!("failed to create `{}`: {err}", icons_dir.display()))?;

    let svg_dest = icons_dir.join("icon.svg");
    fs::copy(source_svg, &svg_dest).map_err(|err| {
        format!(
            "failed to copy `{}` to `{}`: {err}",
            source_svg.display(),
            svg_dest.display()
        )
    })?;

    let mut written = vec![svg_dest];
    for spec in PWA_ICON_SPECS {
        let png_bytes = render_icon_png(spec.size, spec.maskable)?;
        let out_path = icons_dir.join(spec.filename);
        fs::write(&out_path, &png_bytes)
            .map_err(|err| format!("failed to write `{}`: {err}", out_path.display()))?;
        written.push(out_path);
    }
    Ok(written)
}

fn scale_from_512(size: u32, inner_scale: f32) -> Transform {
    let base = size as f32 / 512.0;
    let factor = base * inner_scale;
    let margin = (size as f32 * (1.0 - inner_scale)) * 0.5;
    Transform::from_row(factor, 0.0, 0.0, factor, margin, margin)
}

fn fill_path(pixmap: &mut Pixmap, path: &SkiaPath, color: Color, transform: Transform) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, transform, None);
}

fn stroke_path(
    pixmap: &mut Pixmap,
    path: &SkiaPath,
    color: Color,
    width: f32,
    line_cap: LineCap,
    line_join: LineJoin,
    transform: Transform,
) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap,
        line_join,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &paint, &stroke, transform, None);
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<SkiaPath> {
    let r = r.min(w * 0.5).min(h * 0.5);
    let x1 = x + w;
    let y1 = y + h;
    // Approximate a quarter circle with cubic Bezier kappa = 0.55228475.
    let c = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x1 - r, y);
    pb.cubic_to(x1 - r + c, y, x1, y + r - c, x1, y + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + c, x1 - r + c, y1, x1 - r, y1);
    pb.line_to(x + r, y1);
    pb.cubic_to(x + r - c, y1, x, y1 - r + c, x, y1 - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - c, x + r - c, y, x + r, y);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

    #[test]
    fn all_pwa_icon_specs_render_valid_deterministic_pngs() -> Result<(), String> {
        for spec in PWA_ICON_SPECS {
            let first = render_icon_png(spec.size, spec.maskable)?;
            let second = render_icon_png(spec.size, spec.maskable)?;
            assert_eq!(
                first, second,
                "icon {} must be deterministic",
                spec.filename
            );
            assert!(first.len() >= 24, "PNG header too short");
            assert_eq!(&first[..8], &PNG_SIGNATURE);

            let width = u32::from_be_bytes([first[16], first[17], first[18], first[19]]);
            let height = u32::from_be_bytes([first[20], first[21], first[22], first[23]]);
            assert_eq!(width, spec.size);
            assert_eq!(height, spec.size);
        }
        Ok(())
    }
}
