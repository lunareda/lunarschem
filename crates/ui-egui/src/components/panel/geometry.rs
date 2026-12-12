// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure panel placement maths.
//!
//! Inputs may be tiny or non-finite; outputs are always finite and no `clamp`
//! is called with `min > max`.

use egui::{Pos2, Rect, Vec2};

use super::edge_tab::EdgeTabs;
use super::side::CARD_MARGINS;
use super::spec::{PanelAnchor, PanelSpec};
use super::state::{DockSide, PanelLayout};
use crate::app::types::ShellLayoutSnapshot;

/// Gap kept between a panel and the canvas edge.
const CANVAS_MARGIN: f32 = 8.0;
/// Gap kept between a default-placed panel and the side panels.
const NEIGHBOUR_MARGIN: f32 = 12.0;
/// Width and height the panel window frame adds around its content.
const FRAME_MARGINS: Vec2 = Vec2::new(26.0, 26.0);
/// Gaps a side card keeps to the edge it starts at.
const LEFT_CARD_GAP: f32 = 12.0;
pub(super) const RIGHT_CARD_GAP: f32 = 10.0;
/// Room a side card leaves below itself.
const CARD_BOTTOM_ROOM: f32 = 64.0;
/// A panel this close to a side of the canvas stands at that side.
const EDGE_REACH: f32 = 24.0;
/// Coordinates beyond this are treated as garbage and limited.
const COORD_LIMIT: f32 = 1.0e6;

fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-COORD_LIMIT, COORD_LIMIT)
    } else {
        fallback
    }
}

fn finite_rect(rect: Rect) -> Rect {
    Rect::from_min_max(
        Pos2::new(finite(rect.min.x, 0.0), finite(rect.min.y, 0.0)),
        Pos2::new(finite(rect.max.x, 0.0), finite(rect.max.y, 0.0)),
    )
}

/// Smallest and largest window size worth remembering.
const WINDOW_SIZE_LIMITS: (Vec2, f32) = (Vec2::new(120.0, 80.0), 1.0e5);

/// Where an OS window was last seen, in the desktop's coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WindowGeometry {
    /// Top-left of the window with its title bar.
    pub pos: Option<Pos2>,
    /// Size of the content.
    pub size: Option<Vec2>,
}

impl WindowGeometry {
    /// What to remember after a frame that reported `info`. A window that is
    /// minimized or fills the screen, or reports nonsense, keeps what it had.
    #[must_use]
    pub fn observed(self, info: &egui::ViewportInfo) -> Self {
        let special = [info.minimized, info.maximized, info.fullscreen].contains(&Some(true));
        let (smallest, largest) = WINDOW_SIZE_LIMITS;
        let size = info
            .inner_rect
            .map(|r| r.size())
            .filter(|s| s.x >= smallest.x && s.y >= smallest.y && s.x <= largest && s.y <= largest);
        if special || (info.inner_rect.is_some() && size.is_none()) {
            return self;
        }
        let pos = info
            .outer_rect
            .map(|r| r.min)
            .filter(|p| p.x.abs() <= COORD_LIMIT && p.y.abs() <= COORD_LIMIT);
        Self {
            pos: pos.or(self.pos),
            size: size.or(self.size),
        }
    }

    /// Size and position to create a window with. The remembered position is
    /// used as it is: one on a second monitor lies outside the only monitor
    /// size known here.
    #[must_use]
    pub fn opening(self, default: Vec2, min: Vec2) -> Self {
        Self {
            pos: self.pos,
            size: Some(self.size.unwrap_or(default).max(min)),
        }
    }
}

/// Move `pos` so a panel of `size` stays inside `canvas`. A panel larger than
/// the canvas is pinned to its top-left corner.
#[must_use]
pub fn clamp_pos_in_canvas(pos: Pos2, canvas: Rect, size: Vec2) -> Pos2 {
    let canvas = finite_rect(canvas);
    let min_x = canvas.left() + CANVAS_MARGIN;
    let min_y = canvas.top() + CANVAS_MARGIN;
    let max_x = (canvas.right() - finite(size.x, 0.0) - CANVAS_MARGIN).max(min_x);
    let max_y = (canvas.bottom() - finite(size.y, 0.0) - CANVAS_MARGIN).max(min_y);
    Pos2::new(
        finite(pos.x, min_x).clamp(min_x, max_x),
        finite(pos.y, min_y).clamp(min_y, max_y),
    )
}

