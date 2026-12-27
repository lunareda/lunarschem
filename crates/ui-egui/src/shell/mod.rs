// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern CAD-style floating workspace shell: Top App Bar and live `History`
//! Scrubber. The canvas toolbars are in `ribbon` and `nav_pill`.

pub(crate) mod auto_collapse;
pub(crate) mod canvas_menu;
pub(crate) mod canvas_windows_ui;
pub(crate) mod close_prompt;
pub mod command_palette;
pub(crate) mod covering_tab;
pub(crate) mod empty_hint;
pub(crate) mod history_bar;
pub mod native_menu;
mod nav_pill;
pub(crate) mod panels_ui;
pub(crate) mod phone;
pub(crate) mod phone_pages;
pub(crate) mod pinned_ui;
pub(crate) mod preferences_panel;
pub(crate) mod recovery_prompt;
mod ribbon;
mod ribbon_context;
mod ribbon_menus;
mod run_menu;
pub mod run_target;
pub(crate) mod shortcuts_overlay;
pub(crate) mod status_bar;
pub(crate) mod subcircuit_dialog;
pub(crate) mod tool_actions;
pub(crate) mod toolbar;
pub mod toolbar_prefs;
pub mod tools;
pub(crate) mod top_more;
pub(crate) mod top_sim;
pub(crate) mod top_tabs;
pub(crate) mod update_notice;
pub(crate) mod windows_ui;

pub use history_bar::show_history_scrubber;
pub use nav_pill::show_bottom_nav_pill;
pub use ribbon::show_floating_ribbon;
pub use status_bar::show_status_bar;

use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Vec2};

use crate::app::LunarSchemUi;
use crate::app::types::{
    AppView, PersistenceStatus, ShellLayoutSnapshot, primary_mod_label, shift_mod_label,
};
use crate::components::button::UiButton;
use crate::components::menu::menu_button;
use crate::components::panel::PanelId;
use crate::shell::history_bar::{redo_tooltip, undo_tooltip};
use crate::shell::top_tabs::{show_tab_menu, show_tab_strip};
use crate::style::icons::{IconId, icon_button};
use crate::style::layout::{SIDEWAYS_BAR_HEIGHT, SizeClass};
use crate::style::theme::UiTheme;

