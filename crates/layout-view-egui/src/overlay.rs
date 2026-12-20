// SPDX-License-Identifier: GPL-3.0-or-later
//! Canvas overlays: adaptive micrometre grid, origin axes, scale bar, and box-zoom marquee.

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind};
use ferroschem_layout_view::BBox;

use crate::chrome::LayoutViewStyle;

/// Minimum screen pixels between adjacent grid lines.
const MIN_GRID_PX: f64 = 36.0;
/// Maximum number of grid lines drawn along either axis per frame.
const MAX_GRID_LINES: usize = 120;

/// Choose a clean 1-2-5 step size `>= min_step` in micrometres.
#[must_use]
pub fn nice_step(min_step: f64) -> f64 {
    if !min_step.is_finite() || min_step <= 0.0 {
        return 1.0;
    }
    let exp = min_step.log10().floor();
    let base = 10.0_f64.powf(exp);
    let frac = min_step / base;
    let mult = if frac <= 1.0 {
        1.0
    } else if frac <= 2.0 {
        2.0
    } else if frac <= 5.0 {
        5.0
    } else {
        10.0
    };
    mult * base
}

/// Format a length in micrometres using nm / um / mm units.
#[must_use]
pub fn format_um(um: f64) -> String {
    let abs = um.abs();
    if abs > 0.0 && abs < 1.0 {
        let nm = um * 1000.0;
        if (nm - nm.round()).abs() < 1e-3 {
            format!("{nm:.0} nm")
        } else {
            format!("{nm:.1} nm")
        }
    } else if abs >= 1000.0 {
        let mm = um / 1000.0;
        if (mm - mm.round()).abs() < 1e-3 {
            format!("{mm:.0} mm")
        } else {
            format!("{mm:.2} mm")
        }
    } else if (um - um.round()).abs() < 1e-3 {
        format!("{um:.0} um")
    } else if (um * 10.0 - (um * 10.0).round()).abs() < 1e-3 {
        format!("{um:.1} um")
    } else {
        format!("{um:.2} um")
    }
}

/// Paint an adaptive micrometre grid and subtle origin `(0, 0)` axes over `rect`.
pub fn paint_grid(
    painter: &egui::Painter,
    rect: Rect,
    visible_dbu: BBox,
    dbu_um: f64,
    scale_px_per_dbu: f64,
    style: &LayoutViewStyle,
) {
    if !scale_px_per_dbu.is_finite()
        || scale_px_per_dbu <= 0.0
        || !dbu_um.is_finite()
        || dbu_um <= 0.0
    {
        return;
    }
    let px_per_um = scale_px_per_dbu / dbu_um;
    if !px_per_um.is_finite() || px_per_um <= 0.0 {
        return;
    }
    let step_um = nice_step(MIN_GRID_PX / px_per_um);
    let step_dbu = step_um / dbu_um;
    if !step_dbu.is_finite() || step_dbu <= 0.0 {
        return;
    }

    let cx = f64::from(rect.center().x);
    let cy = f64::from(rect.center().y);
    let mid_x = (visible_dbu.x0 + visible_dbu.x1) * 0.5;
    let mid_y = (visible_dbu.y0 + visible_dbu.y1) * 0.5;
    let to_sx = |x: f64| {
        #[allow(clippy::cast_possible_truncation)]
        let sx = (cx + (x - mid_x) * scale_px_per_dbu) as f32;
        sx
    };
    let to_sy = |y: f64| {
        #[allow(clippy::cast_possible_truncation)]
        let sy = (cy - (y - mid_y) * scale_px_per_dbu) as f32;
        sy
    };

    let grid_stroke = Stroke::new(1.0_f32, style.grid);
    let first_x = (visible_dbu.x0 / step_dbu).ceil();
    let last_x = (visible_dbu.x1 / step_dbu).floor();
    if (last_x - first_x) >= 0.0 && (last_x - first_x) <= MAX_GRID_LINES as f64 {
        let mut gx = first_x;
        while gx <= last_x {
            let sx = to_sx(gx * step_dbu);
            painter.line_segment(
                [Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())],
                grid_stroke,
            );
            gx += 1.0;
        }
    }

    let first_y = (visible_dbu.y0 / step_dbu).ceil();
    let last_y = (visible_dbu.y1 / step_dbu).floor();
    if (last_y - first_y) >= 0.0 && (last_y - first_y) <= MAX_GRID_LINES as f64 {
        let mut gy = first_y;
        while gy <= last_y {
            let sy = to_sy(gy * step_dbu);
            painter.line_segment(
                [Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)],
                grid_stroke,
            );
            gy += 1.0;
        }
    }

    // Origin axes when in view.
    let axis_stroke = Stroke::new(1.0_f32, style.axis);
    if visible_dbu.x0 <= 0.0 && visible_dbu.x1 >= 0.0 {
        let sx = to_sx(0.0);
        painter.line_segment(
            [Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())],
            axis_stroke,
        );
    }
    if visible_dbu.y0 <= 0.0 && visible_dbu.y1 >= 0.0 {
        let sy = to_sy(0.0);
        painter.line_segment(
            [Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)],
            axis_stroke,
        );
    }
}

