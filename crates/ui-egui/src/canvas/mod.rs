// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive `egui` schematic/symbol viewport canvas handling pan, zoom,
//! hit-testing, marquee box selection, `Wire`, `Place`, and drag-move tools.

pub(crate) mod clipboard;
pub(crate) mod draw;
pub(crate) mod overlay;
pub mod paint;
pub mod probe;
pub(crate) mod snap;
pub(crate) mod touch;

use std::collections::BTreeMap;

use egui::{Color32, CornerRadius, CursorIcon, Key, PointerButton, Rect};
use ferroschem_core::{Document, LayerRole, Point, Rotation};
use ferroschem_engine::{Obstacles, SelectionSet};
use ferroschem_render::{
    BoundingBox, Camera2d, DrawItem, IndexedScene, SymbolResolver, ViewportRect,
};

use crate::app::types::{
    ActiveTool, CanvasPerfStats, DragAction, DragLabelState, DragMoveState, NavigationConfig,
    OpBadge, PlaceToolState, SymbolDrawState, UiConnectivityCache, WireDrawState, WireElbowMode,
};
use crate::canvas::clipboard::{PasteToolState, UiRubberbandMode};
use crate::canvas::draw::{
    SymbolDrawCommits, finish_polygon, handle_symbol_draw_input, paint_symbol_origin_crosshair,
    paint_symbol_tool_preview,
};
use crate::canvas::overlay::{
    find_instance_label, paint_drag_label_ghost, paint_drag_move_ghost, paint_highlighted_nets,
    paint_hover_highlight, paint_marquee_preview, paint_op_badges, paint_paste_ghost,
    paint_place_ghost, paint_selected_label_highlight, paint_selection_highlights,
    paint_snap_cursor, paint_wire_crosshairs, paint_wire_junctions, paint_wire_preview,
};
use crate::canvas::paint::{
    item_layer, paint_grid, paint_item, should_skip_lod, to_color32, to_point, to_pos2,
};
use crate::canvas::probe::{
    ProbeDiffDrag, ProbeRequest, ProbeTarget, is_hierarchical_block, paint_probe_cursor_icon,
    paint_probe_diff_drag_overlay, paint_probe_target_overlay, probe_target_to_request,
    resolve_hit_net, resolve_probe_target,
};
pub use crate::canvas::snap::{HitTarget, hit_test_canvas, hit_test_document, hit_test_indexed};
use crate::canvas::snap::{SnapKind, resolve_wire_snap_indexed};
use crate::checks::erc::{ErcPanelState, paint_erc_markers};
use crate::components::panel::DockSides;

/// Interactive tool state passed into [`draw_canvas`].
pub struct CanvasToolInput<'a> {
    pub active_tool: ActiveTool,
    pub snap_to_grid: bool,
    pub grid_spacing: f64,
    pub navigation: NavigationConfig,
    pub selection: &'a SelectionSet,
    pub selected_label: Option<(usize, usize)>,
    pub marquee_anchor: &'a mut Option<Point>,
    pub wire_draw: &'a mut WireDrawState,
    pub place_tool: &'a PlaceToolState,
    pub paste_tool: Option<&'a PasteToolState>,
    pub rubberband_mode: UiRubberbandMode,
    pub symbol_draw: &'a mut SymbolDrawState,
    pub drag_move: &'a mut Option<DragMoveState>,
    pub drag_label: &'a mut Option<DragLabelState>,
    pub probe_diff_drag: &'a mut Option<ProbeDiffDrag>,
    pub connectivity: Option<&'a UiConnectivityCache>,
    pub highlighted_nets: &'a BTreeMap<String, u8>,
    pub selected_net: Option<&'a str>,
    pub op_badges: &'a [OpBadge],
    pub show_op_badges: bool,
    pub erc_panel: &'a ErcPanelState,
    pub active_hier_path: &'a str,
    /// Dock sides on screen, whose resize handles the canvas must leave free.
    pub docked: DockSides,
    /// The canvas palette's selection and net highlight colours.
    pub selection_color: Color32,
    pub highlight_colors: [Color32; 8],
}

/// Frame-by-frame interaction output from [`draw_canvas`].
#[derive(Debug, Clone, Default)]
pub struct CanvasOutput {
    pub hovered_world: Option<Point>,
    pub hovered_hit: HitTarget,
    pub clicked_hit: Option<(HitTarget, bool)>,
    pub select_for_drag: Option<HitTarget>,
    pub probe_request: Option<ProbeRequest>,
    pub marquee_box: Option<(Point, Point, bool, bool)>,
    pub wire_commit: Option<(Point, Point, WireElbowMode)>,
    pub place_commit: Option<Point>,
    pub paste_commit: Option<(Point, bool)>,
    pub draw_commits: SymbolDrawCommits,
    pub move_commit: Option<(f64, f64, Rotation, bool)>,
    pub label_move_commit: Option<(usize, usize, f64, f64)>,
    pub cancel_tool_step: bool,
    pub panned: bool,
    pub zoomed: bool,
    pub perf_stats: CanvasPerfStats,
    /// A right click or touch long press asked for the context menu there.
    pub canvas_menu: Option<CanvasMenuRequest>,
    /// A double tap/click on an item asks for its properties.
    pub show_properties: bool,
    /// `Ctrl/Cmd + double-click` on an instance asks to descend into it.
    pub descend_instance: Option<usize>,
    /// By touch, where the part to place now waits.
    pub place_ghost: Option<Point>,
    /// By touch, where the wire tool's lens was drawn.
    pub lens: Option<Rect>,
}

/// What item was under the pointer/finger when the canvas context menu opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CanvasMenuTarget {
    #[default]
    Empty,
    Instance(usize),
    InstanceLabel(usize, usize),
    Wire(usize),
    Graphic,
    MultiSelection,
}

/// Where a right click or long press asked for the canvas menu, and what was targeted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasMenuRequest {
    pub pos: egui::Pos2,
    pub on_item: bool,
    pub target: CanvasMenuTarget,
}

