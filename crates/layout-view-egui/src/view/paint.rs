// SPDX-License-Identifier: GPL-3.0-or-later
//! Painting the cached layer meshes, cell boxes, labels and DRC markers of the layout view.

use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Context, Pos2, Rect, Shape, Stroke, StrokeKind};
use ferroschem_layout_view::{LayerId, MarkerShape};

use super::{LayoutView, LayoutViewState, MAX_LABELS, MAX_OUTLINES, MIN_MARKER_PX};

/// Canvas area, in square points, for each label shown.
const LABEL_AREA_PX: f32 = 150.0 * 70.0;
/// Clear space kept to each side of a label.
const LABEL_GAP_PX: f32 = 16.0;
/// A label with the same text as one this near is left out.
const LABEL_REPEAT_PX: f32 = 260.0;
use crate::look::{Fill, Outline};
use crate::stipple::{STIPPLE_TILE_PX, StippleAtlas};
use crate::tess::Tessellated;

/// Contacts smaller than this many pixels get no cross: it would only be a blot.
const MIN_CROSS_PX: f32 = 7.0;

fn faded([r, g, b]: [u8; 3], alpha: u8, weight: f32) -> Color32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=255 by the clamp
    let a = (f32::from(alpha) * weight.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

impl LayoutView<'_> {
    /// Paint the cached meshes. `weight` says how strongly each layer shows, for focus and net
    /// highlighting.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_shapes(
        &self,
        ctx: &Context,
        painter: &egui::Painter,
        rect: Rect,
        center: (f64, f64),
        scale: f64,
        stipples: &mut StippleAtlas,
        tess: &Tessellated,
        weight: &dyn Fn(LayerId) -> f32,
    ) {
        #[allow(clippy::cast_possible_truncation)] // screen pixels
        let (ax, ay, s) = (
            (f64::from(rect.center().x) + (tess.origin.0 - center.0) * scale) as f32,
            (f64::from(rect.center().y) - (tess.origin.1 - center.1) * scale) as f32,
            scale as f32,
        );
        let at = |v: [f32; 2]| Pos2::new(ax + v[0] * s, ay - v[1] * s);
        let outlines = tess.polygons <= MAX_OUTLINES;
        for layer in &tess.layers {
            let paint = layer.paint;
            let w = weight(layer.layer);
            if w <= 0.0 {
                continue;
            }
            let fill_tex = match paint.fill {
                Fill::None => None,
                Fill::Solid(a) => Some((None, a)),
                Fill::Stipple(p, a) => Some((stipples.texture_id(ctx, p), a)),
            };
            if let Some((tex, alpha)) = fill_tex
                && !layer.indices.is_empty()
            {
                let fill = faded(paint.color, alpha, w);
                let mut mesh = tex.map_or_else(Mesh::default, Mesh::with_texture);
                mesh.reserve_vertices(layer.vertices.len());
                for &v in &layer.vertices {
                    let pos = at(v);
                    let uv = if tex.is_some() {
                        Pos2::new(pos.x / STIPPLE_TILE_PX, pos.y / STIPPLE_TILE_PX)
                    } else {
                        egui::epaint::WHITE_UV
                    };
                    mesh.vertices.push(Vertex {
                        pos,
                        uv,
                        color: fill,
                    });
                }
                mesh.indices.clone_from(&layer.indices);
                painter.add(Shape::mesh(mesh));
            }
            let edge = paint.outline != Outline::None
                && (outlines || paint.fill == Fill::None || paint.outline == Outline::Dashed);
            if !edge && !paint.cross {
                continue;
            }
            let line = Stroke::new(1.0_f32, faded(paint.frame, 255, w));
            for &(first, count) in &layer.outlines {
                let (first, count) = (first as usize, count as usize);
                let Some(points) = layer.vertices.get(first..first + count) else {
                    continue;
                };
                let mut points: Vec<Pos2> = points.iter().copied().map(at).collect();
                let bounds = Rect::from_points(&points);
                if !rect.intersects(bounds) {
                    continue;
                }
                if paint.cross && bounds.width().min(bounds.height()) >= MIN_CROSS_PX && outlines {
                    painter.line_segment([bounds.left_top(), bounds.right_bottom()], line);
                    painter.line_segment([bounds.right_top(), bounds.left_bottom()], line);
                }
                match paint.outline {
                    Outline::Solid if edge => {
                        painter.add(Shape::closed_line(points, line));
                    }
                    Outline::Dashed if edge => {
                        if let Some(&first) = points.first() {
                            points.push(first);
                        }
                        painter.extend(Shape::dashed_line(&points, line, 6.0, 4.0));
                    }
                    _ => {}
                }
            }
        }
        for b in &tess.boxes {
            let r = Rect::from_two_pos(at([b[0], b[1]]), at([b[2], b[3]]));
            painter.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0_f32, self.style.cell_box),
                StrokeKind::Inside,
            );
        }
        self.paint_labels(painter, rect, tess, &at, weight);
    }

    /// Labels, each skipped where it would cover one already placed.
    fn paint_labels(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        tess: &Tessellated,
        at: &dyn Fn([f32; 2]) -> Pos2,
        weight: &dyn Fn(LayerId) -> f32,
    ) {
        let font = egui::FontId::proportional(12.0);
        // Enough labels to read, not so many they hide the layout: one per patch of canvas, a
        // gap round each, and a name repeated close by (a pin on every row) shown once.
        let budget = ((rect.area() / LABEL_AREA_PX) as usize).clamp(8, MAX_LABELS);
        let mut placed: Vec<(Rect, &str)> = Vec::new();
        for label in &tess.labels {
            if placed.len() >= budget {
                break;
            }
            let w = weight(label.layer);
            let pos = at(label.at);
            if w < 0.3 || !rect.contains(pos) {
                continue;
            }
            let galley = painter.layout_no_wrap(
                label.text.clone(),
                font.clone(),
                faded(label.color, 255, w),
            );
            let size = galley.size();
            let r = Rect::from_center_size(pos, size).expand(2.0);
            let room = r.expand2(egui::vec2(LABEL_GAP_PX, LABEL_GAP_PX / 2.0));
            if placed.iter().any(|(p, text)| {
                p.intersects(room)
                    || (*text == label.text.as_str()
                        && p.center().distance(r.center()) < LABEL_REPEAT_PX)
            }) {
                continue;
            }
            painter.rect_filled(r, 3.0, self.style.background.gamma_multiply(0.8));
            painter.galley(r.min + egui::vec2(2.0, 2.0), galley, Color32::WHITE);
            placed.push((r, label.text.as_str()));
        }
    }

    pub(super) fn paint_markers(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        state: &LayoutViewState,
    ) {
        let base_stroke = Stroke::new(2.0_f32, self.style.marker);
        let active_stroke = Stroke::new(3.0_f32, self.style.marker);
        let screen = rect.expand(MIN_MARKER_PX);
        for (idx, marker) in self.markers.iter().enumerate() {
            let stroke = if state.active_marker == Some(idx) {
                active_stroke
            } else {
                base_stroke
            };
            let points: Vec<Pos2> = match marker {
                MarkerShape::Polygon(p) => p.iter().map(|&q| state.to_screen(rect, q)).collect(),
                MarkerShape::Edges(e) => e
                    .iter()
                    .flatten()
                    .map(|&q| state.to_screen(rect, q))
                    .collect(),
                MarkerShape::Note(_) => continue,
            };
            let bounds = Rect::from_points(&points);
            if !screen.intersects(bounds) {
                continue;
            }
            if bounds.width().max(bounds.height()) < MIN_MARKER_PX {
                // Too small to see: a ring around it.
                painter.circle_stroke(bounds.center(), MIN_MARKER_PX / 2.0, stroke);
                continue;
            }
            match marker {
                MarkerShape::Polygon(_) => {
                    painter.add(Shape::closed_line(points, stroke));
                }
                MarkerShape::Edges(_) => {
                    for pair in points.chunks_exact(2) {
                        if let [a, b] = pair {
                            painter.line_segment([*a, *b], stroke);
                        }
                    }
                }
                MarkerShape::Note(_) => {}
            }
        }
    }
}
