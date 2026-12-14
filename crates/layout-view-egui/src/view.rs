// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout widget: a cell of a [`Layout`], drawn from the shapes that touch the view, with
//! markers over it.
//!
//! The shapes come from [`build_display`], limited to the part on screen plus a margin and with
//! cells too small to see drawn as boxes, so a large chip stays quick. They are cut into
//! triangles once and kept until the view leaves that part or the zoom changes a lot.

use std::collections::HashSet;

use egui::epaint::Mesh;
use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use ferroschem_layout_view::{
    BBox, DisplayOptions, Hierarchy, LayerId, LayerStyle, Layout, MarkerShape, build_display,
    layer_looks,
};

use crate::tess::{Tessellated, tessellate};

/// Most shapes listed for one view; the rest of a huge cell waits for a closer zoom.
const MAX_ITEMS: usize = 80_000;
/// Cells smaller than this many pixels are drawn as a box.
const MIN_CELL_PX: f64 = 3.0;
/// Polygons above which outlines are left out, so a crowded view stays smooth.
const MAX_OUTLINES: usize = 12_000;
/// Labels above which none are drawn: they would only cover each other.
const MAX_LABELS: usize = 300;
/// The smallest a marker is drawn, in pixels, so a tiny one can still be found.
const MIN_MARKER_PX: f32 = 8.0;

/// The colours a host gives the widget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutViewStyle {
    pub background: Color32,
    /// Markers, and the outline of the place shown with [`LayoutViewState::zoom_to_um`].
    pub marker: Color32,
    /// Cells too small to show.
    pub cell_box: Color32,
    /// Opacity of the layer fills, 0 to 255.
    pub fill_alpha: u8,
}

impl Default for LayoutViewStyle {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(20, 22, 26),
            marker: Color32::from_rgb(255, 64, 160),
            cell_box: Color32::from_rgb(120, 120, 128),
            fill_alpha: 110,
        }
    }
}

/// Which layout a view was made for. A new layout, or a reloaded one, starts a new view.
#[derive(Debug, Clone, PartialEq)]
struct Identity {
    address: usize,
    name: String,
    cells: usize,
    layers: usize,
    cell: String,
}

impl Identity {
    fn of(layout: &Layout, cell: &str) -> Self {
        Self {
            address: std::ptr::from_ref(layout) as usize,
            name: layout.name.clone(),
            cells: layout.cells.len(),
            layers: layout.layers.len(),
            cell: cell.to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
struct Cache {
    /// The part of the cell listed, in database units.
    region: BBox,
    /// Pixels per database unit it was listed for.
    scale: f64,
    hidden: HashSet<LayerId>,
    tess: Tessellated,
    truncated: bool,
}

/// What a view keeps between frames.
#[derive(Debug, Clone, Default)]
pub struct LayoutViewState {
    identity: Option<Identity>,
    /// The middle of the view, in database units of the shown cell.
    center: (f64, f64),
    /// Pixels per database unit; 0 until the view is first fitted.
    scale: f64,
    fit_pending: bool,
    cache: Option<Cache>,
    /// Layers not drawn.
    pub hidden: HashSet<LayerId>,
    pub show_markers: bool,
    /// A place to show next frame, in micrometres.
    pending_um: Option<[f64; 4]>,
    /// The place last shown, outlined, in database units.
    highlight: Option<[f64; 4]>,
}

impl LayoutViewState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            show_markers: true,
            ..Self::default()
        }
    }

    /// Show the whole cell next frame.
    pub fn fit(&mut self) {
        self.fit_pending = true;
    }

    /// Show `[x0, y0, x1, y1]`, in micrometres of the shown cell, with room around it, and
    /// outline it.
    pub fn zoom_to_um(&mut self, place: [f64; 4]) {
        self.pending_um = Some(place);
    }

    /// Forget the view, as for a new layout.
    pub fn reset(&mut self) {
        let show_markers = self.show_markers;
        *self = Self {
            show_markers,
            ..Self::default()
        };
    }

    /// Forget the view for a new layout, but keep a place asked for with it, such as a clicked
    /// violation in a layout that opened with the click.
    fn start_over(&mut self) {
        let pending = self.pending_um.take();
        self.reset();
        self.pending_um = pending;
    }

