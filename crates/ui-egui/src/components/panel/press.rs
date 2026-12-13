// SPDX-License-Identifier: GPL-3.0-or-later
//! Telling a move or resize of a floating panel from a click.

use egui::{Id, LayerId, Order, Pos2, Rect, Vec2};

use super::geometry::clamp_pos_in_canvas;

/// A primary press that began on a window, remembered until release.
#[derive(Debug, Clone, Copy)]
pub(super) struct Press {
    origin: Pos2,
    /// The window when pressed.
    pub(super) window: Rect,
    /// The pointer has gone further than a click does.
    pub(super) dragging: bool,
    /// Last pass that saw the press, to discard one left over from a hidden window.
    pass: u64,
}

impl Press {
    /// Whether the press was close enough to the left or top side to resize it.
    pub(super) fn near_left_top(&self, ctx: &egui::Context) -> (bool, bool) {
        let reach = ctx.style().interaction.resize_grab_radius_corner;
        (
            self.origin.x <= self.window.left() + reach,
            self.origin.y <= self.window.top() + reach,
        )
    }

    /// Whether the press landed on the window's top edge from inside, away
    /// from its corners: that is the header, so it moves the window.
    pub(super) fn on_header_edge(&self, ctx: &egui::Context) -> bool {
        on_header_edge(ctx, self.window, self.origin)
    }

    /// The largest outer size a resize from this press can reach on the canvas.
    pub(super) fn room(&self, ctx: &egui::Context, canvas: Rect, position: Pos2) -> Vec2 {
        let (left, top) = self.near_left_top(ctx);
        let inner = canvas.shrink(8.0);
        Vec2::new(
            if left {
                self.window.right() - inner.left()
            } else {
                inner.right() - position.x
            },
            if top {
                self.window.bottom() - inner.top()
            } else {
                inner.bottom() - position.y
            },
        )
    }
}

/// Whether `pos` lies inside `window` where egui would resize it from the top
/// edge but not from a corner. The header is drawn there, so a drag there moves
/// the window instead; above the edge it still resizes.
pub(super) fn on_header_edge(ctx: &egui::Context, window: Rect, pos: Pos2) -> bool {
    let interaction = &ctx.style().interaction;
    let side = interaction.resize_grab_radius_side;
    let corner = interaction.resize_grab_radius_corner;
    window.contains(pos)
        && pos.y <= window.top() + side
        && pos.x > window.left() + corner
        && pos.x < window.right() - corner
}

/// egui's own id for moving a window by its background.
fn move_id(window: Id) -> Id {
    window.with("move")
}

/// Where to put a window so that it ends up at `position`.
///
/// egui moves a dragged window itself, by all the pointer's travel this frame,
/// including a jump onto a button before pressing it. The panel host decides
/// where windows go, so that travel is taken back in advance.
pub(super) fn before_egui_moves(ctx: &egui::Context, window: Id, position: Pos2) -> Pos2 {
    if ctx.is_being_dragged(move_id(window)) {
        position - ctx.input(|i| i.pointer.delta())
    } else {
        position
    }
}

pub(super) fn forget_press(ctx: &egui::Context, window: Id) {
    ctx.data_mut(|d| d.remove::<Press>(window.with("press")));
}

/// The press held on `window`, decided once on the frame the button goes down.
///
/// Still returned on the release frame, then forgotten.
pub(super) fn latched_press(
    ctx: &egui::Context,
    window: Id,
    rect: Option<Rect>,
    resizable: bool,
) -> Option<Press> {
    let key = window.with("press");
    let pass = ctx.cumulative_pass_nr();
    let (pressed, down, released, origin) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer
                .press_origin()
                .or_else(|| i.pointer.interact_pos()),
        )
    });
    let mut press = if pressed {
        let layer = LayerId::new(Order::Foreground, window);
        rect.zip(origin)
            .filter(|&(rect, origin)| press_hits(ctx, layer, rect, origin, resizable))
            .map(|(rect, origin)| Press {
                origin,
                window: rect,
                dragging: false,
                pass,
            })
    } else if down || released {
        ctx.data(|d| d.get_temp::<Press>(key))
            .filter(|p| pass.saturating_sub(p.pass) <= 1)
            .map(|p| Press { pass, ..p })
    } else {
        None
    };
    if let Some(press) = &mut press {
        let limit = ctx.options(|o| o.input_options.max_click_dist);
        press.dragging |= ctx
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|at| (at - press.origin).length() > limit);
    }
    match press {
        Some(press) if !released => ctx.data_mut(|d| d.insert_temp(key, press)),
        _ => forget_press(ctx, window),
    }
    press
}

/// Whether a press at `origin` belongs to the window on `layer`, not to
/// something overlapping or beside it.
fn press_hits(
    ctx: &egui::Context,
    layer: LayerId,
    rect: Rect,
    origin: Pos2,
    resizable: bool,
) -> bool {
    let top = ctx.layer_id_at(origin);
    if rect.contains(origin) {
        return top == Some(layer);
    }
    // Resize grab zones reach slightly outside the window.
    let reach = ctx.style().interaction.resize_grab_radius_corner;
    if !resizable || !rect.expand(reach).contains(origin) {
        return false;
    }
    let inner = rect.shrink(1.0);
    let edge = origin.clamp(inner.min, inner.max);
    let order: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    let height = |id: LayerId| order.iter().position(|&l| l == id);
    ctx.layer_id_at(edge) == Some(layer) && top.is_none_or(|top| height(top) < height(layer))
}

/// Where a move drag puts the window: as far from where it started as the
/// pointer is, including the travel it takes to tell a drag from a click.
pub(super) fn dragged_to(
    ctx: &egui::Context,
    window: Id,
    press: Press,
    canvas: Rect,
    size: Vec2,
) -> Option<Pos2> {
    // Stopping covers travel reported together with the release.
    let moving =
        ctx.is_being_dragged(move_id(window)) || ctx.drag_stopped_id() == Some(move_id(window));
    if !(press.dragging && moving) {
        return None;
    }
    let delta = ctx.input(|i| i.pointer.interact_pos())? - press.origin;
    Some(clamp_pos_in_canvas(press.window.min + delta, canvas, size))
}
