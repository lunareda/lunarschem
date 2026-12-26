// SPDX-License-Identifier: GPL-3.0-or-later
//! The top bar's More menu on a phone.
//!
//! A phone's top bar has no room for Theme, the assistant, the console and
//! Preferences side by side, so on a phone they share one menu at the right
//! end and the tabs keep the room ([the plan](../../../../plan/mobile-browser-layout.md)).

use egui::Ui;

use crate::app::LunarSchemUi;
use crate::app::types::{AppView, HomeSection, ShellLayoutSnapshot};
use crate::components::menu::menu_button;
use crate::components::panel::PanelId;
use crate::shell::preferences_panel;
use crate::style::theme::UiThemeId;

/// Room kept above the menu for the top bar and the gap under it.
const MENU_TOP_ROOM: f32 = 64.0;
/// The least height the menu keeps on a very short window.
const MENU_MIN_HEIGHT: f32 = 160.0;

/// Draw the More menu and register its button as `top.more`.
pub(crate) fn show_more_menu(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    layout: &mut ShellLayoutSnapshot,
    on_home: bool,
) {
    let more = menu_button(ui, "\u{22EF}", |ui| {
        // A phone held sideways is short, so the menu scrolls under the bar.
        let room = (ui.ctx().screen_rect().height() - MENU_TOP_ROOM).max(MENU_MIN_HEIGHT);
        egui::ScrollArea::vertical()
            .id_salt("top_more_scroll")
            .max_height(room)
            .show(ui, |ui| {
                // The themes are listed in the menu itself: a phone has no room
                // beside the menu for a submenu, which then opened under it.
                ui.label(
                    egui::RichText::new("Theme")
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
                for id in UiThemeId::all() {
                    let item = ui.selectable_label(ui_state.theme_id == id, id.label());
                    if item.clicked() {
                        ui_state.set_theme(id);
                        ui.close_menu();
                    }
                    layout.register_rect(format!("top.theme.{}", id.slug()), item.rect);
                }
                ui.separator();
                if ui_state.show_ai_features {
                    let pending = ui_state.session.proposals().len();
                    let label = if pending > 0 {
                        format!("AI Assistant ({pending})")
                    } else {
                        "AI Assistant".to_owned()
                    };
                    let item = ui.button(label);
                    if item.clicked() {
                        ui_state.toggle_assistant_panel();
                        ui.close_menu();
                    }
                    layout.register_rect("top.ai_assistant", item.rect);
                }
                // The script console works on a schematic, so the start page hides it.
                if !on_home {
                    let hist = ui.button("History");
                    if hist.clicked() {
                        ui_state.open_panel(PanelId::History);
                        ui.close_menu();
                    }
                    layout.register_rect("top.more.history", hist.rect);

                    let item = ui.button("Script Console");
                    if item.clicked() {
                        ui_state.toggle_script_console();
                        ui.close_menu();
                    }
                    layout.register_rect("top.script_console", item.rect);
                }
                let item = ui.button("Preferences");
                if item.clicked() {
                    preferences_panel::toggle_preferences(ui_state);
                    ui.close_menu();
                }
                layout.register_rect("top.preferences", item.rect);

                let shortcuts = ui.button("Keyboard Shortcuts");
                if shortcuts.clicked() {
                    ui_state.view = AppView::Workspace;
                    ui_state.shortcuts_overlay_open = true;
                    ui.close_menu();
                }
                layout.register_rect("top.more.shortcuts", shortcuts.rect);

                ui.separator();
                ui.label(
                    egui::RichText::new("Workspace")
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
                let ws_files = ui.button("Workspace Files");
                if ws_files.clicked() {
                    ui_state.view = AppView::Workspace;
                    ui_state.open_panel(PanelId::Workspace);
                    ui.close_menu();
                }
                layout.register_rect("top.more.workspace_files", ws_files.rect);

                if ui_state.workspace_ui.root.is_some() {
                    let quick = ui.button("Quick Open File...");
                    if quick.clicked() {
                        ui_state.view = AppView::Workspace;
                        ui_state.close_panel(PanelId::Workspace);
                        ui_state.toggle_quick_open();
                        ui.close_menu();
                    }
                    layout.register_rect("top.more.quick_open", quick.rect);
                }

                let ws_settings = ui.button("Workspace Settings...");
                if ws_settings.clicked() {
                    ui_state.view = AppView::Home;
                    ui_state.home_section = HomeSection::Workspace;
                    ui.close_menu();
                }
                layout.register_rect("top.more.workspace_settings", ws_settings.rect);
            });
    });
    layout.register_rect("top.more", more.response.on_hover_text("More").rect);
}
