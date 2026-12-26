// SPDX-License-Identifier: GPL-3.0-or-later
//! The LunarWave and LunarLayout marks, from the LunarEDA brand files (`lunarwave.svg`,
//! `lunarlayout.svg` and their small `-favicon.svg` versions), drawn as shapes on their 64x64 grid
//! so they stay sharp at any size and need no image decoder. Colours are the marks' own Gruvbox
//! values, not theme colours: a mark looks the same in every theme.

use egui::epaint::CubicBezierShape;
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke};

use super::icons::IconId;

const LAYOUT_TILE: Color32 = Color32::from_rgb(0xd3, 0x86, 0x9b);
/// The LunarWave tile and its output signal.
const WAVE: Color32 = Color32::from_rgb(0xfa, 0xbd, 0x2f);
const STEP: Color32 = Color32::from_rgb(0xfb, 0xf1, 0xc7);
const INK: Color32 = Color32::from_rgb(0x1d, 0x20, 0x21);

/// Below this many points the detailed marks turn to mush; their bolder favicons are used.
const DETAIL_PX: f32 = 28.0;

/// Paint `icon` if it is a product mark. Returns whether it was.
pub(super) fn paint(painter: &Painter, rect: Rect, icon: IconId) -> bool {
    let side = rect.width().min(rect.height());
    let grid = Grid {
        origin: Pos2::new(rect.center().x - side * 0.5, rect.center().y - side * 0.5),
        scale: side / 64.0,
    };
    match icon {
        IconId::LunarWave => lunarwave(painter, &grid, side),
        IconId::LunarLayout => lunarlayout(painter, &grid, side),
        _ => return false,
    }
    true
}

/// The marks' 64x64 drawing grid placed on screen.
struct Grid {
    origin: Pos2,
    scale: f32,
}

impl Grid {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(
            self.origin.x + x * self.scale,
            self.origin.y + y * self.scale,
        )
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_max(self.p(x, y), self.p(x + w, y + h))
    }

    /// A pen `width` grid units wide, never thinner than a point.
    fn pen(&self, width: f32, color: Color32) -> Stroke {
        Stroke::new((width * self.scale).max(1.0), color)
    }

    fn tile(&self, painter: &Painter, fill: Color32) {
        let rect = self.rect(0.0, 0.0, 64.0, 64.0);
        let round = CornerRadius::same(clamp_u8(14.0 * self.scale));
        painter.rect_filled(rect, round, fill);
    }

    /// A stroked path with round ends and joins, as the SVG draws it.
    fn round_line(&self, painter: &Painter, points: &[(f32, f32)], stroke: Stroke) {
        let mapped: Vec<Pos2> = points.iter().map(|&(x, y)| self.p(x, y)).collect();
        for &at in &mapped {
            painter.circle_filled(at, stroke.width * 0.5, stroke.color);
        }
        painter.add(Shape::line(mapped, stroke));
    }
}

fn clamp_u8(v: f32) -> u8 {
    // A corner radius of a few points; anything else is clamped.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let out = v.round().clamp(0.0, 255.0) as u8;
    out
}

/// A dark moon with an input step and the amplifier output that follows it.
fn lunarwave(painter: &Painter, g: &Grid, side: f32) {
    g.tile(painter, WAVE);
    let small = side < DETAIL_PX;
    let moon = if small { 28.0 } else { 25.0 };
    painter.circle_filled(g.p(32.0, 32.0), moon * g.scale, INK);
    // The amplifier's output behind the input step, both as in the SVG. The small mark is bolder
    // and leaves the end points out.
    let (curve, step, out_pen, in_pen) = if small {
        (
            [
                (23.5, 43.0),
                (33.0, 32.0),
                (37.0, 26.0),
                (42.0, 22.0),
                (51.0, 21.5),
            ],
            [(12.0, 46.0), (20.5, 46.0), (20.5, 16.0), (39.0, 16.0)],
            g.pen(6.4, WAVE),
            g.pen(4.6, STEP),
        )
    } else {
        (
            [
                (25.5, 41.0),
                (32.0, 32.0),
                (36.0, 26.0),
                (40.0, 22.5),
                (48.0, 22.0),
            ],
            [(16.0, 44.0), (23.5, 44.0), (23.5, 20.0), (41.0, 20.0)],
            g.pen(4.4, WAVE),
            g.pen(3.2, STEP),
        )
    };
    let [start, bend, c1, c2, end] = curve;
    g.round_line(painter, &[start, bend], out_pen);
    painter.add(CubicBezierShape::from_points_stroke(
        [bend, c1, c2, end].map(|(x, y)| g.p(x, y)),
        false,
        Color32::TRANSPARENT,
        out_pen,
    ));
    painter.circle_filled(g.p(end.0, end.1), out_pen.width * 0.5, WAVE);
    g.round_line(painter, &step, in_pen);
    if !small {
        painter.circle_filled(g.p(15.5, 44.0), 3.6 * g.scale, STEP);
        painter.circle_filled(g.p(49.0, 22.0), 4.2 * g.scale, WAVE);
    }
}

/// A dark moon with two chip layers and their contacts.
fn lunarlayout(painter: &Painter, g: &Grid, side: f32) {
    g.tile(painter, LAYOUT_TILE);
    let small = side < DETAIL_PX;
    let dot = |x: f32, y: f32, r: f32, color: Color32| {
        painter.circle_filled(g.p(x, y), r * g.scale, color);
    };
    dot(32.0, 32.0, if small { 28.0 } else { 25.0 }, INK);
    let layers = if small {
        [
            (16.0, 15.0, 12.0, 31.0),
            (16.0, 34.0, 34.0, 12.0),
            (35.0, 15.0, 13.0, 13.0),
        ]
    } else {
        [
            (20.0, 17.0, 9.0, 27.0),
            (20.0, 35.0, 29.0, 9.0),
            (35.0, 18.0, 12.0, 12.0),
        ]
    };
    for (x, y, w, h) in layers {
        painter.rect_filled(g.rect(x, y, w, h), 1.5 * g.scale, LAYOUT_TILE);
    }
    if !small {
        dot(24.5, 22.0, 2.2, INK);
        dot(24.5, 39.5, 2.2, INK);
        dot(44.0, 39.5, 2.2, INK);
        dot(41.0, 24.0, 2.8, INK);
    }
}
