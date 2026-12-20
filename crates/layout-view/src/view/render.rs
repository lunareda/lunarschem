// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of a layout, as SVG text or PNG bytes.

use std::fmt::Write as _;

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke};

use crate::LayoutError;
use crate::display::{DisplayItem, DisplayList};
use crate::lyp::{LayerStyle, StipplePattern};
use crate::lyrdb::MarkerShape;
use crate::model::{BBox, LayerId, Layout};

pub const MAX_IMAGE_SIDE: u32 = 8192;

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub width: u32,
    pub height: u32,
    /// What to fit into the picture, in database units; `None` shows the whole cell.
    pub view: Option<BBox>,
    /// Colours and drawing order from a `.lyp` file. Layers without one get a colour of their own.
    pub styles: Vec<LayerStyle>,
    /// Violations to draw on top, in database units.
    pub markers: Vec<MarkerShape>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            width: 1200,
            height: 900,
            view: None,
            styles: Vec::new(),
            markers: Vec::new(),
        }
    }
}

const BACKGROUND: [u8; 3] = [0x14, 0x16, 0x1a];
const MARKER: [u8; 3] = [0xff, 0x4d, 0x4d];

/// Maps database units to pixels. Layout y grows upwards, image y downwards.
struct View {
    scale: f64,
    x0: f64,
    y1: f64,
    pad_x: f64,
    pad_y: f64,
}

impl View {
    fn new(list: &DisplayList, o: &RenderOptions) -> Result<Self, LayoutError> {
        if o.width == 0 || o.height == 0 || o.width > MAX_IMAGE_SIDE || o.height > MAX_IMAGE_SIDE {
            return Err(LayoutError::Render(format!(
                "image size must be 1 to {MAX_IMAGE_SIDE} pixels"
            )));
        }
        let b = o
            .view
            .or(list.bbox)
            .ok_or_else(|| LayoutError::Render("the cell is empty".to_owned()))?;
        let (w, h) = (f64::from(o.width), f64::from(o.height));
        let (bw, bh) = (b.width().max(1.0), b.height().max(1.0));
        let scale = (w / bw).min(h / bh) * 0.95;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(LayoutError::Render("the view has no size".to_owned()));
        }
        Ok(Self {
            scale,
            x0: b.x0,
            y1: b.y1,
            pad_x: (w - b.width() * scale) / 2.0,
            pad_y: (h - b.height() * scale) / 2.0,
        })
    }

    fn map(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            (x - self.x0) * self.scale + self.pad_x,
            (self.y1 - y) * self.scale + self.pad_y,
        )
    }
}

/// How one layer is drawn: where in the stack, in which colour and stipple, and whether at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerLook {
    /// Layers with a lower order are drawn first, under the others.
    pub order: usize,
    pub color: [u8; 3],
    pub frame_color: [u8; 3],
    pub stipple: StipplePattern,
    /// The layer properties file shows it by default.
    pub visible: bool,
}

/// How every layer of `layout` is drawn, by [`crate::LayerId`]: the colours, stipple, and order
/// of the layer properties `styles` where they name the layer, a colour of its own otherwise.
#[must_use]
pub fn layer_looks(layout: &Layout, styles: &[LayerStyle]) -> Vec<LayerLook> {
    layout
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let found = l
                .gds
                .and_then(|(n, d)| styles.iter().position(|s| s.layer == n && s.datatype == d));
            match found.and_then(|p| Some((p, styles.get(p)?))) {
                Some((p, s)) => {
                    let color = s.color.unwrap_or_else(|| own_color(i));
                    LayerLook {
                        order: p,
                        color,
                        frame_color: s.frame_color.unwrap_or(color),
                        stipple: s.stipple,
                        visible: s.visible,
                    }
                }
                None => {
                    let color = own_color(i);
                    LayerLook {
                        order: styles.len() + i,
                        color,
                        frame_color: color,
                        stipple: StipplePattern::Solid,
                        visible: true,
                    }
                }
            }
        })
        .collect()
}

/// Drawing order and colour of every layer.
fn layer_look(layout: &Layout, styles: &[LayerStyle]) -> Vec<(usize, [u8; 3], bool)> {
    layer_looks(layout, styles)
        .into_iter()
        .map(|l| (l.order, l.color, l.visible))
        .collect()
}

/// Colours spread around the colour wheel by the golden angle, so neighbours differ.
fn own_color(i: usize) -> [u8; 3] {
    let hue = u16::try_from(i % 360).unwrap_or(0);
    let h = (f64::from(hue) * 137.508).rem_euclid(360.0) / 60.0;
    let x = 1.0 - (h.rem_euclid(2.0) - 1.0).abs();
    let (r, g, b) = match h {
        h if h < 1.0 => (1.0, x, 0.0),
        h if h < 2.0 => (x, 1.0, 0.0),
        h if h < 3.0 => (0.0, 1.0, x),
        h if h < 4.0 => (0.0, x, 1.0),
        h if h < 5.0 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 70 to 245
    let byte = |v: f64| (70.0 + v * 175.0) as u8;
    [byte(r), byte(g), byte(b)]
}

/// Items in drawing order: layers low in the list are drawn first.
fn ordered<'a>(
    list: &'a DisplayList,
    look: &[(usize, [u8; 3], bool)],
) -> Vec<(&'a DisplayItem, [u8; 3])> {
    let of = |id: &LayerId| look.get(id.0 as usize).copied();
    let mut out: Vec<(usize, &DisplayItem, [u8; 3])> = list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::CellBox(_) => Some((usize::MAX, item, [0x80, 0x86, 0x90])),
            DisplayItem::Polygon { layer, .. } | DisplayItem::Text { layer, .. } => of(layer)
                .filter(|l| l.2)
                .map(|(order, color, _)| (order, item, color)),
        })
        .collect();
    out.sort_by_key(|(order, _, _)| std::cmp::Reverse(*order));
    out.into_iter().map(|(_, i, c)| (i, c)).collect()
}