/// Top Application Bar: Home, File menu, Save, Undo/Redo, multi-doc tab strip, New Tab, AI, Theme.
pub fn show_top_app_bar(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let mod_key = primary_mod_label();
    let shift_mod = shift_mod_label();
    let metrics = ui_state.typography.metrics();
    // A phone held sideways is short, so its top bar gives up some height.
    let height = if SizeClass::sideways_ctx(ctx) {
        metrics.top_bar_height.min(SIDEWAYS_BAR_HEIGHT)
    } else {
        metrics.top_bar_height
    };
    let resp = egui::TopBottomPanel::top("top_app_bar")
        .exact_height(height)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            let bar_width = ui.available_width();
            let compact = bar_width < 840.0;
            let ultra_compact = bar_width < 760.0;
            // A phone gets Theme, the assistant, the console and Preferences
            // in one More menu, so the tabs keep their room.
            let phone = SizeClass::of_ctx(ctx) == SizeClass::Phone;
            let upright_phone = phone && !SizeClass::sideways_ctx(ctx);

            // On Home, the buttons that act on a document are disabled.
            let on_home = ui_state.view == AppView::Home;
            ui.horizontal_centered(|ui| {
                // A phone opens the files from its More menu.
                if !phone {
                    show_files_toggle(ui_state, ui, theme, layout);
                }

                // On a phone's Home, with a document open, the same place takes
                // the user back to it: a phone has no tab strip to tap instead.
                let back = phone && on_home && !ui_state.tab_summaries().is_empty();
                let home_resp = if back {
                    icon_button(
                        ui,
                        IconId::ChevronLeft,
                        "Back to the schematic",
                        theme.text_primary,
                        true,
                    )
                } else {
                    top_toggle(ui, theme, IconId::Home, "Home", on_home)
                };
                if home_resp.clicked() {
                    ui_state.view = if back {
                        AppView::Workspace
                    } else {
                        AppView::Home
                    };
                }
                layout.register_rect(if back { "top.back" } else { "top.home" }, home_resp.rect);

                if !phone && !ultra_compact {
                    crate::workspace::switcher::show_workspace_switcher(
                        ui_state, ui, theme, layout,
                    );
                }

                // With the menus in the system menu bar, File lives there.
                if !ui_state.native_menu_bar() {
                    let mut chosen = None;
                    let items = native_menu::file_items(ui_state);
                    let file = menu_button(ui, "File", |ui| {
                        for item in &items {
                            let native_menu::NativeItem::Command(command) = item else {
                                ui.separator();
                                continue;
                            };
                            let keys = command
                                .shortcut
                                .replace("Shift+Cmd+", shift_mod)
                                .replace("Cmd+", mod_key);
                            let label = if keys.is_empty() {
                                command.label.clone()
                            } else {
                                format!("{}   [{keys}]", command.label)
                            };
                            let row = egui::Button::new(label);
                            if ui.add_enabled(command.enabled, row).clicked() {
                                chosen = Some(command.id.clone());
                                ui.close_menu();
                            }
                            layout.register(command.id.as_str());
                        }
                        // Only a host that installs updates offers to look for them.
                        if ui_state.app_updates().supported() {
                            ui.separator();
                            if ui.button("Check for Updates...").clicked() {
                                chosen = Some("app.update.check".to_owned());
                                ui.close_menu();
                            }
                            layout.register("file.check_updates");
                        }
                    });
                    if let Some(id) = chosen {
                        ui_state.run_menu_command(ctx, &id);
                    }
                    layout.register_rect("top.file", file.response.rect);
                }

                // On a phone, Save stays in the File menu to leave the tabs room.
                if !phone {
                    let mut save_tip = format!("Save [{mod_key}S]");
                    if let Some(kept) = &ui_state.persistence_status {
                        save_tip = format!("{save_tip}\n{}", kept.short_label());
                    }
                    if icon_button(ui, IconId::Save, &save_tip, theme.text_primary, !on_home)
                        .clicked()
                    {
                        ui_state.request_save();
                    }
                    layout.register("top.save");

                    ui.separator();
                }

                // An upright phone has Undo in the dock, and needs the room for the tabs.
                if !upright_phone {
                    let undo_tip = undo_tooltip(ui_state);
                    let can_undo = !on_home && ui_state.step_label(false).is_some();
                    if icon_button(ui, IconId::Undo, &undo_tip, theme.text_primary, can_undo)
                        .clicked()
                    {
                        ui_state.step_history(false);
                    }
                    layout.register("top.undo");
                }

                let redo_tip = redo_tooltip(ui_state);
                let can_redo = !on_home && ui_state.step_label(true).is_some();
                if icon_button(ui, IconId::Redo, &redo_tip, theme.text_primary, can_redo).clicked()
                {
                    ui_state.step_history(true);
                }
                layout.register("top.redo");

                ui.separator();

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if phone {
                        top_more::show_more_menu(ui_state, ui, layout, on_home);
                    } else {
                        let gear = icon_button(
                            ui,
                            IconId::Gear,
                            &format!("Preferences [{mod_key},]"),
                            theme.text_primary,
                            true,
                        );
                        if gear.clicked() {
                            preferences_panel::toggle_preferences(ui_state);
                        }
                        layout.register_rect("top.preferences", gear.rect);

                        let shortcuts_open = if on_home {
                            ui_state.home_section == crate::app::HomeSection::Shortcuts
                        } else {
                            ui_state.shortcuts_overlay_open
                        };
                        let shortcuts_resp = top_toggle(
                            ui,
                            theme,
                            IconId::Keyboard,
                            "Keyboard Shortcuts [?]",
                            shortcuts_open,
                        );
                        if shortcuts_resp.clicked() {
                            shortcuts_overlay::toggle_shortcuts(ui_state);
                        }
                        layout.register_rect("top.shortcuts", shortcuts_resp.rect);

                        let theme_resp = icon_button(
                            ui,
                            IconId::Palette,
                            &format!("UI Theme ({})", ui_state.theme_id.label()),
                            theme.text_primary,
                            true,
                        );
                        theme_menu(ui_state, ui, &theme_resp, layout);
                        layout.register_rect("top.theme", theme_resp.rect);

                        if ui_state.offers_assistant() {
                            let pending = ui_state.session.proposals().len();
                            let label = ui_state.assistant_button_name();
                            let open = ui_state.panels.assistant.open;
                            let mut button = UiButton::new()
                                .icon(IconId::Sparkles)
                                .selected(open)
                                .tooltip(&label);
                            // Edits that wait for a yes are worth the room.
                            let count = match (ui_state.show_ai_features || compact, pending) {
                                (true, _) => pending.to_string(),
                                // To someone without AI features the bare number says nothing.
                                (false, 1) => "1 edit to approve".to_owned(),
                                (false, _) => format!("{pending} edits to approve"),
                            };
                            if pending > 0 {
                                button = button.label(&count);
                            }
                            let resp = button.paint(ui, theme.accent);
                            if resp.clicked() {
                                ui_state.toggle_assistant_panel();
                            }
                            layout.register_rect("top.ai_assistant", resp.rect);
                        }

                        // The script console works on a schematic, so the start page hides it.
                        if !on_home {
                            let console_resp = top_toggle(
                                ui,
                                theme,
                                IconId::Terminal,
                                "Script Console [Ctrl+`]",
                                ui_state.panels.script_console.open,
                            );
                            if console_resp.clicked() {
                                ui_state.toggle_script_console();
                            }
                            layout.register_rect("top.script_console", console_resp.rect);
                        }
                    }

                    // That all is well stands at Save and on the start page.
                    let trouble = ui_state.persistence_status.as_ref();
                    if let Some(status) = trouble.filter(|s| s.needs_attention()) {
                        let resp = render_persistence_badge(ui, status, theme, ultra_compact);
                        layout.register_rect("top.persistence_status", resp.rect);
                    }

                    // The start page has nothing to run, which its greyed button says.
                    if !on_home || !compact {
                        top_sim::show_top_sim(ui_state, ui, theme, layout, compact);
                    }

                    // The buttons on the right are placed first, so the tabs
                    // get exactly the room that is left and can never cover them.
                    let width = ui.available_width().max(0.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, ui.available_height()),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                            if phone {
                                show_tab_menu(ui_state, ui, theme, layout, width);
                            } else {
                                show_tab_strip(ui_state, ui, theme, layout, width);
                            }
                        },
                    );
                });
            });
        });
    layout.top_bar_rect = Some(resp.response.rect);
}

