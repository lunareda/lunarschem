// SPDX-License-Identifier: GPL-3.0-or-later
//! The top bar's More menu on a phone.
//!
//! A phone's top bar has no room for Theme, the assistant, the console and
//! Preferences side by side, so on a phone they share one menu at the right
//! end and the tabs keep the room ([the plan](../../../../plan/mobile-browser-layout.md)).

use egui::Ui;

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::menu::menu_button;
use crate::shell::preferences_panel;
use crate::style::theme::UiThemeId;

/// Draw the More menu and register its button as `top.more`.
pub(crate) fn show_more_menu(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    layout: &mut ShellLayoutSnapshot,
    on_home: bool,
) {
    let more = menu_button(ui, "\u{22EF}", |ui| {
        ui.menu_button("Theme", |ui| {
            for id in UiThemeId::all() {
                let item = ui.selectable_label(ui_state.theme_id == id, id.label());
                if item.clicked() {
                    ui_state.set_theme(id);
                    ui.close_menu();
                }
                layout.register_rect(format!("top.theme.{}", id.slug()), item.rect);
            }
        });
        if ui_state.show_ai_features {
            let pending = ui_state.session.proposals().len();
            let label = if pending > 0 {
                format!("AI Assistant ({pending})")
            } else {
                "AI Assistant".to_owned()
            };
            if ui.button(label).clicked() {
                ui_state.toggle_assistant_panel();
                ui.close_menu();
            }
            layout.register("top.ai_assistant");
        }
        // The script console works on a schematic, so the start page hides it.
        if !on_home {
            if ui.button("Script Console").clicked() {
                ui_state.toggle_script_console();
                ui.close_menu();
            }
            layout.register("top.script_console");
        }
        if ui.button("Preferences").clicked() {
            preferences_panel::toggle_preferences(ui_state);
            ui.close_menu();
        }
        layout.register("top.preferences");
    });
    layout.register_rect("top.more", more.response.on_hover_text("More").rect);
}
