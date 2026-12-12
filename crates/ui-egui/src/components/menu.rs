// SPDX-License-Identifier: GPL-3.0-or-later
//! Menu buttons that report when their menu is open.
//!
//! egui offers no way to ask whether a menu is on screen, and Esc must close
//! only the menu when one is. Every menu goes through here.

use egui::{Context, Id, InnerResponse, Key, Ui, WidgetText};

fn flag() -> Id {
    Id::new("ferroschem_menu_open")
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
