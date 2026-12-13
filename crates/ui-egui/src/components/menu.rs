// SPDX-License-Identifier: GPL-3.0-or-later
//! Menu buttons that report when their menu is open.
//!
//! egui offers no way to ask whether a menu is on screen, and Esc must close
//! only the menu when one is. Every menu goes through here.

use egui::{Context, Id, InnerResponse, Key, Ui, WidgetText};

/// The same flag the waveform widget's own menus set, so Esc sees both.
fn flag() -> Id {
    ferroschem_waveform_egui::controls::menu_open_flag()
}

/// Call from inside the body of any menu, including context menus.
pub(crate) fn mark_menu_open(ctx: &Context) {
    // The pass that sees Esc still draws the menu it is closing.
    if !ctx.input(|i| i.key_pressed(Key::Escape)) {
        ctx.data_mut(|d| d.insert_temp(flag(), true));
    }
}

/// Whether a menu was drawn since the last call.
pub(crate) fn take_menu_open(ctx: &Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(flag()))
        .unwrap_or_default()
}

/// [`Ui::menu_button`] that records an open menu.
pub(crate) fn menu_button<R>(
    ui: &mut Ui,
    title: impl Into<WidgetText>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    ui.menu_button(title, |ui| {
        mark_menu_open(ui.ctx());
        add_contents(ui)
    })
}

/// Narrow enough for a column of tool names with their shortcuts.
pub(crate) const DROPDOWN_WIDTH: f32 = 250.0;
/// The card never grows past this share of the window height.
const DROPDOWN_HEIGHT_SHARE: f32 = 0.5;
/// On a small window the card keeps at least this much height.
const DROPDOWN_MIN_HEIGHT: f32 = 180.0;
const DROPDOWN_GAP: f32 = 4.0;

/// The tallest a dropdown under `anchor` may be: half the window, no
/// more than the room below the anchor, and not less than a usable minimum.
#[must_use]
pub(crate) fn dropdown_max_height(ctx: &Context, anchor: egui::Rect) -> f32 {
    let screen = ctx.screen_rect();
    let below = screen.bottom() - anchor.bottom() - DROPDOWN_GAP - 16.0;
    (screen.height() * DROPDOWN_HEIGHT_SHARE)
        .min(below)
        .max(DROPDOWN_MIN_HEIGHT)
}

/// A dropdown card under `anchor`, above everything else, for menus whose
/// open state the caller keeps (the toolbar's menus and popovers).
///
/// It always opens below its button. A long menu scrolls inside the card
/// instead of growing past the window and being pushed up over the button.
/// With `scroll` false the caller scrolls its own part of the card and should
/// size it with [`dropdown_max_height`].
pub(crate) fn dropdown<R>(
    ctx: &Context,
    id: Id,
    anchor: egui::Rect,
    theme: &crate::style::theme::UiTheme,
    width: f32,
    scroll: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    mark_menu_open(ctx);
    let max_height = dropdown_max_height(ctx, anchor);
    let shown = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(anchor.left_bottom() + egui::vec2(0.0, DROPDOWN_GAP))
        .constrain(true)
        .show(ctx, |ui| {
            theme
                .card_frame()
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_min_width(width.min(200.0));
                    ui.set_max_width(width);
                    if scroll {
                        egui::ScrollArea::vertical()
                            .id_salt(id.with("scroll"))
                            .max_height(max_height)
                            // An area lays out inside last frame's size, so a
                            // menu opened after a shorter one would stay that
                            // short; a long menu always takes the full height.
                            .min_scrolled_height(max_height)
                            .show(ui, add_contents)
                            .inner
                    } else {
                        add_contents(ui)
                    }
                })
                .inner
        });
    // An open menu stays above floating panels, even one it just opened.
    ctx.move_to_top(shown.response.layer_id);
    shown
}