pub(crate) fn menu_target_for_hit(hit: HitTarget, selection: &SelectionSet) -> CanvasMenuTarget {
    match hit {
        HitTarget::InstanceLabel(inst_idx, lbl_idx) => {
            CanvasMenuTarget::InstanceLabel(inst_idx, lbl_idx)
        }
        HitTarget::None => CanvasMenuTarget::Empty,
        _ if selection.len() > 1 && hit_is_selected(hit, selection) => {
            CanvasMenuTarget::MultiSelection
        }
        HitTarget::Instance(idx) => CanvasMenuTarget::Instance(idx),
        HitTarget::Wire(idx) => CanvasMenuTarget::Wire(idx),
        HitTarget::Pin(_)
        | HitTarget::Line(_)
        | HitTarget::Rect(_)
        | HitTarget::Arc(_)
        | HitTarget::Polygon(_)
        | HitTarget::Text(_) => CanvasMenuTarget::Graphic,
    }
}

/// Compute the unoccluded central canvas [`ViewportRect`] inside `canvas_rect` after
/// accounting for floating top ribbon, bottom pill, left browser, and right inspector.
#[must_use]
pub fn compute_unoccluded_viewport(
    canvas_rect: Rect,
    top_inset: f32,
    bottom_inset: f32,
    left_panel_width: f32,
    right_panel_width: f32,
) -> Option<ViewportRect> {
    let left = canvas_rect.left() + left_panel_width.max(0.0);
    let right = canvas_rect.right() - right_panel_width.max(0.0);
    let top = canvas_rect.top() + top_inset.max(0.0);
    let bottom = canvas_rect.bottom() - bottom_inset.max(0.0);

    let width = right - left;
    let height = bottom - top;
    // Cards that leave only a strip free would fit the drawing into the strip at a few percent
    // zoom; then a card covering an edge of the drawing is the lesser harm.
    let min_width = (canvas_rect.width() * 0.4).max(64.0);
    let min_height = (canvas_rect.height() * 0.4).max(64.0);
    if width >= min_width && height >= min_height {
        ViewportRect::new(
            f64::from(left),
            f64::from(top),
            f64::from(width),
            f64::from(height),
        )
    } else {
        ViewportRect::new(
            f64::from(canvas_rect.left()),
            f64::from(canvas_rect.top()),
            f64::from(canvas_rect.width().max(1.0)),
            f64::from(canvas_rect.height().max(1.0)),
        )
    }
}

fn snap_world_if(pt: Point, snap: bool, step: f64) -> Point {
    if snap {
        pt.snap_to_grid(step).unwrap_or(pt)
    } else {
        pt
    }
}

pub(crate) fn hit_is_selected(hit: HitTarget, selection: &SelectionSet) -> bool {
    match hit {
        HitTarget::Instance(idx) => selection.instances.contains(&idx),
        HitTarget::Wire(idx) => selection.wires.contains(&idx),
        HitTarget::Pin(idx) => selection.pins.contains(&idx),
        HitTarget::Line(idx) => selection.lines.contains(&idx),
        HitTarget::Rect(idx) => selection.rects.contains(&idx),
        HitTarget::Arc(idx) => selection.arcs.contains(&idx),
        HitTarget::Polygon(idx) => selection.polygons.contains(&idx),
        HitTarget::Text(idx) => selection.texts.contains(&idx),
        HitTarget::InstanceLabel(_, _) | HitTarget::None => false,
    }
}

fn is_draw_tool(tool: ActiveTool) -> bool {
    matches!(
        tool,
        ActiveTool::DrawPin
            | ActiveTool::DrawLine
            | ActiveTool::DrawRect
            | ActiveTool::DrawArc
            | ActiveTool::DrawPolygon
            | ActiveTool::DrawText
    )
}

fn compute_drag_delta(
    start: Point,
    end: Point,
    snap_to_grid: bool,
    grid_spacing: f64,
) -> (f64, f64) {
    let raw = Point::new(end.x - start.x, end.y - start.y);
    let snapped = snap_world_if(raw, snap_to_grid, grid_spacing);
    (snapped.x, snapped.y)
}

/// Set the next point of the wire being drawn at `world_click`, snapped: the
/// first point starts it; each next one commits a segment, and one on a pin
/// or a wire ends it.
fn set_wire_point(
    indexed: &IndexedScene,
    doc: &Document,
    camera: &Camera2d,
    tool: &mut CanvasToolInput<'_>,
    world_click: Point,
    out: &mut CanvasOutput,
) {
    let (pt, kind) = resolve_wire_snap_indexed(
        indexed,
        doc,
        world_click,
        camera.zoom,
        tool.snap_to_grid,
        tool.grid_spacing,
        tool.wire_draw.start,
    );
    out.hovered_world = Some(pt);
    if let Some(start) = tool.wire_draw.start {
        if (pt.x - start.x).abs() > 1e-6 || (pt.y - start.y).abs() > 1e-6 {
            let elbow = if tool.wire_draw.elbow_locked {
                tool.wire_draw.elbow
            } else if (pt.x - start.x).abs() >= (pt.y - start.y).abs() {
                WireElbowMode::HorizontalFirst
            } else {
                WireElbowMode::VerticalFirst
            };
            tool.wire_draw.elbow = elbow;
            out.wire_commit = Some((start, pt, elbow));
            if matches!(
                kind,
                SnapKind::Pin | SnapKind::WireEndpoint | SnapKind::WireBody
            ) {
                tool.wire_draw.start = None;
            } else {
                tool.wire_draw.start = Some(pt);
            }
            tool.wire_draw.elbow_locked = false;
        }
    } else {
        tool.wire_draw.start = Some(pt);
        tool.wire_draw.elbow_locked = false;
    }
}