    fn fit_to(&mut self, b: BBox, rect: Rect, margin: f64) {
        let w = b.width().max(1.0);
        let h = b.height().max(1.0);
        let sx = f64::from(rect.width()) / (w * margin);
        let sy = f64::from(rect.height()) / (h * margin);
        let s = sx.min(sy);
        if s.is_finite() && s > 0.0 {
            self.scale = s;
            self.center = ((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0);
        }
    }

    fn to_screen(&self, rect: Rect, (x, y): (f64, f64)) -> Pos2 {
        #[allow(clippy::cast_possible_truncation)] // screen pixels
        let p = Pos2::new(
            (f64::from(rect.center().x) + (x - self.center.0) * self.scale) as f32,
            (f64::from(rect.center().y) - (y - self.center.1) * self.scale) as f32,
        );
        p
    }

    fn to_layout(&self, rect: Rect, p: Pos2) -> (f64, f64) {
        (
            self.center.0 + f64::from(p.x - rect.center().x) / self.scale,
            self.center.1 - f64::from(p.y - rect.center().y) / self.scale,
        )
    }

    fn visible(&self, rect: Rect) -> BBox {
        let (x0, y1) = self.to_layout(rect, rect.left_top());
        let (x1, y0) = self.to_layout(rect, rect.right_bottom());
        BBox { x0, y0, x1, y1 }
    }
}

/// What a view reports after drawing.
#[derive(Debug)]
pub struct LayoutViewResponse {
    pub response: Response,
    /// Where the pointer is, in micrometres of the shown cell.
    pub hover_um: Option<(f64, f64)>,
    /// Not every shape in view is drawn: zoom in to see the rest.
    pub truncated: bool,
    /// The cell could not be listed, for this reason.
    pub error: Option<String>,
}

/// A cell of a layout to draw.
#[must_use]
pub struct LayoutView<'a> {
    layout: &'a Layout,
    hierarchy: &'a Hierarchy,
    cell: &'a str,
    styles: &'a [LayerStyle],
    markers: &'a [MarkerShape],
    style: LayoutViewStyle,
}

impl<'a> LayoutView<'a> {
    pub fn new(layout: &'a Layout, hierarchy: &'a Hierarchy, cell: &'a str) -> Self {
        Self {
            layout,
            hierarchy,
            cell,
            styles: &[],
            markers: &[],
            style: LayoutViewStyle::default(),
        }
    }

    /// Layer names, colours and order from a layer properties file.
    pub fn styles(mut self, styles: &'a [LayerStyle]) -> Self {
        self.styles = styles;
        self
    }

    /// Markers in database units of the shown cell.
    pub fn markers(mut self, markers: &'a [MarkerShape]) -> Self {
        self.markers = markers;
        self
    }

    pub fn style(mut self, style: LayoutViewStyle) -> Self {
        self.style = style;
        self
    }

