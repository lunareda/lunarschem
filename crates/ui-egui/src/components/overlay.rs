// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Overlay`]: the surface under dialogs, the command palette and pickers.

use egui::{Area, Context, Id, Modal, Order, Pos2, Rect, Sense, Ui, UiKind, pos2};

use crate::style::theme::UiTheme;

/// Where the surface goes inside its bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Centre,
    /// `top` below the top edge, centred for a body `width` wide.
    TopCentre {
        top: f32,
        width: f32,
    },
    /// Along the bottom edge, as wide as the bounds, `height` tall.
    Bottom {
        height: f32,
    },
    /// Along the right edge, as tall as the bounds, `width` wide, moved
    /// `shift` to the right while it is dragged away.
    Right {
        width: f32,
        shift: f32,
    },
    /// Its top left corner at `below`, or its bottom left one at `above` where there is more room.
    At {
        below: Pos2,
        above: Pos2,
    },
    /// In the bottom right corner, `margin` in from both edges: a notice.
    Corner {
        margin: f32,
    },
}

/// A framed surface above everything else.
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct Overlay {
    id: Id,
    bounds: Rect,
    place: Place,
    backdrop: bool,
    order: Order,
}

/// What became of one frame of an [`Overlay`].
pub struct OverlayResponse<R> {
    pub inner: R,
    /// The framed surface, without the backdrop.
    pub rect: Rect,
    /// The backdrop was clicked. The click reached nothing else.
    pub clicked_outside: bool,
}

impl Overlay {
    pub fn centred(id: Id, bounds: Rect) -> Self {
        Self {
            id,
            bounds,
            place: Place::Centre,
            backdrop: false,
            order: Order::Foreground,
        }
    }

    pub fn top_centre(id: Id, bounds: Rect, top: f32, width: f32) -> Self {
        Self {
            place: Place::TopCentre { top, width },
            ..Self::centred(id, bounds)
        }
    }

    /// A surface along the bottom edge of `bounds`, `height` tall: a sheet.
    /// The body fills it.
    pub fn bottom(id: Id, bounds: Rect, height: f32) -> Self {
        Self {
            place: Place::Bottom { height },
            ..Self::centred(id, bounds)
        }
    }

    /// A surface along the right edge of `bounds`, `width` wide and as tall as
    /// the bounds, moved `shift` to the right: a side sheet.
    pub fn right(id: Id, bounds: Rect, width: f32, shift: f32) -> Self {
        Self {
            place: Place::Right {
                width,
                shift: shift.max(0.0),
            },
            ..Self::centred(id, bounds)
        }
    }

    /// A surface in the bottom right corner of `bounds`, `margin` in from
    /// the edges, as large as its body: a notice that leaves the rest usable.
    pub fn corner(id: Id, bounds: Rect, margin: f32) -> Self {
        Self {
            place: Place::Corner { margin },
            ..Self::centred(id, bounds)
        }
    }

    /// A small surface that belongs to `anchor`, such as a list at the text cursor: under it, or
    /// over it in the lower half of `bounds`.
    pub fn at(id: Id, bounds: Rect, anchor: Rect) -> Self {
        Self {
            place: Place::At {
                below: anchor.left_bottom(),
                above: anchor.left_top(),
            },
            ..Self::centred(id, bounds)
        }
    }

    /// Dim everything behind, and give it no pointer input or keyboard focus.
    pub fn backdrop(mut self, backdrop: bool) -> Self {
        self.backdrop = backdrop;
        self
    }

    /// Keep this surface under the panels and dialogs: a hint that is part of the canvas.
    pub fn under_panels(mut self) -> Self {
        self.order = Order::Middle;
        self
    }

    pub fn show<R>(
        self,
        ctx: &Context,
        theme: &UiTheme,
        body: impl FnOnce(&mut Ui) -> R,
    ) -> OverlayResponse<R> {
        let screen = ctx.screen_rect();
        let usable = |r: Rect| r.is_finite() && r.is_positive();
        let bounds = if usable(self.bounds) {
            self.bounds
        } else {
            screen
        };
        let area = Area::new(self.id)
            .kind(UiKind::Modal)
            .sense(Sense::hover())
            .order(self.order)
            .interactable(true);
        let area = match self.place {
            Place::Centre => area
                .pivot(egui::Align2::CENTER_CENTER)
                .fixed_pos(finite_or(bounds.center(), Pos2::ZERO)),
            Place::TopCentre { top, width } => {
                let pos = pos2(bounds.center().x - width * 0.5, bounds.top() + top);
                area.fixed_pos(finite_or(pos, bounds.min))
            }
            Place::Bottom { height } => {
                let pos = pos2(bounds.left(), bounds.bottom() - height);
                area.fixed_pos(finite_or(pos, bounds.min))
            }
            Place::Right { width, shift } => {
                let pos = pos2(bounds.right() - width + shift, bounds.top());
                area.fixed_pos(finite_or(pos, bounds.min))
            }
            Place::At { below, above } => {
                let area = area.constrain_to(bounds);
                if above.y > bounds.center().y {
                    area.pivot(egui::Align2::LEFT_BOTTOM)
                        .fixed_pos(finite_or(above, bounds.min))
                } else {
                    area.fixed_pos(finite_or(below, bounds.min))
                }
            }
            Place::Corner { margin } => {
                let pos = pos2(bounds.right() - margin, bounds.bottom() - margin);
                area.pivot(egui::Align2::RIGHT_BOTTOM)
                    .fixed_pos(finite_or(pos, bounds.max))
            }
        };
        let frame = theme.modal_frame();
        // A sheet's body fills the surface, whatever it draws.
        let fill = match self.place {
            Place::Bottom { height } => {
                Some(egui::vec2(bounds.width(), height) - frame.total_margin().sum())
            }
            Place::Right { width, .. } => {
                Some(egui::vec2(width, bounds.height()) - frame.total_margin().sum())
            }
            _ => None,
        };
        let body = move |ui: &mut Ui| {
            if let Some(size) = fill.filter(|s| s.x > 0.0 && s.y > 0.0) {
                ui.set_min_size(size);
                ui.set_max_size(size);
            }
            body(ui)
        };

        if !self.backdrop {
            let shown = area.show(ctx, |ui| frame.show(ui, body).inner);
            let rect = if fill.is_some() {
                shown.response.rect.intersect(bounds)
            } else {
                shown.response.rect
            };
            return OverlayResponse {
                inner: shown.inner,
                rect,
                clicked_outside: false,
            };
        }

        let shown = Modal::new(self.id)
            .area(area)
            .frame(frame)
            .backdrop_color(theme.backdrop)
            .show(ctx, body);
        // Windows opened or raised later must not end up above the backdrop.
        // Not while a popup is open: it shares this order and must stay on top.
        if !ctx.memory(egui::Memory::any_popup_open) {
            ctx.move_to_top(shown.response.layer_id);
        }
        let rect = if fill.is_some() {
            shown.response.rect.intersect(bounds)
        } else {
            shown.response.rect
        };
        OverlayResponse {
            clicked_outside: shown.backdrop_response.clicked(),
            rect,
            inner: shown.inner,
        }
    }
}

fn finite_or(pos: Pos2, fallback: Pos2) -> Pos2 {
    if pos.x.is_finite() && pos.y.is_finite() {
        pos
    } else {
        fallback
    }
}