/// Draw the full-bleed schematic/symbol canvas and process pointer pan, zoom, and tools.
#[allow(clippy::too_many_arguments)]
pub fn draw_canvas(
    ui: &mut egui::Ui,
    indexed: &IndexedScene,
    camera: &mut Camera2d,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    hidden_layers: &[LayerRole],
    show_grid: bool,
    mut tool: CanvasToolInput<'_>,
) -> CanvasOutput {
    let scene = &indexed.scene;
    let canvas_rect = ui.available_rect_before_wrap();
    // Leave a narrow seam strip free for dock resize handles so dragging one
    // resizes the dock instead of panning the schematic.
    let mut interact_rect = canvas_rect;
    if tool.docked.right {
        interact_rect.max.x = (canvas_rect.right() - 10.0).max(canvas_rect.left() + 16.0);
    }
    if tool.docked.left {
        interact_rect.min.x = (canvas_rect.left() + 10.0)
            .min(interact_rect.max.x - 16.0)
            .max(canvas_rect.left());
    }
    if tool.docked.bottom {
        interact_rect.max.y = (canvas_rect.bottom() - 10.0).max(canvas_rect.top() + 16.0);
    }
    let response = ui.interact(
        interact_rect,
        ui.id().with("schematic_canvas"),
        egui::Sense::click_and_drag(),
    );
    let painter = ui.painter_at(canvas_rect);

    painter.rect_filled(
        canvas_rect,
        CornerRadius::ZERO,
        to_color32(scene.background),
    );

    let mut out = CanvasOutput::default();
    let (shift_held, alt_held, space_held) =
        ui.input(|i| (i.modifiers.shift, i.modifiers.alt, i.key_down(Key::Space)));
    let select_mode = matches!(tool.active_tool, ActiveTool::Select | ActiveTool::BoxSelect);
    let nav = tool.navigation;

    let bg_pan_id = response.id.with("bg_pan");
    let mut bg_panning = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(bg_pan_id))
        .unwrap_or(false);

    // By touch, two fingers and a long press are gestures of their own, and
    // one finger dragged on the canvas pans while drawing or placing.
    let touch = touch::is_touch(ui);
    let gesture = touch
        && touch::handle_touch_gestures(
            ui,
            &response,
            camera,
            indexed,
            doc,
            resolver,
            &mut tool,
            &mut bg_panning,
            &mut out,
        );
    // By touch the part to place waits as a ghost that a drag can move.
    let touch_ghost = (touch && tool.active_tool == ActiveTool::Place && !gesture)
        .then(|| touch::handle_place_ghost(ui, &response, camera, canvas_rect, &tool, &mut out));
    let ghost_drag = touch_ghost.as_ref().is_some_and(|g| g.dragging);
    let touch_pan_tool = touch
        && !ghost_drag
        && matches!(
            tool.active_tool,
            ActiveTool::Wire | ActiveTool::Place | ActiveTool::Paste
        );
    // By touch a wire point is set when a finger lifts where it came down.
    let mut wire_tap: Option<egui::Pos2> = None;
    let lens_finger = if touch && tool.active_tool == ActiveTool::Wire {
        touch::handle_wire_press(ui, &response, gesture, |pos| wire_tap = Some(pos))
    } else {
        None
    };
    if let Some(tap) = wire_tap {
        let world = camera.screen_to_world(to_point(tap));
        set_wire_point(indexed, doc, camera, &mut tool, world, &mut out);
    }

    let pan_drag = if gesture {
        false
    } else if select_mode {
        (response.dragged_by(PointerButton::Primary) && (alt_held || space_held))
            || (response.dragged_by(PointerButton::Middle) && nav.middle_drag == DragAction::Pan)
            || (response.dragged_by(PointerButton::Secondary)
                && nav.secondary_drag == DragAction::Pan)
    } else if tool.active_tool == ActiveTool::Probe {
        response.dragged_by(PointerButton::Middle)
            || response.dragged_by(PointerButton::Secondary)
            || (response.dragged_by(PointerButton::Primary) && (alt_held || space_held))
    } else {
        response.dragged_by(PointerButton::Middle)
            || response.dragged_by(PointerButton::Secondary)
            || (response.dragged_by(PointerButton::Primary)
                && (alt_held || space_held || touch_pan_tool))
    };

    if pan_drag {
        let delta = response.drag_delta();
        if delta.x.abs() > 0.0 || delta.y.abs() > 0.0 {
            camera.pan_by_screen(to_point(delta.to_pos2()));
            out.panned = true;
        }
        *tool.marquee_anchor = None;
        *tool.drag_move = None;
        *tool.drag_label = None;
        *tool.probe_diff_drag = None;
        bg_panning = false;
    } else if gesture {
        *tool.probe_diff_drag = None;
    } else if select_mode {
        *tool.probe_diff_drag = None;
        handle_select_drag(
            ui,
            &response,
            canvas_rect,
            camera,
            indexed,
            doc,
            resolver,
            &mut tool,
            shift_held,
            alt_held,
            touch,
            &mut bg_panning,
            &mut out,
        );
    } else if tool.active_tool == ActiveTool::Probe {
        bg_panning = false;
        handle_probe_drag(
            ui,
            &response,
            canvas_rect,
            camera,
            indexed,
            doc,
            resolver,
            &mut tool,
            shift_held,
            alt_held,
            &mut out,
        );
    } else {
        bg_panning = false;
        *tool.probe_diff_drag = None;
    }
    ui.ctx().data_mut(|d| d.insert_temp(bg_pan_id, bg_panning));

    // A two-finger pinch by touch was handled with the gestures above.
    let touch_pinch = touch && ui.input(|i| i.multi_touch().is_some());
    if response.hovered() {
        let (scroll_delta, pinch_zoom, cmd_held) =
            ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.command));
        if touch_pinch {
            // Nothing more: the gesture zoomed about the fingers' centre.
        } else if (pinch_zoom - 1.0).abs() > 0.001
            && let Some(hover_pos) = response.hover_pos()
        {
            camera.zoom_at_screen_point(f64::from(pinch_zoom).clamp(0.5, 2.0), to_point(hover_pos));
            out.zoomed = true;
        } else if nav.scroll_zooms || cmd_held {
            if !cmd_held
                && scroll_delta.x.abs() > 0.5
                && scroll_delta.x.abs() >= scroll_delta.y.abs()
            {
                camera.pan_by_screen(Point::new(f64::from(scroll_delta.x), 0.0));
                out.panned = true;
            } else if scroll_delta.y.abs() > 0.01
                && let Some(hover_pos) = response.hover_pos()
            {
                let factor = (f64::from(scroll_delta.y.clamp(-240.0, 240.0)) * 0.002)
                    .exp()
                    .clamp(0.5, 2.0);
                camera.zoom_at_screen_point(factor, to_point(hover_pos));
                out.zoomed = true;
            }
        } else if scroll_delta.x.abs() > 0.01 || scroll_delta.y.abs() > 0.01 {
            camera.pan_by_screen(Point::new(
                f64::from(scroll_delta.x),
                f64::from(scroll_delta.y),
            ));
            out.panned = true;
        }
    }

    let wire_hover_snap = if tool.active_tool == ActiveTool::Wire
        && let Some(hover_pos) = response.hover_pos()
    {
        let raw = camera.screen_to_world(to_point(hover_pos));
        Some(resolve_wire_snap_indexed(
            indexed,
            doc,
            raw,
            camera.zoom,
            tool.snap_to_grid,
            tool.grid_spacing,
            tool.wire_draw.start,
        ))
    } else {
        None
    };

    if let Some((pt, _)) = wire_hover_snap {
        out.hovered_world = Some(pt);
    } else if let Some(hover_pos) = response.hover_pos() {
        let raw = camera.screen_to_world(to_point(hover_pos));
        let snap = tool.snap_to_grid
            && !matches!(tool.active_tool, ActiveTool::Select | ActiveTool::BoxSelect);
        out.hovered_world = Some(snap_world_if(raw, snap, tool.grid_spacing));
    }

    if tool.active_tool == ActiveTool::Wire
        && let Some(start) = tool.wire_draw.start
        && !tool.wire_draw.elbow_locked
        && let Some((hover_pt, _)) = wire_hover_snap
        && ((hover_pt.x - start.x).abs() > 1e-3 || (hover_pt.y - start.y).abs() > 1e-3)
    {
        tool.wire_draw.elbow = if (hover_pt.x - start.x).abs() >= (hover_pt.y - start.y).abs() {
            WireElbowMode::HorizontalFirst
        } else {
            WireElbowMode::VerticalFirst
        };
    }

    if tool.active_tool == ActiveTool::Move
        && let Some(dm) = tool.drag_move.as_mut()
        && dm.modal
        && let Some(hover_pos) = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
    {
        dm.current_world = camera.screen_to_world(to_point(hover_pos));
    }

    if !gesture
        && response.clicked_by(PointerButton::Primary)
        && let Some(click_pos) = response.interact_pointer_pos()
    {
        *tool.marquee_anchor = None;
        let world_click = camera.screen_to_world(to_point(click_pos));
        if tool.active_tool == ActiveTool::Move {
            if let Some(dm) = tool.drag_move.take() {
                let (dx, dy) = compute_drag_delta(
                    dm.start_world,
                    world_click,
                    tool.snap_to_grid,
                    tool.grid_spacing,
                );
                if dx.hypot(dy) > 1e-6 || dm.rot != Rotation::Deg0 || dm.flip {
                    out.move_commit = Some((dx, dy, dm.rot, dm.flip));
                }
                out.cancel_tool_step = true;
            }
        } else {
            *tool.drag_move = None;
            ui.ctx().data_mut(|d| d.insert_temp(bg_pan_id, false));
            match tool.active_tool {
                ActiveTool::Select | ActiveTool::BoxSelect => {
                    let tol_world = 12.0 / camera.zoom.max(0.05);
                    out.clicked_hit = Some((
                        hit_test_canvas(
                            indexed,
                            doc,
                            resolver,
                            world_click,
                            tol_world,
                            &tool.selection.instances,
                        ),
                        shift_held,
                    ));
                }
                // By touch the press itself sets the point, above.
                ActiveTool::Wire if touch => {}
                ActiveTool::Wire => {
                    set_wire_point(indexed, doc, camera, &mut tool, world_click, &mut out);
                }
                // By touch a tap moves the ghost, and Place on the bar drops it.
                ActiveTool::Place if touch => {}
                ActiveTool::Place => {
                    let pt = snap_world_if(world_click, tool.snap_to_grid, tool.grid_spacing);
                    out.place_commit = Some(pt);
                }
                ActiveTool::Paste => {
                    let pt = snap_world_if(world_click, tool.snap_to_grid, tool.grid_spacing);
                    out.paste_commit = Some((pt, shift_held));
                }
                ActiveTool::Move => {}
                ActiveTool::Probe => {
                    *tool.probe_diff_drag = None;
                    if let Some(conn) = tool.connectivity
                        && let Some(target) = resolve_probe_target(
                            indexed,
                            world_click,
                            camera.zoom,
                            alt_held,
                            doc,
                            resolver,
                            conn,
                        )
                    {
                        out.probe_request = Some(probe_target_to_request(&target, shift_held));
                    } else if let hit @ HitTarget::Instance(idx) = hit_test_canvas(
                        indexed,
                        doc,
                        resolver,
                        world_click,
                        12.0 / camera.zoom.max(0.05),
                        &tool.selection.instances,
                    ) && doc
                        .as_schematic()
                        .and_then(|sch| sch.instances.get(idx))
                        .is_some_and(|inst| is_hierarchical_block(inst, resolver))
                    {
                        out.clicked_hit = Some((hit, shift_held));
                    }
                }
                ActiveTool::DrawPin
                | ActiveTool::DrawLine
                | ActiveTool::DrawRect
                | ActiveTool::DrawArc
                | ActiveTool::DrawPolygon
                | ActiveTool::DrawText => {}
            }
        }
    }

    if touch && !gesture {
        touch::handle_double_tap(
            &response, camera, indexed, doc, resolver, &mut tool, &mut out,
        );
    }

    if !touch
        && !gesture
        && response.double_clicked_by(PointerButton::Primary)
        && let command_held = ui.input(|i| i.modifiers.command)
        && (matches!(tool.active_tool, ActiveTool::Select | ActiveTool::BoxSelect)
            || (tool.active_tool == ActiveTool::Probe && command_held))
        && let Some(click_pos) = response.interact_pointer_pos()
    {
        let world_click = camera.screen_to_world(to_point(click_pos));
        let tol_world = 12.0 / camera.zoom.max(0.05);
        let hit = hit_test_canvas(
            indexed,
            doc,
            resolver,
            world_click,
            tol_world,
            &tool.selection.instances,
        );
        match hit {
            HitTarget::None => {}
            HitTarget::Instance(idx) if command_held => {
                out.descend_instance = Some(idx);
            }
            _ => {
                out.show_properties = true;
            }
        }
    }

    // Set by the keys of the canvas: Enter in a field or a dialog is not for the polygon.
    if std::mem::take(&mut tool.symbol_draw.finish_polygon)
        && tool.active_tool == ActiveTool::DrawPolygon
    {
        finish_polygon(tool.symbol_draw, &mut out.draw_commits);
    }
    if is_draw_tool(tool.active_tool) {
        let draw_world = out.hovered_world.or_else(|| {
            response.interact_pointer_pos().map(|p| {
                snap_world_if(
                    camera.screen_to_world(to_point(p)),
                    tool.snap_to_grid,
                    tool.grid_spacing,
                )
            })
        });
        if let Some(pt) = draw_world {
            handle_symbol_draw_input(
                &response,
                camera,
                tool.active_tool,
                tool.symbol_draw,
                pt,
                &mut out.draw_commits,
            );
        }
    }

    if response.clicked_by(PointerButton::Secondary) {
        if !matches!(tool.active_tool, ActiveTool::Select | ActiveTool::BoxSelect) {
            out.cancel_tool_step = true;
        } else if !touch
            && !gesture
            && let Some(click_pos) = response.interact_pointer_pos()
        {
            let world_click = camera.screen_to_world(to_point(click_pos));
            let tol_world = 12.0 / camera.zoom.max(0.05);
            let hit = hit_test_canvas(
                indexed,
                doc,
                resolver,
                world_click,
                tol_world,
                &tool.selection.instances,
            );
            if hit != HitTarget::None && !hit_is_selected(hit, tool.selection) {
                out.clicked_hit = Some((hit, false));
            }
            let menu_target = menu_target_for_hit(hit, tool.selection);
            out.canvas_menu = Some(CanvasMenuRequest {
                pos: click_pos,
                on_item: menu_target != CanvasMenuTarget::Empty,
                target: menu_target,
            });
        }
    }

    let hovered_hit = if response.hovered()
        && !pan_drag
        && !bg_panning
        && tool.drag_move.is_none()
        && tool.drag_label.is_none()
        && tool.marquee_anchor.is_none()
        && matches!(
            tool.active_tool,
            ActiveTool::Select | ActiveTool::BoxSelect | ActiveTool::Probe
        )
        && let Some(hover_world) = out.hovered_world
    {
        let tol_world = 14.0 / camera.zoom.max(0.05);
        hit_test_canvas(
            indexed,
            doc,
            resolver,
            hover_world,
            tol_world,
            &tool.selection.instances,
        )
    } else {
        HitTarget::None
    };
    out.hovered_hit = hovered_hit;

    let hovered_probe_target = if tool.active_tool == ActiveTool::Probe
        && tool.probe_diff_drag.is_none()
        && let (Some(hover_world), Some(conn)) = (out.hovered_world, tool.connectivity)
    {
        resolve_probe_target(
            indexed,
            hover_world,
            camera.zoom,
            alt_held,
            doc,
            resolver,
            conn,
        )
    } else {
        None
    };

    let show_probe_cursor = response.hovered()
        && tool.active_tool == ActiveTool::Probe
        && !pan_drag
        && !bg_panning
        && !space_held
        && tool.drag_move.is_none()
        && tool.drag_label.is_none()
        && !touch;
    if response.hovered()
        || pan_drag
        || bg_panning
        || tool.drag_move.is_some()
        || tool.drag_label.is_some()
    {
        let cursor =
            if pan_drag || bg_panning || tool.drag_move.is_some() || tool.drag_label.is_some() {
                CursorIcon::Grabbing
            } else if space_held {
                CursorIcon::Grab
            } else if show_probe_cursor {
                CursorIcon::None
            } else if matches!(
                tool.active_tool,
                ActiveTool::Wire
                    | ActiveTool::Place
                    | ActiveTool::Paste
                    | ActiveTool::Move
                    | ActiveTool::BoxSelect
                    | ActiveTool::Probe
                    | ActiveTool::DrawPin
                    | ActiveTool::DrawLine
                    | ActiveTool::DrawRect
                    | ActiveTool::DrawArc
                    | ActiveTool::DrawPolygon
                    | ActiveTool::DrawText
            ) || tool.marquee_anchor.is_some()
            {
                CursorIcon::Crosshair
            } else if hovered_hit != HitTarget::None {
                CursorIcon::PointingHand
            } else if tool.navigation.primary_empty_drag == DragAction::Pan {
                CursorIcon::Grab
            } else {
                CursorIcon::Default
            };
        ui.ctx().set_cursor_icon(cursor);
    }

    let canvas_vp = ViewportRect::new(
        f64::from(canvas_rect.left()),
        f64::from(canvas_rect.top()),
        f64::from(canvas_rect.width().max(1.0)),
        f64::from(canvas_rect.height().max(1.0)),
    );
    if show_grid && let Some(vp) = canvas_vp {
        paint_grid(&painter, scene.grid_color, vp, camera, tool.grid_spacing);
    }

    if matches!(doc, Document::Symbol(_)) {
        paint_symbol_origin_crosshair(&painter, canvas_rect, camera);
    }

    let visible_world: Option<BoundingBox> = canvas_vp
        .and_then(|vp| camera.visible_world_bounds(vp))
        .map(|b| b.pad(16.0 / camera.zoom.max(0.05)));
    let total_items = scene.items.len();
    let mut visible_indices: Vec<usize> = Vec::new();
    if let Some(vis) = visible_world {
        indexed.query_visible_items(vis, &mut visible_indices);
    } else {
        visible_indices.extend(0..total_items);
    }

    let mut perf_stats = CanvasPerfStats {
        total_items,
        visible_items: visible_indices.len(),
        culled_items: total_items.saturating_sub(visible_indices.len()),
        ..CanvasPerfStats::default()
    };

    for &idx in &visible_indices {
        let Some(item) = scene.items.get(idx) else {
            continue;
        };
        if item_layer(item).is_some_and(|layer| hidden_layers.contains(&layer)) {
            continue;
        }
        let bounds = indexed.item_bounds.get(idx).copied().flatten();
        if should_skip_lod(item, bounds, camera.zoom) {
            perf_stats.lod_skipped += 1;
            continue;
        }
        paint_item(&painter, item, camera);
        perf_stats.drawn_items += 1;
    }

    if !hidden_layers.contains(&LayerRole::Wire) {
        let wire_color = scene
            .items
            .iter()
            .find_map(|item| match item {
                DrawItem::Line {
                    layer: LayerRole::Wire,
                    stroke,
                    ..
                } => Some(to_color32(stroke.color)),
                _ => None,
            })
            .unwrap_or(tool.selection_color);
        perf_stats.junctions_drawn =
            paint_wire_junctions(&painter, indexed, visible_world, camera, wire_color);
    }
    out.perf_stats = perf_stats;

    let badge_font_sz =
        (egui::TextStyle::Monospace.resolve(ui.style()).size * 0.80).clamp(10.0, 14.0);
    if tool.show_op_badges
        && !hidden_layers.contains(&LayerRole::SimAnnotation)
        && !tool.op_badges.is_empty()
    {
        paint_op_badges(&painter, camera, tool.op_badges, badge_font_sz);
    }

    paint_highlighted_nets(
        &painter,
        doc,
        resolver,
        camera,
        tool.connectivity,
        (tool.highlighted_nets, tool.selected_net),
        (tool.selection_color, &tool.highlight_colors),
    );

    let hover_is_selected_label = matches!(
        hovered_hit,
        HitTarget::InstanceLabel(i, l) if tool.selected_label == Some((i, l))
    );
    if hovered_hit != HitTarget::None
        && tool.active_tool != ActiveTool::Probe
        && !hit_is_selected(hovered_hit, tool.selection)
        && !hover_is_selected_label
    {
        paint_hover_highlight(
            &painter,
            doc,
            resolver,
            hovered_hit,
            camera,
            indexed.text_scale,
        );
    }
    paint_selection_highlights(
        &painter,
        doc,
        resolver,
        tool.selection,
        camera,
        tool.selection_color,
    );
    if let Some(lbl) = tool.selected_label
        && let Some((origin, lb)) = find_instance_label(doc, resolver, lbl, indexed.text_scale)
    {
        paint_selected_label_highlight(&painter, origin, &lb, camera, tool.selection_color);
    }
    paint_erc_markers(&painter, camera, tool.erc_panel, tool.active_hier_path);

    if let (Some(dd), Some(conn)) = (tool.probe_diff_drag.as_ref(), tool.connectivity) {
        let tol_world = 14.0 / camera.zoom.max(0.05);
        let hit_b = hit_test_indexed(indexed, doc, resolver, dd.current_world, tol_world);
        let net_b = resolve_hit_net(hit_b, dd.current_world, doc, resolver, conn);
        paint_probe_diff_drag_overlay(&painter, doc, conn, dd, net_b.as_deref(), camera);
    } else if let (Some(target), Some(conn), Some(hover_world)) = (
        hovered_probe_target.as_ref(),
        tool.connectivity,
        out.hovered_world,
    ) {
        paint_probe_target_overlay(&painter, doc, resolver, conn, target, hover_world, camera);
    }
    if show_probe_cursor
        && let Some(tip) = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
    {
        paint_probe_cursor_icon(&painter, tip, hovered_probe_target.as_ref(), alt_held);
    }

    let preview_accent = tool.selection_color;
    if tool.active_tool == ActiveTool::Wire
        && let Some((hover_pt, snap_kind)) = wire_hover_snap
    {
        paint_wire_crosshairs(&painter, canvas_rect, camera, hover_pt, preview_accent);
        paint_snap_cursor(&painter, camera, hover_pt, snap_kind, preview_accent);
        if let Some(start) = tool.wire_draw.start {
            // The same path the commit takes, so the preview shows any detour.
            for path in wire_pieces(doc, resolver, &tool, start, hover_pt) {
                paint_wire_preview(&painter, camera, &path, preview_accent);
            }
        }
    } else if tool.active_tool == ActiveTool::Place
        && let Some(hover_pt) = touch_ghost
            .as_ref()
            .map(|g| g.pos)
            .or(out.hovered_world.filter(|_| !touch))
    {
        paint_place_ghost(
            &painter,
            doc,
            camera,
            resolver,
            tool.place_tool,
            hover_pt,
            preview_accent,
        );
        let place_snap = if tool.snap_to_grid {
            SnapKind::Grid
        } else {
            SnapKind::Free
        };
        paint_snap_cursor(&painter, camera, hover_pt, place_snap, preview_accent);
    } else if tool.active_tool == ActiveTool::Paste
        && let Some(paste_state) = tool.paste_tool
        && let Some(hover_pt) = out.hovered_world
    {
        paint_paste_ghost(
            &painter,
            doc,
            camera,
            resolver,
            paste_state,
            hover_pt,
            preview_accent,
        );
        paint_snap_cursor(
            &painter,
            camera,
            hover_pt,
            if tool.snap_to_grid {
                SnapKind::Grid
            } else {
                SnapKind::Free
            },
            preview_accent,
        );
    } else if is_draw_tool(tool.active_tool)
        && let Some(hover_pt) = out.hovered_world
    {
        let draw_snap = if tool.snap_to_grid {
            SnapKind::Grid
        } else {
            SnapKind::Free
        };
        paint_symbol_tool_preview(
            &painter,
            camera,
            tool.active_tool,
            tool.symbol_draw,
            hover_pt,
            draw_snap,
            preview_accent,
        );
    } else if let Some(anchor_world) = *tool.marquee_anchor
        && let Some(curr_pos) = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
    {
        paint_marquee_preview(
            &painter,
            camera,
            anchor_world,
            curr_pos,
            tool.selection_color,
        );
    } else if let Some(dl) = *tool.drag_label {
        let half_step = (tool.grid_spacing * 0.5).max(2.5);
        let (dx, dy) = compute_drag_delta(
            dl.start_world,
            dl.current_world,
            tool.snap_to_grid && !alt_held,
            half_step,
        );
        let label = (dl.instance_idx, dl.label_index);
        if let Some((origin, lb)) = find_instance_label(doc, resolver, label, indexed.text_scale) {
            paint_drag_label_ghost(
                &painter,
                origin,
                &lb,
                Point::new(dx, dy),
                camera,
                preview_accent,
            );
        }
    } else if let Some(dm) = *tool.drag_move {
        let (dx, dy) = compute_drag_delta(
            dm.start_world,
            dm.current_world,
            tool.snap_to_grid,
            tool.grid_spacing,
        );
        paint_drag_move_ghost(
            &painter,
            doc,
            resolver,
            tool.selection,
            camera,
            Point::new(dx, dy),
            dm.rot,
            dm.flip,
            tool.snap_to_grid.then_some(tool.grid_spacing),
            tool.rubberband_mode,
            preview_accent,
        );
    }

    // By touch, a finger held still in the wire tool shows a lens above it.
    // egui stops hovering a long-held finger, so the lens snaps on its own.
    let lens_snap = lens_finger.map(|finger| {
        resolve_wire_snap_indexed(
            indexed,
            doc,
            camera.screen_to_world(to_point(finger)),
            camera.zoom,
            tool.snap_to_grid,
            tool.grid_spacing,
            tool.wire_draw.start,
        )
    });
    if let (Some(finger), Some((point, snap))) = (lens_finger, lens_snap) {
        let route = tool
            .wire_draw
            .start
            .map(|start| wire_pieces(doc, resolver, &tool, start, point))
            .unwrap_or_default();
        let view = touch::LensView {
            point,
            snap,
            route: &route,
            accent: preview_accent,
        };
        let lens = touch::paint_lens(
            ui,
            canvas_rect,
            camera,
            indexed,
            hidden_layers,
            finger,
            &view,
        );
        out.lens = Some(lens);
    }

    out
}

