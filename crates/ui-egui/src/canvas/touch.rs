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
use crate::canvas::paint::{to_point, to_pos2};
use crate::canvas::snap::{HitTarget, hit_test_canvas};
use crate::canvas::{
    CanvasMenuRequest, CanvasMenuTarget, CanvasOutput, CanvasToolInput, menu_target_for_hit,
};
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
    target: CanvasMenuTarget,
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
            *tool.drag_label = None;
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

    // In the wire tool a held finger shows the lens and sets a point when it
    // lifts, so a long press is not a gesture there.
    if response.long_touched()
        && tool.active_tool != ActiveTool::Wire
        && let Some(origin) = response.interact_pointer_pos().or(latest)
    {
        let hit = pick(
            camera,
            indexed,
            doc,
            resolver,
            origin,
            &tool.selection.instances,
        );
        if hit != HitTarget::None && tool.active_tool == ActiveTool::Select {
            // Select what is under the finger, adding nothing to a selection
            // that already holds it.
            if !crate::canvas::hit_is_selected(hit, tool.selection) {
                out.clicked_hit = Some((hit, false));
            }
        }
        *tool.drag_move = None;
        *tool.drag_label = None;
        *bg_panning = false;
        gesture.long_press = Some(LongPress {
            origin,
            last: origin,
            target: menu_target_for_hit(hit, tool.selection),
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
                    on_item: press.target != CanvasMenuTarget::Empty,
                    target: press.target,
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
            if pick(
                camera,
                indexed,
                doc,
                resolver,
                pos,
                &tool.selection.instances,
            ) == HitTarget::None
            {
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
    selected_instances: &std::collections::BTreeSet<usize>,
) -> HitTarget {
    let world: Point = camera.screen_to_world(to_point(pos));
    hit_test_canvas(
        indexed,
        doc,
        resolver,
        world,
        TOUCH_PICK_REACH / camera.zoom.max(0.05),
        selected_instances,
    )
}

/// How far, in points, from the ghost's anchor a press still picks it up.
const GHOST_REACH: f32 = 48.0;

/// The part to place by touch, and whether the finger is dragging it.
pub(crate) struct TouchGhost {
    /// Where the ghost is drawn this frame.
    pub pos: Point,
    /// The press moves the ghost, so the canvas must not pan.
    pub dragging: bool,
}

/// By touch, the part to place waits as a ghost: it starts at the centre of
/// the view, a drag that starts on it moves it (snapped), and a tap elsewhere
/// moves it there. Place on the selection bar drops it. A new position is
/// put in `out.place_ghost`.
pub(crate) fn handle_place_ghost(
    ui: &Ui,
    response: &egui::Response,
    camera: &Camera2d,
    canvas_rect: egui::Rect,
    tool: &CanvasToolInput<'_>,
    out: &mut CanvasOutput,
) -> TouchGhost {
    let snap = |p: Point| super::snap_world_if(p, tool.snap_to_grid, tool.grid_spacing);
    let mut pos = match tool.place_tool.touch_ghost {
        Some(pos) => pos,
        None => {
            let centre = snap(camera.screen_to_world(to_point(canvas_rect.center())));
            out.place_ghost = Some(centre);
            centre
        }
    };
    let id = response.id.with("touch_ghost_drag");
    // While dragging: the ghost's screen offset from the finger.
    let mut drag: Option<egui::Vec2> = ui.ctx().data(|d| d.get_temp(id)).flatten();
    let (origin, latest, primary_down) = ui.input(|i| {
        (
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
            i.pointer.primary_down(),
        )
    });
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = origin
    {
        let anchor = to_pos2(camera.world_to_screen(pos));
        if anchor.distance(origin) <= GHOST_REACH {
            drag = Some(anchor - origin);
        }
    }
    if let Some(offset) = drag {
        if let Some(finger) = latest {
            let moved = snap(camera.screen_to_world(to_point(finger + offset)));
            if moved != pos {
                pos = moved;
                out.place_ghost = Some(pos);
            }
        }
        if !primary_down {
            drag = None;
        }
    } else if response.clicked_by(egui::PointerButton::Primary)
        && let Some(tap) = response.interact_pointer_pos()
    {
        pos = snap(camera.screen_to_world(to_point(tap)));
        out.place_ghost = Some(pos);
    }
    let dragging = drag.is_some();
    ui.ctx().data_mut(|d| d.insert_temp(id, drag));
    TouchGhost { pos, dragging }
}

/// How far a finger may slide before its press counts as a pan, not a tap.
const TAP_SLOP: f32 = 8.0;

/// A press in the wire tool, followed between frames.
#[derive(Clone, Copy, Debug)]
struct WirePress {
    /// Where the finger was last seen; the pointer is gone once it lifts.
    last: Pos2,
    origin: Pos2,
    /// Slid too far (a pan) or joined by a second finger.
    spoiled: bool,
}

/// By touch, a wire point is set where the finger lifts, if it lifted about
/// where it came down, however long it was held. Returns where the finger is
/// while it is held still, for the lens; `set_point` is called with the
/// screen point when a press ends as a tap.
pub(crate) fn handle_wire_press(
    ui: &Ui,
    response: &egui::Response,
    gesture: bool,
    mut set_point: impl FnMut(Pos2),
) -> Option<Pos2> {
    let id = response.id.with("touch_wire_press");
    let mut press: Option<WirePress> = ui.ctx().data(|d| d.get_temp(id)).flatten();
    let (latest, primary_down, multi) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.primary_down(),
            i.multi_touch().is_some(),
        )
    });
    if press.is_none()
        && primary_down
        && response.is_pointer_button_down_on()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        press = Some(WirePress {
            last: latest.unwrap_or(origin),
            origin,
            spoiled: false,
        });
    }
    let mut lens = None;
    if let Some(mut p) = press {
        if let Some(pos) = latest {
            p.last = pos;
        }
        if gesture || multi || p.last.distance(p.origin) > TAP_SLOP {
            p.spoiled = true;
        }
        if primary_down {
            if !p.spoiled {
                lens = Some(p.last);
            }
            press = Some(p);
        } else {
            if !p.spoiled {
                set_point(p.last);
            }
            press = None;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, press));
    lens
}

