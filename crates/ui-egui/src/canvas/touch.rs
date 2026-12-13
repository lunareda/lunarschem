// SPDX-License-Identifier: GPL-3.0-or-later
//! Touch gestures on the canvas, used in touch mode only
//! ([the plan](../../../../plan/mobile-browser-layout.md), section 4).
//!
//! One finger still arrives as the primary pointer, so a tap and a drag go
//! through the canvas's usual handling; what differs by touch is chosen there
//! with [`InputMode`]. This module adds what a mouse has no form of:
//!
//! - Two fingers pinch to zoom and drag to pan at the same time, about the
//!   centre of the fingers. Once two fingers are down, the one-finger action
//!   under way is dropped with nothing left behind, and the press does
//!   nothing else until every finger is lifted.
//! - A long press selects the item under the finger. Lifted in place, it
//!   opens the canvas menu; dragged on, it draws a selection box. egui ends
//!   its own drag on a long press, so the box follows the raw pointer.

use egui::{Pos2, Ui};
use ferroschem_core::{Document, Point};
use ferroschem_render::{Camera2d, IndexedScene, SymbolResolver};

use crate::app::types::ActiveTool;
use crate::canvas::paint::to_point;
use crate::canvas::snap::{HitTarget, hit_test_indexed};
use crate::canvas::{CanvasMenuRequest, CanvasOutput, CanvasToolInput};
use crate::style::layout::InputMode;

/// How far a finger moves after a long press before it draws a box.
const BOX_START_DISTANCE: f32 = 8.0;
/// The reach of a tap or long press around the finger, in points.
pub(crate) const TOUCH_PICK_REACH: f64 = 12.0;

/// What a touch press has done so far, kept between frames.
#[derive(Clone, Copy, Debug, Default)]
struct Gesture {
    /// Two fingers came down during this press.
    two_fingers: bool,
    /// A long press, waiting to be lifted (menu) or dragged (box).
    long_press: Option<LongPress>,
}

#[derive(Clone, Copy, Debug)]
struct LongPress {
    origin: Pos2,
    /// Where the finger was last seen; the pointer is gone once it lifts.
    last: Pos2,
    on_item: bool,
    boxing: bool,
}

/// Whether the canvas is used by touch this frame.
pub(crate) fn is_touch(ui: &Ui) -> bool {
    InputMode::of_ctx(ui.ctx()) == InputMode::Touch
}

/// Run the touch gestures for this frame. Returns true when the press belongs
/// to a gesture here, so that the canvas skips its one-finger handling.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_touch_gestures(
    ui: &Ui,
    response: &egui::Response,
    camera: &mut Camera2d,
    indexed: &IndexedScene,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    tool: &mut CanvasToolInput<'_>,
    bg_panning: &mut bool,
    out: &mut CanvasOutput,
) -> bool {
    let id = response.id.with("touch_gesture");
    let mut gesture: Gesture = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    let (multi, pressed, primary_down, latest) = ui.input(|i| {
        (
            i.multi_touch(),
            i.pointer.any_pressed(),
            i.pointer.primary_down(),
            i.pointer.latest_pos(),
        )
    });

    // A new press starts a new gesture.
    if pressed && multi.is_none() {
        gesture = Gesture::default();
    }

    if let Some(multi) = multi
        && (gesture.two_fingers || response.rect.contains(multi.center_pos))
    {
        if !gesture.two_fingers {
            // Drop the one-finger action: a move or a box is only committed
            // when the finger lifts, so nothing is left behind.
            *tool.marquee_anchor = None;
            *tool.drag_move = None;
            *bg_panning = false;
            gesture = Gesture {
                two_fingers: true,
                long_press: None,
            };
        }
        let pan = multi.translation_delta;
        if pan.x.abs() > 0.0 || pan.y.abs() > 0.0 {
            camera.pan_by_screen(to_point(pan.to_pos2()));
            out.panned = true;
        }
        if (multi.zoom_delta - 1.0).abs() > 0.0001 {
            camera.zoom_at_screen_point(
                f64::from(multi.zoom_delta).clamp(0.5, 2.0),
                to_point(multi.center_pos),
            );
            out.zoomed = true;
        }
    }
    if gesture.two_fingers {
        ui.ctx().data_mut(|d| d.insert_temp(id, gesture));
        return true;
    }

    if response.long_touched()
        && let Some(origin) = response.interact_pointer_pos().or(latest)
    {
        let hit = pick(camera, indexed, doc, resolver, origin);
        if hit != HitTarget::None && tool.active_tool == ActiveTool::Select {
            // Select what is under the finger, adding nothing to a selection
            // that already holds it.
            if !crate::canvas::hit_is_selected(hit, tool.selection) {
                out.clicked_hit = Some((hit, false));
            }
        }
        *tool.drag_move = None;
        *bg_panning = false;
        gesture.long_press = Some(LongPress {
            origin,
            last: origin,
            on_item: hit != HitTarget::None,
            boxing: false,
        });
    }

    let handled = if let Some(mut press) = gesture.long_press {
        let selecting = matches!(tool.active_tool, ActiveTool::Select | ActiveTool::BoxSelect);
        if let Some(pos) = latest {
            press.last = pos;
        }
        let pos = press.last;
        if primary_down {
            if !press.boxing && selecting && pos.distance(press.origin) > BOX_START_DISTANCE {
                press.boxing = true;
                *tool.marquee_anchor = Some(camera.screen_to_world(to_point(press.origin)));
            }
            gesture.long_press = Some(press);
        } else {
            if press.boxing {
                if let Some(anchor) = tool.marquee_anchor.take() {
                    let end = camera.screen_to_world(to_point(pos));
                    out.marquee_box = Some((anchor, end, end.x < anchor.x, false));
                }
            } else if selecting {
                out.canvas_menu = Some(CanvasMenuRequest {
                    pos: press.origin,
                    on_item: press.on_item,
                });
            }
            gesture.long_press = None;
        }
        true
    } else {
        false
    };
    ui.ctx().data_mut(|d| d.insert_temp(id, gesture));
    handled
}

/// A double tap: on an item, show its properties; on empty canvas, zoom in a
/// step there; while drawing a wire, end it.
pub(crate) fn handle_double_tap(
    response: &egui::Response,
    camera: &mut Camera2d,
    indexed: &IndexedScene,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    tool: &mut CanvasToolInput<'_>,
    out: &mut CanvasOutput,
) {
    if !response.double_clicked() {
        return;
    }
    let Some(pos) = response.interact_pointer_pos() else {
        return;
    };
    match tool.active_tool {
        ActiveTool::Select | ActiveTool::BoxSelect => {
            if pick(camera, indexed, doc, resolver, pos) == HitTarget::None {
                camera.zoom_at_screen_point(DOUBLE_TAP_ZOOM, to_point(pos));
                out.zoomed = true;
            } else {
                out.show_properties = true;
            }
        }
        ActiveTool::Wire => tool.wire_draw.start = None,
        _ => {}
    }
}

/// How much a double tap on empty canvas zooms in.
const DOUBLE_TAP_ZOOM: f64 = 1.5;

/// The item under a screen point, within a finger's reach.
fn pick(
    camera: &Camera2d,
    indexed: &IndexedScene,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    pos: Pos2,
) -> HitTarget {
    let world: Point = camera.screen_to_world(to_point(pos));
    hit_test_indexed(
        indexed,
        doc,
        resolver,
        world,
        TOUCH_PICK_REACH / camera.zoom.max(0.05),
    )
}
