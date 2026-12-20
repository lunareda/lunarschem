// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout widget: a cell of a [`Layout`], drawn from the shapes that touch the view, with
//! markers, an adaptive grid, scale bar, and box-zoom over it.
//!
//! The shapes come from [`build_display`], limited to the part on screen plus a margin and with
//! cells too small to see drawn as boxes, so a large chip stays quick. They are cut into
//! triangles once and kept until the view leaves that part or the zoom changes a lot.

mod analysis;
mod input;
mod paint;
mod show;

pub use analysis::{AnalysisState, SectionState};

use std::collections::HashSet;

use egui::{Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use ferroschem_layout_view::{
    BBox, DisplayList, DisplayOptions, Hierarchy, HitResult, LayerId, LayerRole, LayerStyle,
    Layout, MarkerShape, SpatialIndex, TechMap, build_display,
};

use crate::chrome::{ControlSink, LayoutViewStyle, NoopControlSink};
use crate::hierarchy::HierarchyPanelState;
use crate::layers::LayerPanelState;
use crate::look::{DisplayMode, default_mode, focus_weight, hidden_for, layer_paints};
use crate::overlay::{paint_box_zoom, paint_grid, paint_scale_bar};
use crate::ruler::{RulerState, paint_rulers};
use crate::stipple::StippleAtlas;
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
/// Minimum box-zoom drag size in pixels before zooming in.
const MIN_BOX_ZOOM_PX: f32 = 12.0;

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
    max_depth: Option<usize>,
    mode: DisplayMode,
    /// Conducting layers were listed even where hidden, for a net trace or a section.
    with_conductors: bool,
    /// Device layers were listed even where hidden, for gate marks.
    with_devices: bool,
    list: DisplayList,
    found: analysis::Found,
    /// Boxes of the listed polygons, for picking and snapping without a scan of the whole list.
    index: SpatialIndex,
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
    /// How layers are painted, and which a new layout starts with.
    pub mode: DisplayMode,
    /// The user picked [`Self::mode`]; a new layout keeps it instead of choosing its own.
    pub(crate) mode_chosen: bool,
    /// The mode whose layers [`Self::hidden`] was last set from.
    mode_applied: Option<DisplayMode>,
    /// What each layer is, worked out when a layout or its layer properties change.
    pub(crate) tech: Option<TechMap>,
    tech_key: Option<(usize, usize)>,
    /// A layer shown at full strength with its neighbours in the stack, the rest faded.
    pub focus: Option<LayerId>,
    /// A layer focused while the pointer is over it in the layer list; set each frame.
    pub hover_focus: Option<LayerId>,
    /// Net tracing, gate marks, and the cross-section.
    pub analysis: AnalysisState,
    pub show_markers: bool,
    /// Whether the adaptive micrometre grid is drawn behind shapes.
    pub show_grid: bool,
    /// Maximum hierarchy depth to descend (`None` = full hierarchy, `Some(0)` = top boxes only).
    pub max_depth: Option<usize>,
    /// Currently focused DRC marker index (for Prev/Next stepping).
    pub active_marker: Option<usize>,
    /// Filter and hide-empty state for the layer list.
    pub layer_panel: LayerPanelState,
    /// Filter state for the cell hierarchy tree.
    pub hierarchy_panel: HierarchyPanelState,
    /// Whether the hierarchy sidebar is open alongside the canvas.
    pub show_hierarchy: bool,
    /// Interactive distance ruler state.
    pub ruler: RulerState,
    /// Last shape selected by primary click.
    pub selected: Option<HitResult>,
    /// Cached repeating stipple textures for the canvas and layer swatches.
    pub(crate) stipples: StippleAtlas,
    /// Active ruler snap preview in database units.
    snap_preview: Option<(f64, f64)>,
    /// Active box-zoom drag anchor in screen coordinates.
    box_zoom_start: Option<Pos2>,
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
            show_grid: true,
            ..Self::default()
        }
    }

    /// Show the whole cell next frame.
    pub fn fit(&mut self) {
        self.fit_pending = true;
    }

    /// Zoom around the current center by `factor` (> 1 zooms in, < 1 zooms out).
    pub fn zoom_by(&mut self, factor: f64) {
        if factor.is_finite() && factor > 0.0 && self.scale > 0.0 {
            self.scale = (self.scale * factor).clamp(1e-9, 1e4);
        }
    }

    /// Show `[x0, y0, x1, y1]`, in micrometres of the shown cell, with room around it, and
    /// outline it.
    pub fn zoom_to_um(&mut self, place: [f64; 4]) {
        self.pending_um = Some(place);
    }

    /// Step to the previous (`delta < 0`) or next (`delta > 0`) DRC marker and zoom to it.
    /// Returns the newly focused marker index, or `None` if `markers` is empty.
    pub fn step_marker(
        &mut self,
        markers: &[MarkerShape],
        delta: isize,
        dbu_um: f64,
    ) -> Option<usize> {
        let len = markers.len();
        if len == 0 {
            self.active_marker = None;
            return None;
        }
        let next = match self.active_marker {
            None => {
                if delta < 0 {
                    len - 1
                } else {
                    0
                }
            }
            Some(cur) => {
                let step = delta.rem_euclid(isize::try_from(len).unwrap_or(1));
                (cur + usize::try_from(step).unwrap_or(0)) % len
            }
        };
        self.active_marker = Some(next);
        self.show_markers = true;
        if let Some(place) = markers.get(next).and_then(|m| marker_bbox_um(m, dbu_um)) {
            self.zoom_to_um(place);
        }
        Some(next)
    }

    /// Whether Esc has something to cancel here: a ruler being placed or the ruler tool, a
    /// selected shape, a box-zoom drag or an outlined place. A host asks before it gives Esc a
    /// meaning of its own, such as leaving the panel.
    #[must_use]
    pub fn has_escape_work(&self) -> bool {
        self.ruler.active
            || self.ruler.draft_start.is_some()
            || self.selected.is_some()
            || self.box_zoom_start.is_some()
            || self.highlight.is_some()
            || self.focus.is_some()
            || self.analysis.has_work()
    }

    /// What one press of Esc does: end the ruler tool and any drag, drop the selection and the
    /// outlined place. Placed rulers stay until cleared.
    pub fn cancel_interaction(&mut self) {
        self.highlight = None;
        self.box_zoom_start = None;
        self.selected = None;
        self.ruler.active = false;
        self.ruler.draft_start = None;
        self.snap_preview = None;
        self.focus = None;
        self.analysis.cancel();
    }

    /// Forget the view, as for a new layout.
    pub fn reset(&mut self) {
        let show_markers = self.show_markers;
        let show_grid = self.show_grid;
        let max_depth = self.max_depth;
        let show_hierarchy = self.show_hierarchy;
        let stipples = std::mem::take(&mut self.stipples);
        let (mode, mode_chosen) = (self.mode, self.mode_chosen);
        let show_gates = self.analysis.show_gates;
        *self = Self {
            show_markers,
            show_grid,
            max_depth,
            show_hierarchy,
            stipples,
            mode,
            mode_chosen,
            analysis: AnalysisState {
                show_gates,
                ..AnalysisState::default()
            },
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

/// Bounding box of a [`MarkerShape`] in micrometres.
fn marker_bbox_um(marker: &MarkerShape, dbu_um: f64) -> Option<[f64; 4]> {
    let mut bbox: Option<BBox> = None;
    let mut push = |(x, y): (f64, f64)| {
        let p = BBox::point(x * dbu_um, y * dbu_um);
        bbox = Some(bbox.map_or(p, |b| b.union(p)));
    };
    match marker {
        MarkerShape::Polygon(pts) => {
            for &p in pts {
                push(p);
            }
        }
        MarkerShape::Edges(edges) => {
            for &[a, b] in edges {
                push(a);
                push(b);
            }
        }
        MarkerShape::Note(_) => return None,
    }
    bbox.map(|b| [b.x0, b.y0, b.x1, b.y1])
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
    /// What the pointer is over or what a tool waits for: a gate's size, a traced net, a layer
    /// in the cross-section. For the host's status bar.
    pub info: Option<String>,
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
        state.set_mode(DisplayMode::Routing);
        state.start_over();
        assert_eq!(
            state.mode,
            DisplayMode::Routing,
            "a picked mode stays for the next layout"
        );
    }

    #[test]
    fn one_tool_at_a_time_and_esc_ends_them() {
        use crate::controls::Tool;
        let mut state = LayoutViewState::new();
        state.toggle_tool(Tool::Ruler);
        state.toggle_tool(Tool::Net);
        assert!(state.tool_on(Tool::Net) && !state.tool_on(Tool::Ruler));
        state.analysis.net_seed = Some((1.0, 2.0));
        state.toggle_tool(Tool::Section);
        assert!(state.tool_on(Tool::Section) && !state.tool_on(Tool::Net));
        assert_eq!(
            state.analysis.net_seed, None,
            "leaving the net tool drops its net"
        );
        state.analysis.section.line = Some(((0.0, 0.0), (5.0, 0.0)));
        state.focus = Some(LayerId(3));
        assert!(state.has_escape_work());
        state.cancel_interaction();
        assert!(!state.has_escape_work());
        assert_eq!(state.analysis.section.line, None);
    }

    #[test]
    fn stepping_markers_wraps_around_and_queues_zoom() {
        let mut state = LayoutViewState::new();
        let markers = vec![
            MarkerShape::Polygon(vec![(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]),
            MarkerShape::Polygon(vec![(200.0, 200.0), (300.0, 200.0), (300.0, 300.0)]),
        ];
        assert_eq!(state.step_marker(&markers, 1, 0.001), Some(0));
        assert_eq!(state.pending_um, Some([0.0, 0.0, 0.1, 0.1]));
        assert_eq!(state.step_marker(&markers, 1, 0.001), Some(1));
        assert_eq!(state.step_marker(&markers, 1, 0.001), Some(0));
        assert_eq!(state.step_marker(&markers, -1, 0.001), Some(1));
    }
}
