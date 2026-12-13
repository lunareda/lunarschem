// SPDX-License-Identifier: GPL-3.0-or-later
//! [`Sheet`]: a surface that rises from the bottom of the screen on phones,
//! with a grip to drag it between three heights. On a phone held sideways it
//! opens from the right instead, as a side sheet at most
//! [`SIDE_SHEET_MAX_WIDTH`] wide and as tall as its bounds. Built on
//! [`Overlay`].

use egui::{Align, Context, CornerRadius, Id, Layout, Rect, RichText, Sense, Ui, Vec2};

use super::overlay::Overlay;
use crate::style::icons::{IconId, icon_button};
use crate::style::layout::{SIDE_SHEET_MAX_WIDTH, SizeClass};
use crate::style::theme::UiTheme;

/// The heights a sheet rests at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetStop {
    /// A strip with the grip, the title and the first rows.
    Peek,
    /// Half of its bounds.
    #[default]
    Half,
    /// All of its bounds but a strip at the top.
    Full,
}

/// Height of the peek strip.
const PEEK_HEIGHT: f32 = 160.0;
/// Room kept above a full sheet, so the screen behind still shows.
const FULL_GAP: f32 = 12.0;
/// Height of the strip the grip is drawn in, and dragged by.
const GRIP_STRIP: f32 = 28.0;
/// Dragged below this share of the peek height, the sheet closes.
const CLOSE_SHARE: f32 = 0.6;
/// A side sheet dragged right by more than this share of its width closes.
const SIDE_CLOSE_SHARE: f32 = 0.4;

impl SheetStop {
    const ALL: [Self; 3] = [Self::Peek, Self::Half, Self::Full];

    /// Height of the sheet at this stop inside `bounds`.
    fn height(self, bounds: Rect) -> f32 {
        let full = (bounds.height() - FULL_GAP).max(0.0);
        match self {
            Self::Peek => PEEK_HEIGHT.min(full),
            Self::Half => (bounds.height() * 0.5).clamp(PEEK_HEIGHT.min(full), full),
            Self::Full => full,
        }
    }

    /// The stop whose height is nearest to `height`.
    fn nearest(height: f32, bounds: Rect) -> Self {
        Self::ALL
            .into_iter()
            .min_by(|a, b| {
                let da = (a.height(bounds) - height).abs();
                let db = (b.height(bounds) - height).abs();
                da.total_cmp(&db)
            })
            .unwrap_or_default()
    }
}

/// What a sheet keeps between frames.
#[derive(Debug, Clone, Copy, Default)]
struct SheetMemory {
    stop: SheetStop,
    /// Height under the finger while the grip is dragged.
    dragged: Option<f32>,
    /// How far a side sheet is pulled to the right while its grip is dragged.
    shifted: Option<f32>,
}

/// A sheet along the bottom of `bounds`, with a grip, a title and a close
/// button over the caller's body.
#[must_use]
pub struct Sheet<'a> {
    id: Id,
    bounds: Rect,
    title: &'a str,
    initial: SheetStop,
    backdrop: bool,
    side: Option<bool>,
}

/// What became of one frame of a [`Sheet`].
pub struct SheetResponse<R> {
    pub inner: R,
    /// The whole sheet.
    pub rect: Rect,
    /// The strip the grip is dragged by.
    pub grip: Rect,
    /// The close button.
    pub close: Rect,
    /// Closed by its button, by a drag down, or by a tap on the backdrop.
    pub closed: bool,
    pub stop: SheetStop,
}

impl<'a> Sheet<'a> {
    pub fn new(id: Id, bounds: Rect, title: &'a str) -> Self {
        Self {
            id,
            bounds,
            title,
            initial: SheetStop::Half,
            backdrop: false,
            side: None,
        }
    }

    /// Open from the right (`true`) or from the bottom (`false`). Left unset,
    /// a sheet opens from the right on a phone held sideways.
    pub fn side(mut self, side: bool) -> Self {
        self.side = Some(side);
        self
    }

    /// The stop it opens at.
    pub fn initial(mut self, stop: SheetStop) -> Self {
        self.initial = stop;
        self
    }

    /// Dim what is behind and close on a tap there.
    pub fn backdrop(mut self, backdrop: bool) -> Self {
        self.backdrop = backdrop;
        self
    }

    /// Forget where the sheet `id` was left, so it opens at its first stop.
    pub fn forget(ctx: &Context, id: Id) {
        ctx.data_mut(|d| d.remove::<SheetMemory>(id.with("sheet")));
    }

