// SPDX-License-Identifier: GPL-3.0-or-later
//! The FerroSignal and FerroLayout marks, from the FerroMicro brand files (`ferrosignal.svg`,
//! `ferrolayout.svg` and its small `ferrolayout-favicon.svg`), drawn as shapes on their 64x64 grid
//! so they stay sharp at any size and need no image decoder. Colours are the marks' own Gruvbox
//! values, not theme colours: a mark looks the same in every theme.

use egui::epaint::QuadraticBezierShape;
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke};

use super::icons::IconId;

const LAYOUT_TILE: Color32 = Color32::from_rgb(0xd3, 0x86, 0x9b);
const WAVE_TILE: Color32 = Color32::from_rgb(0xfa, 0xbd, 0x2f);
const INK: Color32 = Color32::from_rgb(0x1d, 0x20, 0x21);

/// Below this many points the detailed FerroLayout mark turns to mush; its favicon is used.
const DETAIL_PX: f32 = 28.0;

/// Paint `icon` if it is a product mark. Returns whether it was.
pub(super) fn paint(painter: &Painter, rect: Rect, icon: IconId) -> bool {
    let side = rect.width().min(rect.height());
    let grid = Grid {
        origin: Pos2::new(rect.center().x - side * 0.5, rect.center().y - side * 0.5),
        scale: side / 64.0,
    };
    match icon {
        IconId::FerroSignal => ferrosignal(painter, &grid, side),
        IconId::FerroLayout => ferrolayout(painter, &grid, side),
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

/// A yellow tile with a dark F whose top bar is a sine wave and whose middle bar is an arrow.
fn ferrosignal(painter: &Painter, g: &Grid, side: f32) {
    g.tile(painter, WAVE_TILE);
    if side >= DETAIL_PX {
        faint_grid(painter, g);
    }
    let thin = g.pen(4.5, INK);
    g.round_line(painter, &[(13.0, 32.0), (21.0, 32.0)], thin);
    g.round_line(painter, &[(21.0, 20.0), (21.0, 44.0)], thin);
    g.round_line(painter, &[(29.0, 14.0), (29.0, 50.0)], g.pen(5.5, INK));
    g.round_line(painter, &[(29.0, 34.0), (45.0, 34.0)], thin);
    // `M29 18 Q32.5 9 36 18 T43 18 T50 18`: each `T` mirrors the last control point.
    for [a, c, b] in [
        [(29.0, 18.0), (32.5, 9.0), (36.0, 18.0)],
        [(36.0, 18.0), (39.5, 27.0), (43.0, 18.0)],
        [(43.0, 18.0), (46.5, 9.0), (50.0, 18.0)],
    ] {
        painter.add(QuadraticBezierShape::from_points_stroke(
            [g.p(a.0, a.1), g.p(c.0, c.1), g.p(b.0, b.1)],
            false,
            Color32::TRANSPARENT,
            thin,
        ));
    }
    painter.circle_filled(g.p(50.0, 18.0), thin.width * 0.5, INK);
    painter.add(Shape::convex_polygon(
        vec![g.p(31.0, 34.0), g.p(38.0, 30.0), g.p(38.0, 38.0)],
        INK,
        Stroke::NONE,
    ));
}

/// The thin grid behind a mark.
fn faint_grid(painter: &Painter, g: &Grid) {
    let faint = g.pen(1.0, INK.gamma_multiply(0.22));
    for x in [13.0, 29.0, 45.0] {
        painter.line_segment([g.p(x, 3.0), g.p(x, 61.0)], faint);
    }
    for y in [18.0, 34.0, 50.0] {
        painter.line_segment([g.p(3.0, y), g.p(61.0, y)], faint);
    }
}

/// A transistor layout drawn as an F: the column with two metal bars, the gate across it, and
/// three contacts.
fn ferrolayout(painter: &Painter, g: &Grid, side: f32) {
    g.tile(painter, LAYOUT_TILE);
    let fill = |x: f32, y: f32, w: f32, h: f32, color: Color32| {
        painter.rect_filled(g.rect(x, y, w, h), 0.0, color);
    };
    if side < DETAIL_PX {
        fill(24.0, 10.0, 10.0, 44.0, INK);
        fill(10.0, 24.0, 14.0, 5.0, INK);
        fill(34.0, 12.0, 20.0, 9.0, INK);
        fill(34.0, 31.0, 12.0, 8.0, INK);
        return;
    }
    faint_grid(painter, g);
    fill(24.0, 12.0, 10.0, 40.0, INK);
    fill(24.0, 12.0, 29.0, 10.0, INK);
    fill(24.0, 30.0, 23.0, 10.0, INK);
    // The gate, set off by a gap in the tile's colour.
    fill(8.4, 18.4, 13.2, 15.2, LAYOUT_TILE);
    fill(8.4, 22.4, 32.2, 7.2, LAYOUT_TILE);
    fill(10.0, 20.0, 10.0, 12.0, INK);
    fill(10.0, 24.0, 29.0, 4.0, INK);
    let pen = g.pen(1.7, LAYOUT_TILE);
    for (x, y) in [(26.0, 14.0), (26.0, 32.0), (12.0, 23.0)] {
        painter.line_segment([g.p(x, y), g.p(x + 6.0, y + 6.0)], pen);
        painter.line_segment([g.p(x + 6.0, y), g.p(x, y + 6.0)], pen);
    }
}
