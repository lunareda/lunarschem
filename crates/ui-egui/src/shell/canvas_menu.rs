// SPDX-License-Identifier: GPL-3.0-or-later
//! The canvas menu a long press opens by touch: what can be done with the
//! item under the finger, or with the canvas there
//! ([the plan](../../../../plan/mobile-browser-layout.md), section 4).
//!
//! The commands are the toolbar's own, so they read and behave the same.
//! On a phone the menu becomes an action sheet in a later phase.

use egui::{Context, Id, Rect, Ui};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::menu::dropdown;
use crate::components::panel::PanelId;
use crate::shell::{tool_actions, tools};
use crate::style::theme::UiTheme;

/// Commands for the item a long press picked.
const ON_ITEM: &[&str] = &[
    "edit.rotate",
    "edit.mirror",
    "edit.duplicate",
    "edit.copy",
    "edit.cut",
    "edit.delete",
];

/// Commands for empty canvas, after Select All.
const ON_CANVAS: &[&str] = &["edit.paste", "view.fit"];

const MENU_WIDTH: f32 = 220.0;

/// One row of the menu.
enum Entry {
    Properties,
    SelectAll,
    Tool(&'static tools::Tool),
}

/// Draw the canvas menu if a long press opened it.
pub(crate) fn show_canvas_menu(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(request) = ui_state.canvas_menu else {
        return;
    };
    let entries: Vec<Entry> = if request.on_item {
        std::iter::once(Entry::Properties)
            .chain(
                ON_ITEM
                    .iter()
                    .filter_map(|id| tools::tool(id))
                    .map(Entry::Tool),
            )
            .collect()
    } else {
        std::iter::once(Entry::SelectAll)
            .chain(
                ON_CANVAS
                    .iter()
                    .filter_map(|id| tools::tool(id))
                    .map(Entry::Tool),
            )
            .collect()
    };

    let mut chosen: Option<usize> = None;
    let anchor = Rect::from_center_size(request.pos, egui::Vec2::ZERO);
    let shown = dropdown(
        ctx,
        Id::new("canvas_touch_menu"),
        anchor,
        theme,
        MENU_WIDTH,
        true,
        |ui: &mut Ui| {
            ui.set_min_width(MENU_WIDTH - 12.0);
            for (index, entry) in entries.iter().enumerate() {
                let (label, enabled, key) = match entry {
                    Entry::Properties => (
                        "Properties".into(),
                        true,
                        "canvas_menu.properties".to_owned(),
                    ),
                    Entry::SelectAll => (
                        "Select All".into(),
                        true,
                        "canvas_menu.select_all".to_owned(),
                    ),
                    Entry::Tool(tool) => (
                        tool_actions::label(ui_state, tool),
                        tool_actions::enabled(ui_state, tool).is_ok(),
                        format!("canvas_menu.{}", tool.id),
                    ),
                };
                let item = ui.add_enabled(
                    enabled,
                    egui::Button::new(label.as_ref())
                        .min_size(egui::vec2(ui.available_width(), 0.0)),
                );
                if item.clicked() {
                    chosen = Some(index);
                }
                layout.register_rect(key, item.rect);
            }
        },
    );
    layout.register_rect("canvas_menu", shown.response.rect);

    if let Some(index) = chosen {
        ui_state.canvas_menu = None;
        match entries[index] {
            Entry::Properties => ui_state.open_panel(PanelId::Inspector),
            Entry::SelectAll => ui_state.execute_palette_command("sel.all"),
            Entry::Tool(tool) => tool_actions::run(ui_state, ctx, tool),
        }
        return;
    }
    // A press anywhere else, or Esc, closes it.
    let (pressed_at, escape) = ctx.input(|i| {
        (
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten(),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if escape || pressed_at.is_some_and(|pos| !shown.response.rect.contains(pos)) {
        ui_state.canvas_menu = None;
    }
}