/// The side of `canvas` that `rect` stands at, if it is over the canvas and
/// near a side; the nearer one if it is near both.
#[must_use]
pub fn edge_of(rect: Rect, canvas: Rect) -> Option<DockSide> {
    let (rect, canvas) = (finite_rect(rect), finite_rect(canvas));
    if !canvas.shrink(1.0).intersects(rect) {
        return None;
    }
    let left = rect.left() - canvas.left();
    let right = canvas.right() - rect.right();
    match (left <= EDGE_REACH, right <= EDGE_REACH) {
        (true, true) if right < left => Some(DockSide::Right),
        (true, _) => Some(DockSide::Left),
        (false, true) => Some(DockSide::Right),
        (false, false) => None,
    }
}

/// The space panels may use in the current frame.
#[derive(Debug, Clone, Copy)]
pub struct PanelEnv {
    pub canvas: Rect,
    /// Left and right of the free corridor between the side panels.
    pub left: f32,
    pub right: f32,
    /// Below the ribbon.
    pub top: f32,
    /// Above the navigation pill.
    pub bottom: f32,
    pub assistant: Option<Rect>,
    pub has_schematic: bool,
    /// The ribbon, where it was drawn last frame.
    ribbon: Option<Rect>,
    /// Edge tabs of the collapsed side cards.
    pub(super) tabs: EdgeTabs,
}

impl PanelEnv {
    #[must_use]
    pub fn new(canvas: Rect, layout: &ShellLayoutSnapshot, has_schematic: bool) -> Self {
        let canvas = finite_rect(canvas);
        // Only an Assistant standing over the canvas takes room from it: a docked
        // one is outside, and a collapsed card is too small to matter.
        let assistant = layout
            .assistant_panel_rect
            .map(finite_rect)
            .filter(|a| canvas.shrink(1.0).intersects(*a) && a.height() >= 100.0);
        // Only side panels standing at an edge bound the corridor.
        let mut left = canvas.left();
        let mut right = canvas.right();
        for rect in [layout.browser_rect, layout.inspector_rect]
            .into_iter()
            .flatten()
        {
            let rect = finite_rect(rect);
            match edge_of(rect, canvas) {
                Some(DockSide::Left) => left = left.max(rect.right()),
                Some(DockSide::Right) => right = right.min(rect.left()),
                Some(DockSide::Bottom) | None => {}
            }
        }
        let left = left + NEIGHBOUR_MARGIN;
        if let Some(assistant) = assistant {
            right = right.min(assistant.left());
        }
        let top = layout.ribbon_rect.map_or(canvas.top() + 56.0, |r| {
            finite(r.bottom(), canvas.top()) + 8.0
        });
        let bottom = layout.nav_pill_rect.map_or(canvas.bottom() - 56.0, |r| {
            finite(r.top(), canvas.bottom()) - 8.0
        });
        Self {
            canvas,
            left,
            right: right - NEIGHBOUR_MARGIN,
            top,
            bottom,
            assistant,
            has_schematic,
            ribbon: layout.ribbon_rect.map(finite_rect),
            tabs: EdgeTabs::default(),
        }
    }

    /// Lay out the edge tabs of the collapsed side cards, above `toolbar`, and
    /// keep default panel positions clear of them.
    #[must_use]
    pub fn with_edge_tabs(
        mut self,
        ctx: &egui::Context,
        panels: &PanelLayout,
        toolbar: Option<Rect>,
    ) -> Self {
        let bottom = toolbar.map_or(self.canvas.bottom() - 56.0, |r| {
            finite(r.top(), self.canvas.bottom()) - 8.0
        });
        // Where the toolbars are, so that a canvas too low for the tabs between
        // them can still use the room beside them.
        let canvas = self.canvas;
        let bars = [
            self.ribbon.unwrap_or_else(|| {
                Rect::from_min_max(canvas.min, Pos2::new(canvas.right(), self.top - 8.0))
            }),
            toolbar.map(finite_rect).unwrap_or_else(|| {
                Rect::from_min_max(Pos2::new(canvas.left(), bottom + 8.0), canvas.max)
            }),
        ];
        self.tabs = EdgeTabs::plan(
            ctx,
            panels,
            self.has_schematic,
            self.canvas,
            (self.top, bottom),
            &bars,
        );
        let free = self.tabs.free(self.canvas);
        if free.left() > self.canvas.left() {
            self.left = self.left.max(free.left() + NEIGHBOUR_MARGIN);
        }
        if free.right() < self.canvas.right() {
            self.right = self.right.min(free.right() - NEIGHBOUR_MARGIN);
        }
        self
    }
}