fn corners(b: &BBox) -> [(f64, f64); 4] {
    [(b.x0, b.y0), (b.x1, b.y0), (b.x1, b.y1), (b.x0, b.y1)]
}

/// Draw as PNG. Text is left out; use SVG for names.
///
/// # Errors
/// [`LayoutError::Render`] for an empty cell or an impossible image size.
pub fn render_png(
    layout: &Layout,
    list: &DisplayList,
    options: &RenderOptions,
) -> Result<Vec<u8>, LayoutError> {
    let view = View::new(list, options)?;
    let look = layer_look(layout, &options.styles);
    let mut map = Pixmap::new(options.width, options.height)
        .ok_or_else(|| LayoutError::Render("image is too large".to_owned()))?;
    let [r, g, b] = BACKGROUND;
    map.fill(Color::from_rgba8(r, g, b, 255));
    let limit = f64::from(MAX_IMAGE_SIDE) * 4.0;
    let outline = |points: &[(f64, f64)], close: bool| {
        let mut pb = PathBuilder::new();
        for (i, p) in points.iter().enumerate() {
            let (x, y) = view.map(*p);
            // Far outside the picture, positions no longer matter, only that they stay finite.
            #[allow(clippy::cast_possible_truncation)]
            let (x, y) = (x.clamp(-limit, limit) as f32, y.clamp(-limit, limit) as f32);
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if close {
            pb.close();
        }
        pb.finish()
    };
    let paint = |[r, g, b]: [u8; 3], alpha: u8| {
        let mut p = Paint::default();
        p.set_color_rgba8(r, g, b, alpha);
        p
    };
    let same = tiny_skia::Transform::identity();
    let thin = Stroke {
        width: 0.8,
        ..Stroke::default()
    };
    for (item, color) in ordered(list, &look) {
        match item {
            DisplayItem::Polygon { points, .. } => {
                if let Some(path) = outline(points, true) {
                    map.fill_path(&path, &paint(color, 90), FillRule::Winding, same, None);
                    map.stroke_path(&path, &paint(color, 200), &thin, same, None);
                }
            }
            DisplayItem::CellBox(b) => {
                if let Some(path) = outline(&corners(b), true) {
                    map.stroke_path(&path, &paint(color, 160), &thin, same, None);
                }
            }
            DisplayItem::Text { .. } => {}
        }
    }
    let bold = Stroke {
        width: 2.0,
        ..Stroke::default()
    };
    for marker in &options.markers {
        let lines: Vec<(Vec<(f64, f64)>, bool)> = match marker {
            MarkerShape::Polygon(p) => vec![(p.clone(), true)],
            MarkerShape::Edges(e) => e.iter().map(|l| (l.to_vec(), false)).collect(),
            MarkerShape::Note(_) => Vec::new(),
        };
        for (points, close) in lines {
            if let Some(path) = outline(&points, close) {
                map.stroke_path(&path, &paint(MARKER, 255), &bold, same, None);
            }
        }
    }
    map.encode_png()
        .map_err(|e| LayoutError::Render(e.to_string()))
}

/// Draw as SVG.
///
/// # Errors
/// As [`render_png`].
pub fn render_svg(
    layout: &Layout,
    list: &DisplayList,
    options: &RenderOptions,
) -> Result<String, LayoutError> {
    let view = View::new(list, options)?;
    let look = layer_look(layout, &options.styles);
    let (w, h) = (options.width, options.height);
    let hex = |[r, g, b]: [u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
    let points = |p: &[(f64, f64)]| {
        let mut s = String::new();
        for q in p {
            let (x, y) = view.map(*q);
            let _ = write!(s, "{x:.2},{y:.2} ");
        }
        s.truncate(s.trim_end().len());
        s
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n<rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/>",
        hex(BACKGROUND)
    );
    for (item, color) in ordered(list, &look) {
        let color = hex(color);
        let _ = match item {
            DisplayItem::Polygon { points: p, .. } => writeln!(
                out,
                "<polygon points=\"{}\" fill=\"{color}\" fill-opacity=\"0.35\" stroke=\"{color}\" stroke-width=\"0.8\"/>",
                points(p)
            ),
            DisplayItem::CellBox(b) => writeln!(
                out,
                "<polygon points=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"0.8\"/>",
                points(&corners(b))
            ),
            DisplayItem::Text { at, text, .. } => {
                let (x, y) = view.map(*at);
                writeln!(
                    out,
                    "<text x=\"{x:.2}\" y=\"{y:.2}\" fill=\"{color}\" font-family=\"monospace\" font-size=\"11\">{}</text>",
                    escape(text)
                )
            }
        };
    }
    let mark = hex(MARKER);
    for marker in &options.markers {
        match marker {
            MarkerShape::Polygon(p) => {
                let _ = writeln!(
                    out,
                    "<polygon points=\"{}\" fill=\"none\" stroke=\"{mark}\" stroke-width=\"2\"/>",
                    points(p)
                );
            }
            MarkerShape::Edges(edges) => {
                for e in edges {
                    let _ = writeln!(
                        out,
                        "<polyline points=\"{}\" fill=\"none\" stroke=\"{mark}\" stroke-width=\"2\"/>",
                        points(e)
                    );
                }
            }
            MarkerShape::Note(_) => {}
        }
    }
    out.push_str("</svg>\n");
    Ok(out)
}

/// Text for XML, without the control characters XML does not allow.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
