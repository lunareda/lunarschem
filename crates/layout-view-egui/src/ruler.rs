// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive point-to-point distance rulers with vertex/edge snapping.

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};

use crate::chrome::LayoutViewStyle;
use crate::overlay::format_um;

/// Maximum number of persistent rulers kept on the canvas.
const MAX_RULERS: usize = 64;

/// A single ruler measurement between two points in database units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ruler {
    pub a: (f64, f64),
    pub b: (f64, f64),
}

/// Interactive ruler tool state kept inside [`crate::LayoutViewState`].
#[derive(Debug, Clone, Default)]
pub struct RulerState {
    /// Whether primary-click places ruler endpoints instead of selecting shapes.
    pub active: bool,
    /// Anchor point of a ruler currently being placed, in database units.
    pub draft_start: Option<(f64, f64)>,
    /// Completed rulers kept on screen until cleared.
    pub rulers: Vec<Ruler>,
}

impl RulerState {
    /// Remove all placed rulers and cancel any in-progress ruler.
    pub fn clear(&mut self) {
        self.draft_start = None;
        self.rulers.clear();
    }

    /// Append a completed ruler, dropping the oldest if the cap is reached.
    pub fn push(&mut self, a: (f64, f64), b: (f64, f64)) {
        if self.rulers.len() >= MAX_RULERS {
            self.rulers.remove(0);
        }
        self.rulers.push(Ruler { a, b });
    }
}

/// Format a ruler's Euclidean distance and axis deltas in micrometres.
#[must_use]
pub fn format_ruler_label(a: (f64, f64), b: (f64, f64), dbu_um: f64) -> String {
    let dx = (b.0 - a.0).abs() * dbu_um;
    let dy = (b.1 - a.1).abs() * dbu_um;
    let d = dx.hypot(dy);
    if dx < 1e-6 || dy < 1e-6 {
        format_um(d)
    } else {
        format!(
            "{}  (dx {}, dy {})",
            format_um(d),
            format_um(dx),
            format_um(dy)
        )
    }
}

/// Paint all saved rulers, an optional in-progress draft ruler, and an active snap marker.
pub fn paint_rulers<F>(
    painter: &egui::Painter,
    to_screen: F,
    dbu_um: f64,
    style: &LayoutViewStyle,
    rulers: &RulerState,
    draft_end: Option<(f64, f64)>,
    snap_preview: Option<(f64, f64)>,
) where
    F: Fn((f64, f64)) -> Pos2,
{
    for ruler in &rulers.rulers {
        paint_one_ruler(painter, &to_screen, ruler.a, ruler.b, dbu_um, style);
    }
    if let (Some(a), Some(b)) = (rulers.draft_start, draft_end) {
        paint_one_ruler(painter, &to_screen, a, b, dbu_um, style);
    }
    if rulers.active
        && let Some(pt) = snap_preview
    {
        let p = to_screen(pt);
        painter.circle_stroke(p, 5.0_f32, Stroke::new(1.5_f32, style.accent));
    }
}

fn paint_one_ruler<F>(
    painter: &egui::Painter,
    to_screen: &F,
    a: (f64, f64),
    b: (f64, f64),
    dbu_um: f64,
    style: &LayoutViewStyle,
) where
    F: Fn((f64, f64)) -> Pos2,
{
    let pa = to_screen(a);
    let pb = to_screen(b);
    let stroke = Stroke::new(1.5_f32, style.accent);
    painter.line_segment([pa, pb], stroke);

    let dir = pb - pa;
    let len = dir.length();
    let perp = if len > 1e-3 {
        Vec2::new(-dir.y / len, dir.x / len) * 5.0_f32
    } else {
        Vec2::new(0.0_f32, 5.0_f32)
    };
    painter.line_segment([pa - perp, pa + perp], stroke);
    painter.line_segment([pb - perp, pb + perp], stroke);

    let mid = Pos2::new((pa.x + pb.x) * 0.5_f32, (pa.y + pb.y) * 0.5_f32);
    let label = format_ruler_label(a, b, dbu_um);
    let font = FontId::monospace(10.5_f32);
    let galley = painter.layout_no_wrap(label, font, style.accent);
    let size = galley.size();
    let box_center = mid - Vec2::new(0.0_f32, size.y * 0.5_f32 + 6.0_f32);
    let pill = Rect::from_center_size(box_center, size + Vec2::new(10.0_f32, 4.0_f32));
    let bg = Color32::from_rgba_unmultiplied(
        style.background.r(),
        style.background.g(),
        style.background.b(),
        215,
    );
    painter.rect_filled(pill, 4.0_f32, bg);
    painter.galley(
        Align2::CENTER_CENTER.anchor_size(box_center, size).min,
        galley,
        style.accent,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruler_label_omits_deltas_for_orthogonal_segments() {
        assert_eq!(
            format_ruler_label((0.0, 0.0), (500.0, 0.0), 0.001),
            "500 nm"
        );
        assert_eq!(
            format_ruler_label((0.0, 0.0), (3000.0, 4000.0), 0.001),
            "5 um  (dx 3 um, dy 4 um)"
        );
    }
}