/// What a click at `end` would draw: nothing when there is no clear way.
fn wire_pieces(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    tool: &CanvasToolInput<'_>,
    start: Point,
    end: Point,
) -> Vec<Vec<Point>> {
    Obstacles::of(doc, resolver)
        .draw(start, end, tool.wire_draw.elbow, tool.grid_spacing)
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn handle_probe_drag(
    ui: &egui::Ui,
    response: &egui::Response,
    canvas_rect: Rect,
    camera: &Camera2d,
    indexed: &IndexedScene,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    tool: &mut CanvasToolInput<'_>,
    shift_held: bool,
    alt_held: bool,
    out: &mut CanvasOutput,
) {
    if response.drag_started_by(PointerButton::Primary) && !alt_held {
        let start_pos = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| response.interact_pointer_pos())
            .unwrap_or(canvas_rect.center());
        let start_world = camera.screen_to_world(to_point(start_pos));
        if let Some(conn) = tool.connectivity
            && let Some(ProbeTarget::Voltage { net }) = resolve_probe_target(
                indexed,
                start_world,
                camera.zoom,
                false,
                doc,
                resolver,
                conn,
            )
        {
            *tool.probe_diff_drag = Some(ProbeDiffDrag {
                net_a: net,
                start_world,
                current_world: start_world,
            });
        }
    }

    if response.dragged_by(PointerButton::Primary)
        && let Some(dd) = tool.probe_diff_drag.as_mut()
        && let Some(pos) = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
    {
        dd.current_world = camera.screen_to_world(to_point(pos));
    }

    if response.drag_stopped_by(PointerButton::Primary) {
        if let Some(dd) = tool.probe_diff_drag.take()
            && let Some(ep) = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.interact_pos()))
        {
            let start_screen = to_pos2(camera.world_to_screen(dd.start_world));
            if start_screen.distance(ep) >= 6.0
                && let Some(conn) = tool.connectivity
            {
                let end_world = camera.screen_to_world(to_point(ep));
                let tol_world = 14.0 / camera.zoom.max(0.05);
                let hit = hit_test_indexed(indexed, doc, resolver, end_world, tol_world);
                if let Some(net_b) = resolve_hit_net(hit, end_world, doc, resolver, conn)
                    && !net_b.eq_ignore_ascii_case(&dd.net_a)
                {
                    out.probe_request = Some(ProbeRequest::Differential {
                        net_a: dd.net_a,
                        net_b,
                        new_pane: shift_held,
                    });
                }
            }
        }
    } else if !response.dragged_by(PointerButton::Primary) {
        *tool.probe_diff_drag = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_select_drag(
    ui: &egui::Ui,
    response: &egui::Response,
    canvas_rect: Rect,
    camera: &mut Camera2d,
    indexed: &IndexedScene,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    tool: &mut CanvasToolInput<'_>,
    shift_held: bool,
    alt_held: bool,
    touch: bool,
    bg_panning: &mut bool,
    out: &mut CanvasOutput,
) {
    let aux_marquee_drag = (response.dragged_by(PointerButton::Middle)
        && tool.navigation.middle_drag == DragAction::MarqueeSelect)
        || (response.dragged_by(PointerButton::Secondary)
            && tool.navigation.secondary_drag == DragAction::MarqueeSelect);

    if aux_marquee_drag {
        if tool.marquee_anchor.is_none() {
            let start_pos = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
                .unwrap_or(canvas_rect.center());
            *tool.marquee_anchor = Some(camera.screen_to_world(to_point(start_pos)));
        }
        *tool.drag_move = None;
        *tool.drag_label = None;
        *bg_panning = false;
    } else if response.dragged_by(PointerButton::Primary) {
        if tool.drag_move.is_none()
            && tool.drag_label.is_none()
            && tool.marquee_anchor.is_none()
            && !*bg_panning
        {
            let start_pos = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
                .unwrap_or(canvas_rect.center());
            let start_world = camera.screen_to_world(to_point(start_pos));
            let tol_world = 12.0 / camera.zoom.max(0.05);
            let hit = hit_test_canvas(
                indexed,
                doc,
                resolver,
                start_world,
                tol_world,
                &tool.selection.instances,
            );
            if tool.active_tool == ActiveTool::BoxSelect || shift_held {
                *tool.marquee_anchor = Some(start_world);
            } else if !touch && let HitTarget::InstanceLabel(inst_idx, lbl_idx) = hit {
                if !tool.selection.instances.contains(&inst_idx) {
                    out.select_for_drag = Some(hit);
                }
                *tool.drag_label = Some(DragLabelState {
                    instance_idx: inst_idx,
                    label_index: lbl_idx,
                    start_world,
                    current_world: start_world,
                });
            } else if hit_is_selected(hit, tool.selection) {
                *tool.drag_move = Some(DragMoveState {
                    start_world,
                    current_world: start_world,
                    rot: Rotation::Deg0,
                    flip: false,
                    modal: false,
                });
            } else if !touch && tool.active_tool == ActiveTool::Select && hit != HitTarget::None {
                out.select_for_drag = Some(hit);
                *tool.drag_move = Some(DragMoveState {
                    start_world,
                    current_world: start_world,
                    rot: Rotation::Deg0,
                    flip: false,
                    modal: false,
                });
            } else if !touch && tool.navigation.primary_empty_drag == DragAction::MarqueeSelect {
                *tool.marquee_anchor = Some(start_world);
            } else {
                // By touch one finger always pans; a box is a long press,
                // then a drag.
                *bg_panning = true;
            }
        }

        if *bg_panning {
            let delta = response.drag_delta();
            if delta.x.abs() > 0.0 || delta.y.abs() > 0.0 {
                camera.pan_by_screen(to_point(delta.to_pos2()));
                out.panned = true;
            }
        } else if let Some(dl) = tool.drag_label.as_mut()
            && let Some(pos) = response
                .interact_pointer_pos()
                .or_else(|| response.hover_pos())
        {
            dl.current_world = camera.screen_to_world(to_point(pos));
        } else if let Some(dm) = tool.drag_move.as_mut()
            && let Some(pos) = response
                .interact_pointer_pos()
                .or_else(|| response.hover_pos())
        {
            dm.current_world = camera.screen_to_world(to_point(pos));
        }
    }

    let stopped_primary = response.drag_stopped_by(PointerButton::Primary);
    let stopped_aux = response.drag_stopped_by(PointerButton::Middle)
        || response.drag_stopped_by(PointerButton::Secondary);
    if stopped_primary || stopped_aux {
        *bg_panning = false;
        let end_pos = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()));

        if stopped_primary && let Some(dl) = tool.drag_label.take() {
            let start_screen = to_pos2(camera.world_to_screen(dl.start_world));
            if let Some(ep) = end_pos
                && start_screen.distance(ep) >= 3.0
            {
                let end_world = camera.screen_to_world(to_point(ep));
                let half_step = (tool.grid_spacing * 0.5).max(2.5);
                let (dx, dy) = compute_drag_delta(
                    dl.start_world,
                    end_world,
                    tool.snap_to_grid && !alt_held,
                    half_step,
                );
                if dx.hypot(dy) > 1e-6 {
                    out.label_move_commit = Some((dl.instance_idx, dl.label_index, dx, dy));
                }
            }
        } else if stopped_primary && let Some(dm) = tool.drag_move.take() {
            let start_screen = to_pos2(camera.world_to_screen(dm.start_world));
            if let Some(ep) = end_pos
                && (start_screen.distance(ep) >= 4.0 || dm.rot != Rotation::Deg0 || dm.flip)
            {
                let end_world = camera.screen_to_world(to_point(ep));
                let (dx, dy) = compute_drag_delta(
                    dm.start_world,
                    end_world,
                    tool.snap_to_grid,
                    tool.grid_spacing,
                );
                if dx.hypot(dy) > 1e-6 || dm.rot != Rotation::Deg0 || dm.flip {
                    out.move_commit = Some((dx, dy, dm.rot, dm.flip));
                }
            }
        } else if let Some(start_world) = tool.marquee_anchor.take()
            && let Some(ep) = end_pos
        {
            let start_screen = to_pos2(camera.world_to_screen(start_world));
            if start_screen.distance(ep) >= 4.0 {
                let end_world = camera.screen_to_world(to_point(ep));
                let crossing = end_world.x < start_world.x;
                out.marquee_box = Some((start_world, end_world, crossing, shift_held));
            }
        } else {
            *tool.drag_move = None;
            *tool.drag_label = None;
        }
    } else if !response.dragged_by(PointerButton::Primary) && !aux_marquee_drag {
        *bg_panning = false;
    }
}

#[cfg(test)]
mod tests;