/// Default outer rect of an expanded panel.
///
/// Prefers the corridor between the side panels, then the space below the
/// Assistant panel, then the middle of the canvas.
#[must_use]
pub fn default_geometry(spec: &PanelSpec, env: &PanelEnv) -> Rect {
    // What the edge tabs leave of the canvas.
    let canvas = env.tabs.free(env.canvas);
    let min_w = spec.min_size.x;
    let corridor = env.right - env.left;
    let min_h = spec.min_size.y + FRAME_MARGINS.y;
    let below_assistant = env
        .assistant
        .filter(|a| env.bottom - (a.bottom() + NEIGHBOUR_MARGIN) >= min_h);
    // Room left of an Assistant too tall to stand below.
    let beside_assistant = env
        .assistant
        .map(|a| {
            (
                canvas.left() + NEIGHBOUR_MARGIN,
                a.left() - NEIGHBOUR_MARGIN,
            )
        })
        .filter(|(left, right)| right - left >= min_w);

    if matches!(spec.anchor, PanelAnchor::LeftEdge | PanelAnchor::RightEdge) {
        let height = (canvas.bottom() - env.top - CARD_BOTTOM_ROOM).max(120.0) + CARD_MARGINS.y;
        let size = Vec2::new(spec.default_size.x, height);
        let x = if spec.anchor == PanelAnchor::LeftEdge {
            canvas.left() + LEFT_CARD_GAP
        } else {
            canvas.right() - size.x - RIGHT_CARD_GAP
        };
        // The height shrinks to the content, so only the width is kept inside.
        let pos = clamp_pos_in_canvas(Pos2::new(x, env.top), canvas, Vec2::new(size.x, 0.0));
        return Rect::from_min_size(pos, size);
    }

    let room = env.bottom - env.top;
    let tall = match spec.anchor {
        PanelAnchor::TopCenter => (room - 16.0).clamp(180.0, spec.default_size.y.max(180.0)),
        PanelAnchor::TopLeft | PanelAnchor::BottomRight | PanelAnchor::RightSide => {
            room.min(spec.default_size.y).max(min_h)
        }
        PanelAnchor::BottomCenter {
            height_fraction_percent,
        } => {
            let fit = room.min(spec.default_size.y).max(240.0);
            (canvas.height() * f32::from(height_fraction_percent) / 100.0).clamp(240.0, fit)
        }
        // Handled above.
        PanelAnchor::LeftEdge | PanelAnchor::RightEdge => room.max(min_h),
    };
    let anchored_y = |height: f32| match spec.anchor {
        PanelAnchor::TopCenter
        | PanelAnchor::TopLeft
        | PanelAnchor::RightSide
        | PanelAnchor::LeftEdge
        | PanelAnchor::RightEdge => env.top,
        PanelAnchor::BottomCenter { .. } | PanelAnchor::BottomRight => {
            (env.bottom - height).max(env.top)
        }
    };
    // Horizontal position of a panel `width` wide within `left..right`.
    let anchored_x = |left: f32, right: f32, width: f32| match spec.anchor {
        PanelAnchor::TopCenter | PanelAnchor::BottomCenter { .. } => (left + right - width) * 0.5,
        PanelAnchor::TopLeft | PanelAnchor::LeftEdge => left,
        PanelAnchor::BottomRight | PanelAnchor::RightSide | PanelAnchor::RightEdge => right - width,
    };

    let (pos, size) = if corridor >= min_w {
        let width = corridor.min(spec.default_size.x);
        (
            Pos2::new(anchored_x(env.left, env.right, width), anchored_y(tall)),
            Vec2::new(width, tall),
        )
    } else if let Some(assistant) = below_assistant {
        let width = assistant
            .width()
            .min(canvas.width() - NEIGHBOUR_MARGIN * 2.0)
            .max(min_w);
        let y = assistant.bottom() + NEIGHBOUR_MARGIN;
        let height = (env.bottom - y - 16.0).min(320.0).max(min_h);
        (Pos2::new(assistant.left(), y), Vec2::new(width, height))
    } else if let Some((left, right)) = beside_assistant {
        let width = (right - left).min(spec.default_size.x);
        (
            Pos2::new(anchored_x(left, right, width), anchored_y(tall)),
            Vec2::new(width, tall),
        )
    } else {
        let width = (canvas.width() - NEIGHBOUR_MARGIN * 2.0)
            .min(spec.default_size.x.min(420.0))
            .max(min_w);
        let x = anchored_x(
            canvas.left() + NEIGHBOUR_MARGIN,
            canvas.right() - NEIGHBOUR_MARGIN,
            width,
        );
        (Pos2::new(x, anchored_y(tall)), Vec2::new(width, tall))
    };
    Rect::from_min_size(clamp_pos_in_canvas(pos, canvas, size), size)
}

