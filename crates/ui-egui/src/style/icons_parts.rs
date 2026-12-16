// SPDX-License-Identifier: GPL-3.0-or-later
//! Icons for the quick bar's parts, power, labels, zoom and settings, drawn on
//! the same 16x16 grid with the same stroke as [`super::icons`].

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};

use super::icons::IconId;

/// Paint `icon` if it is one of this file's. Returns whether it was.
pub(super) fn paint(painter: &Painter, rect: Rect, icon: IconId, color: Color32) -> bool {
    let side = rect.width().min(rect.height());
    let scale = side / 16.0;
    let origin = Pos2::new(rect.center().x - side * 0.5, rect.center().y - side * 0.5);
    let p = |x: f32, y: f32| Pos2::new(origin.x + x * scale, origin.y + y * scale);
    let stroke = Stroke::new((1.5 * scale).clamp(1.0, 2.5), color);
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([p(a.0, a.1), p(b.0, b.1)], stroke);
    };
    let poly = |pts: &[(f32, f32)]| {
        let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(Shape::line(mapped, stroke));
    };
    let mos = |gate_arrow_in: bool| {
        line((2.0, 8.0), (6.0, 8.0));
        line((6.0, 4.5), (6.0, 11.5));
        line((8.0, 4.0), (8.0, 12.0));
        poly(&[(8.0, 5.0), (12.0, 5.0), (12.0, 2.0)]);
        poly(&[(8.0, 11.0), (12.0, 11.0), (12.0, 14.0)]);
        if gate_arrow_in {
            poly(&[(9.5, 9.5), (11.5, 11.0), (9.5, 12.5)]);
        } else {
            painter.circle_stroke(p(4.6, 8.0), 1.1 * scale, stroke);
        }
    };
    match icon {
        IconId::Resistor => {
            line((1.5, 8.0), (3.5, 8.0));
            poly(&[
                (3.5, 8.0),
                (4.5, 5.5),
                (6.0, 10.5),
                (7.5, 5.5),
                (9.0, 10.5),
                (10.5, 5.5),
                (11.5, 8.0),
            ]);
            line((11.5, 8.0), (14.5, 8.0));
        }
        IconId::Capacitor => {
            line((1.5, 8.0), (6.5, 8.0));
            line((6.5, 3.5), (6.5, 12.5));
            line((9.5, 3.5), (9.5, 12.5));
            line((9.5, 8.0), (14.5, 8.0));
        }
        IconId::Inductor => {
            line((1.0, 9.0), (2.5, 9.0));
            for i in 0..4 {
                let cx = 4.0 + i as f32 * 2.7;
                let pts: Vec<(f32, f32)> = (0..=8)
                    .map(|k| {
                        let a = std::f32::consts::PI * (1.0 - k as f32 / 8.0);
                        (cx + 1.35 * a.cos(), 9.0 - 2.6 * a.sin())
                    })
                    .collect();
                poly(&pts);
            }
            line((13.3, 9.0), (15.0, 9.0));
        }
        IconId::Diode => {
            line((1.5, 8.0), (5.0, 8.0));
            poly(&[(5.0, 4.5), (10.0, 8.0), (5.0, 11.5), (5.0, 4.5)]);
            line((10.0, 4.5), (10.0, 11.5));
            line((10.0, 8.0), (14.5, 8.0));
        }
        IconId::Nmos => mos(true),
        IconId::Pmos => mos(false),
        IconId::Npn => {
            painter.circle_stroke(p(8.5, 8.0), 6.0 * scale, stroke);
            line((2.0, 8.0), (6.5, 8.0));
            line((6.5, 4.5), (6.5, 11.5));
            poly(&[(6.5, 6.5), (11.0, 3.5), (11.0, 1.5)]);
            poly(&[(6.5, 9.5), (11.0, 12.5), (11.0, 14.5)]);
            poly(&[(9.0, 12.6), (11.0, 12.5), (10.4, 10.6)]);
        }
        IconId::Ground => {
            line((8.0, 2.0), (8.0, 8.0));
            line((3.0, 8.0), (13.0, 8.0));
            line((5.0, 10.5), (11.0, 10.5));
            line((7.0, 13.0), (9.0, 13.0));
        }
        IconId::Supply => {
            line((8.0, 14.0), (8.0, 5.0));
            line((3.5, 5.0), (12.5, 5.0));
            poly(&[(6.0, 3.5), (8.0, 1.5), (10.0, 3.5)]);
        }
        IconId::VSource => {
            line((8.0, 1.5), (8.0, 3.5));
            line((8.0, 12.5), (8.0, 14.5));
            painter.circle_stroke(p(8.0, 8.0), 4.5 * scale, stroke);
            // + near top inside circle, - near bottom
            line((6.5, 6.2), (9.5, 6.2));
            line((8.0, 4.7), (8.0, 7.7));
            line((6.5, 10.2), (9.5, 10.2));
        }
        IconId::Port => {
            poly(&[
                (2.0, 5.0),
                (10.0, 5.0),
                (13.5, 8.0),
                (10.0, 11.0),
                (2.0, 11.0),
                (2.0, 5.0),
            ]);
            line((13.5, 8.0), (15.0, 8.0));
        }
        IconId::NetLabel => {
            line((1.5, 12.0), (14.5, 12.0));
            poly(&[(4.0, 9.5), (4.0, 4.0), (12.0, 4.0), (12.0, 9.5)]);
            line((6.0, 7.0), (10.0, 7.0));
        }
        IconId::ZoomIn | IconId::ZoomOut => {
            painter.circle_stroke(p(7.0, 7.0), 4.5 * scale, stroke);
            line((10.3, 10.3), (14.0, 14.0));
            line((5.0, 7.0), (9.0, 7.0));
            if icon == IconId::ZoomIn {
                line((7.0, 5.0), (7.0, 9.0));
            }
        }
        IconId::Gear => {
            painter.circle_stroke(p(8.0, 8.0), 2.2 * scale, stroke);
            painter.circle_stroke(p(8.0, 8.0), 4.6 * scale, stroke);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let (s, c) = a.sin_cos();
                line(
                    (8.0 + 4.6 * c, 8.0 + 4.6 * s),
                    (8.0 + 6.5 * c, 8.0 + 6.5 * s),
                );
            }
        }
        IconId::Duplicate => {
            poly(&[
                (5.5, 5.5),
                (13.5, 5.5),
                (13.5, 13.5),
                (5.5, 13.5),
                (5.5, 5.5),
            ]);
            poly(&[(2.5, 10.5), (2.5, 2.5), (10.5, 2.5)]);
            line((9.5, 7.5), (9.5, 11.5));
            line((7.5, 9.5), (11.5, 9.5));
        }
        IconId::Cursors => {
            // Two vertical cursors over a trace.
            line((5.0, 2.0), (5.0, 14.0));
            line((11.0, 2.0), (11.0, 14.0));
            poly(&[
                (1.5, 11.0),
                (5.0, 7.0),
                (8.0, 9.5),
                (11.0, 5.0),
                (14.5, 7.5),
            ]);
        }
        IconId::Ruler => {
            poly(&[
                (2.0, 11.5),
                (11.5, 2.0),
                (14.0, 4.5),
                (4.5, 14.0),
                (2.0, 11.5),
            ]);
            line((5.0, 8.5), (6.5, 10.0));
            line((7.5, 6.0), (9.0, 7.5));
            line((10.0, 3.5), (11.5, 5.0));
        }
        IconId::Spectrum => {
            line((2.5, 13.5), (13.5, 13.5));
            line((4.0, 13.5), (4.0, 4.0));
            line((7.0, 13.5), (7.0, 8.0));
            line((10.0, 13.5), (10.0, 10.0));
            line((13.0, 13.5), (13.0, 11.5));
        }
        IconId::Note => {
            poly(&[
                (2.5, 3.0),
                (13.5, 3.0),
                (13.5, 10.5),
                (7.5, 10.5),
                (4.5, 13.5),
                (4.5, 10.5),
                (2.5, 10.5),
                (2.5, 3.0),
            ]);
            line((5.0, 6.0), (11.0, 6.0));
            line((5.0, 8.0), (9.0, 8.0));
        }
        _ => return false,
    }
    true
}