/// Side of the square lens, and its gap above the finger.
const LENS_SIDE: f32 = 116.0;
const LENS_GAP: f32 = 60.0;
/// How much the lens magnifies.
const LENS_ZOOM: f64 = 2.5;

/// What the lens shows besides the canvas: the snapped point, how it snaps,
/// and the wire's route to it when one is under way.
pub(crate) struct LensView<'a> {
    pub point: Point,
    pub snap: crate::canvas::snap::SnapKind,
    pub route: &'a [Vec<Point>],
    pub accent: egui::Color32,
}

/// A magnifier above the finger, so the point it hides can be seen: the
/// canvas around the snapped point, magnified, with the point and any pin it
/// will join. Below the finger when there is no room above.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_lens(
    ui: &Ui,
    canvas_rect: egui::Rect,
    camera: &Camera2d,
    indexed: &IndexedScene,
    hidden_layers: &[ferroschem_core::LayerRole],
    finger: Pos2,
    view: &LensView<'_>,
) -> egui::Rect {
    use crate::canvas::paint::{item_layer, paint_item, to_color32};

    let half = LENS_SIDE / 2.0;
    let mut centre = egui::pos2(finger.x, finger.y - LENS_GAP - half);
    if centre.y - half < canvas_rect.top() + 4.0 {
        centre.y = finger.y + LENS_GAP + half;
    }
    centre.x = centre.x.clamp(
        canvas_rect.left() + half + 4.0,
        (canvas_rect.right() - half - 4.0).max(canvas_rect.left() + half + 4.0),
    );
    let rect = egui::Rect::from_center_size(centre, egui::Vec2::splat(LENS_SIDE));
    let painter = ui.painter_at(rect);
    let scene = &indexed.scene;
    let corner = egui::CornerRadius::same(16);
    painter.rect_filled(rect, corner, to_color32(scene.background));

    let mut lens_cam = *camera;
    lens_cam.set_zoom(camera.zoom * LENS_ZOOM);
    if let Some(vp) = ferroschem_render::ViewportRect::new(
        f64::from(rect.left()),
        f64::from(rect.top()),
        f64::from(rect.width()),
        f64::from(rect.height()),
    ) {
        lens_cam.center_on(view.point, vp);
        let mut visible = Vec::new();
        if let Some(bounds) = lens_cam.visible_world_bounds(vp) {
            indexed.query_visible_items(bounds, &mut visible);
        }
        for idx in visible {
            let Some(item) = scene.items.get(idx) else {
                continue;
            };
            if item_layer(item).is_some_and(|layer| hidden_layers.contains(&layer)) {
                continue;
            }
            paint_item(&painter, item, &lens_cam);
        }
    }
    for route in view.route {
        crate::canvas::overlay::paint_wire_preview(&painter, &lens_cam, route, view.accent);
    }
    crate::canvas::overlay::paint_snap_cursor(
        &painter,
        &lens_cam,
        view.point,
        view.snap,
        view.accent,
    );
    ui.painter().rect_stroke(
        rect,
        corner,
        egui::Stroke::new(2.0_f32, view.accent),
        egui::StrokeKind::Outside,
    );
    rect
}