    pub fn show<R>(
        self,
        ctx: &Context,
        theme: &UiTheme,
        body: impl FnOnce(&mut Ui) -> R,
    ) -> SheetResponse<R> {
        let memory_id = self.id.with("sheet");
        let mut memory = ctx
            .data(|d| d.get_temp::<SheetMemory>(memory_id))
            .unwrap_or(SheetMemory {
                stop: self.initial,
                dragged: None,
                shifted: None,
            });
        let bounds = self.bounds;
        let side = self.side.unwrap_or_else(|| SizeClass::sideways_ctx(ctx));
        let height = memory.dragged.unwrap_or_else(|| memory.stop.height(bounds));
        let width = side_width(bounds);
        let mut closed = false;
        let mut grip = Rect::NOTHING;
        let mut close = Rect::NOTHING;
        let overlay = if side {
            Overlay::right(self.id, bounds, width, memory.shifted.unwrap_or(0.0))
        } else {
            Overlay::bottom(self.id, bounds, height)
        };
        let shown = overlay.backdrop(self.backdrop).show(ctx, theme, |ui| {
            let strip_width = ui.available_width();
            let (strip, response) =
                ui.allocate_exact_size(Vec2::new(strip_width, GRIP_STRIP), Sense::click_and_drag());
            grip = strip;
            let bar = Rect::from_center_size(strip.center(), Vec2::new(40.0, 5.0));
            ui.painter()
                .rect_filled(bar, CornerRadius::same(3), theme.text_muted);
            if side {
                // A side sheet has one size; dragged right far enough, it closes.
                if response.dragged() {
                    let start = memory.shifted.unwrap_or(0.0);
                    memory.shifted = Some((start + response.drag_delta().x).clamp(0.0, width));
                }
                if response.drag_stopped() {
                    let at = memory.shifted.take().unwrap_or(0.0);
                    closed = at > width * SIDE_CLOSE_SHARE;
                }
            } else {
                if response.dragged() {
                    let start = memory.dragged.unwrap_or(height);
                    memory.dragged = Some(
                        (start - response.drag_delta().y)
                            .clamp(0.0, SheetStop::Full.height(bounds)),
                    );
                }
                if response.drag_stopped() {
                    let at = memory.dragged.take().unwrap_or(height);
                    if at < SheetStop::Peek.height(bounds) * CLOSE_SHARE {
                        closed = true;
                    } else {
                        memory.stop = SheetStop::nearest(at, bounds);
                    }
                } else if response.clicked() {
                    // A tap on the grip opens it fully, or back to half.
                    memory.stop = if memory.stop == SheetStop::Full {
                        SheetStop::Half
                    } else {
                        SheetStop::Full
                    };
                }
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.title).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = icon_button(ui, IconId::Close, "Close", theme.text_primary, true);
                    close = button.rect;
                    closed |= button.clicked();
                });
            });
            ui.separator();
            body(ui)
        });
        closed |= shown.clicked_outside;
        if closed {
            Self::forget(ctx, self.id);
        } else {
            ctx.data_mut(|d| d.insert_temp(memory_id, memory));
        }
        SheetResponse {
            inner: shown.inner,
            rect: shown.rect,
            grip,
            close,
            closed,
            stop: if side { SheetStop::Full } else { memory.stop },
        }
    }
}

/// Width of a side sheet inside `bounds`.
fn side_width(bounds: Rect) -> f32 {
    SIDE_SHEET_MAX_WIDTH.min(bounds.width()).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_grow_and_fit_their_bounds() {
        let bounds = Rect::from_min_size(egui::pos2(0.0, 44.0), Vec2::new(390.0, 700.0));
        let [peek, half, full] = SheetStop::ALL.map(|s| s.height(bounds));
        assert!(peek < half && half < full);
        assert!(full <= bounds.height());
        assert_eq!(SheetStop::nearest(half + 10.0, bounds), SheetStop::Half);
        assert_eq!(SheetStop::nearest(full, bounds), SheetStop::Full);
    }

    #[test]
    fn a_side_sheet_is_never_wider_than_its_cap_or_its_bounds() {
        let wide = Rect::from_min_size(egui::pos2(0.0, 36.0), Vec2::new(844.0, 354.0));
        assert_eq!(side_width(wide), SIDE_SHEET_MAX_WIDTH);
        let narrow = Rect::from_min_size(egui::pos2(0.0, 36.0), Vec2::new(300.0, 354.0));
        assert_eq!(side_width(narrow), 300.0);
    }

    #[test]
    fn a_short_screen_keeps_the_stops_in_order() {
        let bounds = Rect::from_min_size(egui::pos2(0.0, 36.0), Vec2::new(844.0, 150.0));
        let [peek, half, full] = SheetStop::ALL.map(|s| s.height(bounds));
        assert!(peek <= half && half <= full && full <= bounds.height());
    }
}