    /// Draw the view in all the room left, and follow the pointer.
    pub fn show(self, ui: &mut Ui, state: &mut LayoutViewState) -> LayoutViewResponse {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let identity = Identity::of(self.layout, self.cell);
        if state.identity.as_ref() != Some(&identity) {
            state.start_over();
            state.identity = Some(identity);
            state.hidden = self.initially_hidden();
            state.fit_pending = true;
        }
        let whole = self
            .layout
            .cell_position(self.cell)
            .and_then(|i| self.hierarchy.bbox(i));
        if (state.fit_pending || state.scale <= 0.0)
            && let Some(b) = whole
        {
            state.fit_to(b, rect, 1.05);
            state.fit_pending = false;
        }
        if let Some([x0, y0, x1, y1]) = state.pending_um.take() {
            let to_dbu = 1.0 / self.layout.dbu_um.max(f64::MIN_POSITIVE);
            let place = [x0 * to_dbu, y0 * to_dbu, x1 * to_dbu, y1 * to_dbu];
            let b = BBox {
                x0: place[0].min(place[2]),
                y0: place[1].min(place[3]),
                x1: place[0].max(place[2]),
                y1: place[1].max(place[3]),
            };
            // A point or a thin edge still gets some room around it.
            let room = (b.width().max(b.height()) * 4.0).max(2.0 / self.layout.dbu_um.max(1e-9));
            let grown = BBox {
                x0: b.x0 - room,
                y0: b.y0 - room,
                x1: b.x1 + room,
                y1: b.y1 + room,
            };
            state.fit_to(grown, rect, 1.0);
            state.highlight = Some(place);
        }
        self.follow_input(ui, &response, rect, state);

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, self.style.background);
        let error = self.refresh(rect, state).err();
        let truncated = state.cache.as_ref().is_some_and(|c| c.truncated);
        if let Some(cache) = &state.cache {
            self.paint_shapes(&painter, rect, state, &cache.tess);
        }
        if state.show_markers {
            self.paint_markers(&painter, rect, state);
        }
        if let Some([x0, y0, x1, y1]) = state.highlight {
            let a = state.to_screen(rect, (x0, y0));
            let b = state.to_screen(rect, (x1, y1));
            let r = Rect::from_two_pos(a, b).expand(4.0);
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(2.0_f32, self.style.marker),
                StrokeKind::Outside,
            );
        }
        let hover_um = response.hover_pos().map(|p| {
            let (x, y) = state.to_layout(rect, p);
            (x * self.layout.dbu_um, y * self.layout.dbu_um)
        });
        LayoutViewResponse {
            response,
            hover_um,
            truncated,
            error,
        }
    }

    fn initially_hidden(&self) -> HashSet<LayerId> {
        layer_looks(self.layout, self.styles)
            .iter()
            .enumerate()
            .filter(|(_, look)| !look.visible)
            .filter_map(|(i, _)| u32::try_from(i).ok().map(LayerId))
            .collect()
    }

    fn follow_input(&self, ui: &Ui, response: &Response, rect: Rect, state: &mut LayoutViewState) {
        if response.dragged() {
            let d = response.drag_delta();
            state.center.0 -= f64::from(d.x) / state.scale;
            state.center.1 += f64::from(d.y) / state.scale;
        }
        if response.double_clicked() {
            state.highlight = None;
            state.fit_pending = true;
        }
        if !response.hovered() {
            return;
        }
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        // About 1.2 times a wheel notch, as on the schematic canvas.
        let factor = f64::from(zoom) * (f64::from(scroll) / 500.0).exp();
        if (factor - 1.0).abs() > 1e-6
            && let Some(p) = response.hover_pos()
        {
            let before = state.to_layout(rect, p);
            state.scale = (state.scale * factor).clamp(1e-9, 1e4);
            let after = state.to_layout(rect, p);
            state.center.0 += before.0 - after.0;
            state.center.1 += before.1 - after.1;
        }
    }

    /// List the shapes again when the view has left the listed part or the zoom moved a lot.
    fn refresh(&self, rect: Rect, state: &mut LayoutViewState) -> Result<(), String> {
        let view = state.visible(rect);
        let fresh = state.cache.as_ref().is_some_and(|c| {
            let ratio = state.scale / c.scale;
            c.hidden == state.hidden
                && (0.6..=1.7).contains(&ratio)
                && c.region.x0 <= view.x0
                && c.region.y0 <= view.y0
                && c.region.x1 >= view.x1
                && c.region.y1 >= view.y1
        });
        if fresh {
            return Ok(());
        }
        let (w, h) = (view.width(), view.height());
        let region = BBox {
            x0: view.x0 - w / 2.0,
            y0: view.y0 - h / 2.0,
            x1: view.x1 + w / 2.0,
            y1: view.y1 + h / 2.0,
        };
        let options = DisplayOptions {
            region: Some(region),
            min_size: MIN_CELL_PX / state.scale,
            layers: None,
            max_items: MAX_ITEMS,
        };
        let list = match build_display(self.layout, self.hierarchy, self.cell, &options) {
            Ok(list) => list,
            Err(e) => {
                state.cache = None;
                return Err(e.to_string());
            }
        };
        let looks = layer_looks(self.layout, self.styles);
        let origin = ((region.x0 + region.x1) / 2.0, (region.y0 + region.y1) / 2.0);
        state.cache = Some(Cache {
            region,
            scale: state.scale,
            hidden: state.hidden.clone(),
            tess: tessellate(&list, &looks, &state.hidden, origin),
            truncated: list.truncated,
        });
        Ok(())
    }

    fn paint_shapes(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        state: &LayoutViewState,
        tess: &Tessellated,
    ) {
        #[allow(clippy::cast_possible_truncation)] // screen pixels
        let (ax, ay, s) = (
            (f64::from(rect.center().x) + (tess.origin.0 - state.center.0) * state.scale) as f32,
            (f64::from(rect.center().y) - (tess.origin.1 - state.center.1) * state.scale) as f32,
            state.scale as f32,
        );
        let at = |v: [f32; 2]| Pos2::new(ax + v[0] * s, ay - v[1] * s);
        let outlines = tess.polygons <= MAX_OUTLINES;
        for layer in &tess.layers {
            let [r, g, b] = layer.color;
            let fill = Color32::from_rgba_unmultiplied(r, g, b, self.style.fill_alpha);
            let line = Color32::from_rgb(r, g, b);
            let mut mesh = Mesh::default();
            mesh.reserve_vertices(layer.vertices.len());
            for &v in &layer.vertices {
                mesh.colored_vertex(at(v), fill);
            }
            mesh.indices.clone_from(&layer.indices);
            painter.add(Shape::mesh(mesh));
            if outlines {
                for &(first, count) in &layer.outlines {
                    let (first, count) = (first as usize, count as usize);
                    let Some(points) = layer.vertices.get(first..first + count) else {
                        continue;
                    };
                    let points: Vec<Pos2> = points.iter().copied().map(at).collect();
                    painter.add(Shape::closed_line(points, Stroke::new(1.0_f32, line)));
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
        if tess.labels.len() <= MAX_LABELS {
            for label in &tess.labels {
                let [r, g, b] = label.color;
                painter.text(
                    at(label.at),
                    egui::Align2::CENTER_CENTER,
                    &label.text,
                    egui::FontId::monospace(11.0),
                    Color32::from_rgb(r, g, b),
                );
            }
        }
    }

    fn paint_markers(&self, painter: &egui::Painter, rect: Rect, state: &LayoutViewState) {
        let stroke = Stroke::new(2.0_f32, self.style.marker);
        let screen = rect.expand(MIN_MARKER_PX);
        for marker in self.markers {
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

/// How far the view moves for one press of an arrow key, as a share of its size.
pub const PAN_STEP: f32 = 0.2;

impl LayoutViewState {
    /// Move the view by a share of its size: `(1, 0)` moves it one width to the right.
    pub fn pan_by(&mut self, rect_size: Vec2, share: Vec2) {
        if self.scale > 0.0 {
            self.center.0 += f64::from(share.x * rect_size.x) / self.scale;
            self.center.1 += f64::from(share.y * rect_size.y) / self.scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_centres_the_box_and_keeps_it_on_screen() {
        let mut state = LayoutViewState::new();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 100.0));
        let b = BBox {
            x0: 0.0,
            y0: 0.0,
            x1: 1000.0,
            y1: 1000.0,
        };
        state.fit_to(b, rect, 1.0);
        assert!((state.scale - 0.1).abs() < 1e-12);
        let view = state.visible(rect);
        assert!(view.y0 <= 0.0 + 1e-9 && view.y1 >= 1000.0 - 1e-9);
        let corner = state.to_screen(rect, (0.0, 1000.0));
        assert!((corner.y - 0.0).abs() < 1e-3);
        let back = state.to_layout(rect, corner);
        assert!((back.0 - 0.0).abs() < 1e-6 && (back.1 - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn a_place_asked_for_with_a_new_layout_is_still_shown() {
        let mut state = LayoutViewState::new();
        state.show_markers = false;
        state.scale = 3.0;
        state.zoom_to_um([1.0, 2.0, 3.0, 4.0]);
        state.start_over();
        assert_eq!(state.pending_um, Some([1.0, 2.0, 3.0, 4.0]));
        assert!(state.scale <= 0.0, "the old zoom is forgotten");
        assert!(!state.show_markers, "the marker switch is the user's");
    }
}
