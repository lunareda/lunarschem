// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure panel placement maths.
//!
//! Inputs may be tiny or non-finite; outputs are always finite and no `clamp`
//! is called with `min > max`.

use egui::{Pos2, Rect, Vec2};

use super::spec::{PanelAnchor, PanelSpec};
use crate::app::types::ShellLayoutSnapshot;

/// Gap kept between a panel and the canvas edge.
const CANVAS_MARGIN: f32 = 8.0;
/// Gap kept between a default-placed panel and the side panels.
const NEIGHBOUR_MARGIN: f32 = 12.0;
/// Width and height the panel window frame adds around its content.
const FRAME_MARGINS: Vec2 = Vec2::new(26.0, 26.0);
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
        let left = layout
            .browser_rect
            .map_or(canvas.left(), |r| finite(r.right(), canvas.left()))
            + NEIGHBOUR_MARGIN;
        let mut right = layout
            .inspector_rect
            .map_or(canvas.right(), |r| finite(r.left(), canvas.right()));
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
        }
    }
}

/// Default outer rect of an expanded panel.
///
/// Prefers the corridor between the side panels, then the space below the
/// Assistant panel, then the middle of the canvas.
#[must_use]
pub fn default_geometry(spec: &PanelSpec, env: &PanelEnv) -> Rect {
    let canvas = env.canvas;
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
    };
    let anchored_y = |height: f32| match spec.anchor {
        PanelAnchor::TopCenter | PanelAnchor::TopLeft | PanelAnchor::RightSide => env.top,
        PanelAnchor::BottomCenter { .. } | PanelAnchor::BottomRight => {
            (env.bottom - height).max(env.top)
        }
    };
    // Horizontal position of a panel `width` wide within `left..right`.
    let anchored_x = |left: f32, right: f32, width: f32| match spec.anchor {
        PanelAnchor::TopCenter | PanelAnchor::BottomCenter { .. } => (left + right - width) * 0.5,
        PanelAnchor::TopLeft => left,
        PanelAnchor::BottomRight | PanelAnchor::RightSide => right - width,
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
        PanelAnchor::TopCenter | PanelAnchor::TopLeft | PanelAnchor::RightSide => {
            let window = default_geometry(spec, env);
            let x = match spec.anchor {
                PanelAnchor::RightSide => window.right() - size.x,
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
    use crate::components::panel::spec::{
        ASSISTANT, ERC, FIND, NETLIST, SCRIPT_CONSOLE, SIM_SETUP, spec as spec_of,
    };
    use crate::components::panel::state::PanelId;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1))
    }

    fn all_finite(r: Rect) -> bool {
        r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()
    }

    #[test]
    fn canvas_smaller_than_panel_pins_top_left() {
        let canvas = rect(10.0, 20.0, 110.0, 80.0);
        let pos = clamp_pos_in_canvas(Pos2::new(500.0, -500.0), canvas, Vec2::new(400.0, 300.0));
        assert_eq!(pos, Pos2::new(18.0, 28.0));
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
            for spec in [&NETLIST, &SCRIPT_CONSOLE] {
                let env = PanelEnv::new(rect(v, v, v, v), &layout, true);
                assert!(all_finite(default_geometry(spec, &env)), "{v}");
                let card = default_collapsed_pos(spec, &env, Vec2::new(v, v));
                assert!(card.x.is_finite() && card.y.is_finite(), "{v}");
            }
        }
    }

    #[test]
    fn tiny_canvas_gives_finite_geometry() {
        let env = PanelEnv::new(Rect::ZERO, &ShellLayoutSnapshot::default(), true);
        for spec in [&NETLIST, &SCRIPT_CONSOLE] {
            assert!(all_finite(default_geometry(spec, &env)));
        }
    }

    #[test]
    fn wide_corridor_centres_between_side_panels() {
        let layout = ShellLayoutSnapshot {
            browser_rect: Some(rect(0.0, 0.0, 200.0, 800.0)),
            inspector_rect: Some(rect(1000.0, 0.0, 1280.0, 800.0)),
            ..ShellLayoutSnapshot::default()
        };
        let env = PanelEnv::new(rect(0.0, 0.0, 1280.0, 800.0), &layout, true);
        let r = default_geometry(&NETLIST, &env);
        assert_eq!(r.width(), 540.0);
        assert_eq!(r.center().x, 600.0);
    }

    #[test]
    fn narrow_corridor_without_assistant_centres_on_canvas() {
        let layout = ShellLayoutSnapshot {
            browser_rect: Some(rect(0.0, 0.0, 300.0, 700.0)),
            inspector_rect: Some(rect(420.0, 0.0, 720.0, 700.0)),
            ..ShellLayoutSnapshot::default()
        };
        let env = PanelEnv::new(rect(0.0, 0.0, 720.0, 700.0), &layout, true);
        let r = default_geometry(&NETLIST, &env);
        assert_eq!(r.width(), 420.0);
        assert_eq!(r.center().x, 360.0);
    }

    #[test]
    fn narrow_corridor_falls_back_below_the_assistant() {
        let assistant = rect(440.0, 100.0, 700.0, 300.0);
        let layout = ShellLayoutSnapshot {
            browser_rect: Some(rect(0.0, 0.0, 300.0, 700.0)),
            assistant_panel_rect: Some(assistant),
            ..ShellLayoutSnapshot::default()
        };
        let env = PanelEnv::new(rect(0.0, 0.0, 720.0, 700.0), &layout, true);
        let r = default_geometry(&NETLIST, &env);
        assert!(r.top() >= assistant.bottom(), "{r:?}");
        assert_eq!(r.width(), assistant.width());
    }

    #[test]
    fn wide_spec_on_a_narrow_canvas_does_not_panic() {
        let spec = PanelSpec {
            min_size: Vec2::new(500.0, 220.0),
            ..SCRIPT_CONSOLE
        };
        let env = PanelEnv::new(
            rect(0.0, 0.0, 400.0, 600.0),
            &ShellLayoutSnapshot::default(),
            true,
        );
        assert_eq!(default_geometry(&spec, &env).width(), 500.0);
    }

    #[test]
    fn console_goes_below_the_assistant_only_when_its_minimum_height_fits() {
        let env_with_room = |assistant_bottom: f32| {
            let layout = ShellLayoutSnapshot {
                browser_rect: Some(rect(0.0, 0.0, 300.0, 700.0)),
                assistant_panel_rect: Some(rect(440.0, 100.0, 700.0, assistant_bottom)),
                ..ShellLayoutSnapshot::default()
            };
            PanelEnv::new(rect(0.0, 0.0, 720.0, 700.0), &layout, true)
        };
        let min_h = SCRIPT_CONSOLE.min_size.y + FRAME_MARGINS.y;
        // The corridor is narrow and 644 is the usable bottom.
        let tight = default_geometry(&SCRIPT_CONSOLE, &env_with_room(644.0 - 12.0 - 150.0));
        assert!(tight.top() < 482.0, "{tight:?}");
        let roomy = default_geometry(&SCRIPT_CONSOLE, &env_with_room(300.0));
        assert_eq!(roomy.top(), 312.0);
        assert!(roomy.height() >= min_h, "{roomy:?}");
    }

    #[test]
    fn frame_margins_match_the_panel_window_frame() {
        let frame = crate::style::theme::UiTheme::default().modal_frame();
        assert_eq!(frame.total_margin().sum(), FRAME_MARGINS);
    }

    fn side_panels() -> (PanelEnv, Rect, Rect) {
        let browser = rect(0.0, 0.0, 280.0, 800.0);
        let inspector = rect(1000.0, 0.0, 1280.0, 800.0);
        let layout = ShellLayoutSnapshot {
            browser_rect: Some(browser),
            inspector_rect: Some(inspector),
            ..ShellLayoutSnapshot::default()
        };
        let env = PanelEnv::new(rect(0.0, 0.0, 1280.0, 800.0), &layout, true);
        (env, browser, inspector)
    }

    #[test]
    fn corner_anchors_stay_between_the_side_panels() {
        let (env, browser, inspector) = side_panels();
        for spec in [&ERC, &FIND, &SIM_SETUP, &ASSISTANT] {
            let r = default_geometry(spec, &env);
            assert!(r.left() >= browser.right(), "{:?} {r:?}", spec.id);
            assert!(r.right() <= inspector.left(), "{:?} {r:?}", spec.id);
            let card = default_collapsed_pos(spec, &env, Vec2::new(200.0, 48.0));
            assert!(
                card.x >= browser.right() && card.x + 200.0 <= inspector.left(),
                "{:?} {card:?}",
                spec.id
            );
        }
        assert_eq!(default_geometry(&SIM_SETUP, &env).min.x, env.left);
        assert_eq!(default_geometry(&SIM_SETUP, &env).min.y, env.top);
        assert_eq!(
            default_geometry(&ERC, &env).max,
            Pos2::new(env.right, env.bottom)
        );
        let assistant = default_geometry(&ASSISTANT, &env);
        assert_eq!((assistant.right(), assistant.top()), (env.right, env.top));
    }

    #[test]
    fn corner_anchors_survive_tiny_and_non_finite_canvases() {
        for v in [0.0, 1.0, f32::NAN, f32::INFINITY] {
            let env = PanelEnv::new(rect(v, v, v, v), &ShellLayoutSnapshot::default(), true);
            for id in PanelId::ALL {
                assert!(all_finite(default_geometry(spec_of(id), &env)), "{id:?}");
            }
        }
    }
}