/// Default position of a collapsed title card of `size`.
#[must_use]
pub fn default_collapsed_pos(spec: &PanelSpec, env: &PanelEnv, size: Vec2) -> Pos2 {
    let pos = match spec.anchor {
        PanelAnchor::TopCenter
        | PanelAnchor::TopLeft
        | PanelAnchor::RightSide
        | PanelAnchor::LeftEdge
        | PanelAnchor::RightEdge => {
            let window = default_geometry(spec, env);
            let x = match spec.anchor {
                PanelAnchor::RightSide | PanelAnchor::RightEdge => window.right() - size.x,
                _ => window.left(),
            };
            Pos2::new(x, window.top())
        }
        PanelAnchor::BottomRight => {
            let window = default_geometry(spec, env);
            Pos2::new(window.right() - size.x, window.bottom() - size.y)
        }
        PanelAnchor::BottomCenter { .. } => Pos2::new(
            env.canvas.center().x - size.x * 0.5,
            (env.bottom - size.y - 2.0).max(env.canvas.top() + 56.0),
        ),
    };
    clamp_pos_in_canvas(pos, env.canvas, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::panel::spec::spec as spec_of;
    use crate::components::panel::state::PanelId;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1))
    }

    fn all_finite(r: Rect) -> bool {
        r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()
    }

    #[test]
    fn non_finite_input_never_yields_nan() {
        let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX];
        for v in bad {
            let pos = clamp_pos_in_canvas(Pos2::new(v, v), rect(v, v, v, v), Vec2::splat(v));
            assert!(pos.x.is_finite() && pos.y.is_finite(), "{v}: {pos:?}");

            let layout = ShellLayoutSnapshot {
                browser_rect: Some(rect(v, v, v, v)),
                inspector_rect: Some(rect(v, v, v, v)),
                assistant_panel_rect: Some(rect(v, v, v, v)),
                ribbon_rect: Some(rect(v, v, v, v)),
                nav_pill_rect: Some(rect(v, v, v, v)),
                ..ShellLayoutSnapshot::default()
            };
            let env = PanelEnv::new(rect(v, v, v, v), &layout, true);
            for id in PanelId::ALL {
                let spec = spec_of(id);
                assert!(all_finite(default_geometry(spec, &env)), "{v} {id:?}");
                let card = default_collapsed_pos(spec, &env, Vec2::new(v, v));
                assert!(card.x.is_finite() && card.y.is_finite(), "{v} {id:?}");
            }
        }
    }

    /// A panel bigger than a zero-size canvas still gets finite geometry.
    #[test]
    fn tiny_canvas_gives_finite_geometry() {
        let env = PanelEnv::new(Rect::ZERO, &ShellLayoutSnapshot::default(), true);
        for id in PanelId::ALL {
            assert!(all_finite(default_geometry(spec_of(id), &env)), "{id:?}");
        }
    }
}