/// A button of the top bar that is on or off. Its name is the tooltip: the room belongs to the tabs.
fn top_toggle(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    icon: IconId,
    name: &str,
    on: bool,
) -> egui::Response {
    UiButton::new()
        .icon(icon)
        .selected(on)
        .tooltip(name)
        .paint(ui, theme.text_primary)
}

/// The button at the left end of the bar that shows and hides the workspace's files. Without a
/// workspace, the panel offers to open or make one.
fn show_files_toggle(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let id = PanelId::Workspace;
    // Home covers the panels, and a collapsed panel shows no files.
    let on_home = ui_state.view == AppView::Home;
    let collapsed = ui_state.panels.get(id).collapsed;
    let shown = !on_home && !collapsed && ui_state.panels.is_shown(id, ui_state.has_schematic());
    let button = top_toggle(ui, theme, IconId::SplitLeft, "Workspace Files", shown);
    if button.clicked() {
        ui_state.view = AppView::Workspace;
        if shown {
            ui_state.toggle_panel(id);
        } else {
            ui_state.open_panel(id);
            if collapsed {
                ui_state.set_panel_collapsed(id, false);
            }
        }
    }
    layout.register_rect("top.workspace_files", button.rect);
}

/// Render a compact local-persistence / offline status pill with a descriptive hover tooltip.
pub(crate) fn render_persistence_badge(
    ui: &mut egui::Ui,
    status: &PersistenceStatus,
    theme: &UiTheme,
    compact_dot_only: bool,
) -> egui::Response {
    let (dot_color, text_color) = match status {
        PersistenceStatus::Loading => (theme.text_muted, theme.text_muted),
        PersistenceStatus::SavedLocal { offline: false } => (theme.success, theme.text_muted),
        PersistenceStatus::SavedLocal { offline: true } => (theme.accent, theme.text_primary),
        PersistenceStatus::Saving { .. } => (theme.accent, theme.accent),
        PersistenceStatus::Partly { .. } | PersistenceStatus::Error { .. } => {
            (theme.danger, theme.danger)
        }
    };
    let inner = Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(theme.pill_rounding))
        .inner_margin(Margin::symmetric(if compact_dot_only { 6 } else { 8 }, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.0, dot_color);
                if !compact_dot_only {
                    ui.label(
                        RichText::new(status.short_label())
                            .small()
                            .color(text_color),
                    );
                }
            });
        });
    inner.response.on_hover_text(status.detail_tooltip())
}

/// The top bar's theme button opens a list of every app theme.
fn theme_menu(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    button: &egui::Response,
    layout: &mut ShellLayoutSnapshot,
) {
    let popup_id = ui.make_persistent_id("top.theme.menu");
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        button,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            crate::components::menu::mark_menu_open(ui.ctx());
            ui.set_min_width(170.0);
            for id in crate::style::theme::UiThemeId::all() {
                let item = ui
                    .selectable_label(ui_state.theme_id == id, id.label())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if item.clicked() {
                    ui_state.set_theme(id);
                }
                layout.register_rect(format!("top.theme.{}", id.slug()), item.rect);
            }
        },
    );
}