/// Paint a compact scale bar in the bottom-left corner of `rect`.
pub fn paint_scale_bar(
    painter: &egui::Painter,
    rect: Rect,
    dbu_um: f64,
    scale_px_per_dbu: f64,
    style: &LayoutViewStyle,
) {
    if rect.width() < 120.0
        || rect.height() < 60.0
        || !scale_px_per_dbu.is_finite()
        || scale_px_per_dbu <= 0.0
        || !dbu_um.is_finite()
        || dbu_um <= 0.0
    {
        return;
    }
    let px_per_um = scale_px_per_dbu / dbu_um;
    if !px_per_um.is_finite() || px_per_um <= 0.0 {
        return;
    }
    let target_px = 72.0_f64.min(f64::from(rect.width()) * 0.25);
    let len_um = nice_step(target_px / px_per_um);
    #[allow(clippy::cast_possible_truncation)]
    let bar_px = (len_um * px_per_um) as f32;
    if !bar_px.is_finite() || bar_px < 16.0 || bar_px > rect.width() * 0.45 {
        return;
    }

    let pad = 12.0_f32;
    let y = rect.bottom() - pad;
    let x0 = rect.left() + pad;
    let x1 = x0 + bar_px;
    let bg = Color32::from_rgba_unmultiplied(
        style.background.r(),
        style.background.g(),
        style.background.b(),
        200,
    );
    let pill = Rect::from_min_max(Pos2::new(x0 - 6.0, y - 20.0), Pos2::new(x1 + 6.0, y + 5.0));
    painter.rect_filled(pill, 4.0, bg);

    let stroke = Stroke::new(1.5_f32, style.text_muted);
    painter.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], stroke);
    painter.line_segment([Pos2::new(x0, y - 4.0), Pos2::new(x0, y + 1.0)], stroke);
    painter.line_segment([Pos2::new(x1, y - 4.0), Pos2::new(x1, y + 1.0)], stroke);
    painter.text(
        Pos2::new((x0 + x1) * 0.5, y - 6.0),
        Align2::CENTER_BOTTOM,
        format_um(len_um),
        FontId::monospace(10.5),
        style.text_muted,
    );
}

/// Paint an active box-zoom selection rectangle.
pub fn paint_box_zoom(painter: &egui::Painter, start: Pos2, end: Pos2, style: &LayoutViewStyle) {
    let r = Rect::from_two_pos(start, end);
    let fill =
        Color32::from_rgba_unmultiplied(style.accent.r(), style.accent.g(), style.accent.b(), 28);
    painter.rect_filled(r, 0.0, fill);
    painter.rect_stroke(
        r,
        0.0,
        Stroke::new(1.5_f32, style.accent),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_step_picks_clean_1_2_5_values() {
        assert!((nice_step(0.08) - 0.1).abs() < 1e-12);
        assert!((nice_step(0.15) - 0.2).abs() < 1e-12);
        assert!((nice_step(0.35) - 0.5).abs() < 1e-12);
        assert!((nice_step(7.0) - 10.0).abs() < 1e-12);
    }

    #[test]
    fn format_um_scales_across_nm_um_mm() {
        assert_eq!(format_um(0.2), "200 nm");
        assert_eq!(format_um(5.0), "5 um");
        assert_eq!(format_um(2.5), "2.5 um");
        assert_eq!(format_um(1500.0), "1.50 mm");
    }
}
