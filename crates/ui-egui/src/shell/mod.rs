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

use crate::app::FerroSchemUi;
use crate::app::types::{
    AppView, NetlistExportFormat, PersistenceStatus, ShellLayoutSnapshot, primary_mod_label,
    shift_mod_label,
};
use crate::components::menu::menu_button;
use crate::components::panel::PanelId;
use crate::shell::history_bar::{redo_tooltip, undo_tooltip};
use crate::shell::top_tabs::{show_tab_menu, show_tab_strip};
use crate::style::icons::{IconId, icon_button, icon_label_button};
use crate::style::layout::{SIDEWAYS_BAR_HEIGHT, SizeClass};
use crate::style::theme::UiTheme;

/// Top Application Bar: Home, File menu, Save, Undo/Redo, multi-doc tab strip, New Tab, AI, Theme.
pub fn show_top_app_bar(
    ui_state: &mut FerroSchemUi,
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
                } else if ultra_compact {
                    icon_button(ui, IconId::Home, "Home", theme.text_primary, true)
                } else {
                    icon_label_button(ui, IconId::Home, "Home", on_home, theme.text_primary)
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
                    let file = menu_button(ui, "File", |ui| {
                        if ui.button(format!("New Schematic   [{mod_key}N]")).clicked() {
                            ui_state.open_new_tab();
                            ui_state.view = AppView::Workspace;
                            ui.close_menu();
                        }
                        layout.register("file.new");

                        if ui.button("New Symbol").clicked() {
                            ui_state.open_new_symbol_tab();
                            ui.close_menu();
                        }
                        layout.register("file.new_symbol");

                        if ui.button(format!("Open...   [{mod_key}O]")).clicked() {
                            ui_state.request_open_file();
                            ui.close_menu();
                        }
                        layout.register("file.open");

                        if ui.button("New Layout").clicked() {
                            ui_state.new_layout();
                            ui.close_menu();
                        }
                        layout.register("file.new_layout");

                        if ui.button("Open Layout...").clicked() {
                            ui_state.request_open_layout();
                            ui.close_menu();
                        }
                        layout.register("file.open_layout");

                        if ui.button("Open Waveforms...").clicked() {
                            ui_state.request_open_waveforms();
                            ui.close_menu();
                        }
                        layout.register("file.open_waveforms");

                        ui.separator();

                        let readonly = ui_state.env_status.runtime
                            == crate::app::types::HostRuntimeKind::WebWasm;
                        if !readonly {
                            if ui.button("New Workspace...").clicked() {
                                ui_state.open_new_workspace_dialog();
                                ui.close_menu();
                            }
                            layout.register("file.new_workspace");
                        }
                        if ui.button("Open Workspace...").clicked() {
                            ui_state.request_open_workspace();
                            ui.close_menu();
                        }
                        layout.register("file.open_workspace");

                        let ws_open = ui_state.workspace_ui.root.is_some();
                        if ui
                            .add_enabled(ws_open, egui::Button::new("Add Folder to Workspace..."))
                            .clicked()
                        {
                            ui_state.request_add_workspace_folder();
                            ui.close_menu();
                        }
                        layout.register("file.add_workspace_folder");

                        if ui
                            .add_enabled(ws_open, egui::Button::new("Close Workspace"))
                            .clicked()
                        {
                            ui_state.close_window_workspace();
                            ui.close_menu();
                        }
                        layout.register("file.close_workspace");

                        ui.separator();

                        if ui.button(format!("Save   [{mod_key}S]")).clicked() {
                            ui_state.request_save();
                            ui.close_menu();
                        }
                        layout.register("file.save");

                        if ui.button(format!("Save As...   [{shift_mod}S]")).clicked() {
                            ui_state.request_save_as();
                            ui.close_menu();
                        }
                        layout.register("file.save_as");

                        let can_export_netlist = ui_state.session.document.as_schematic().is_some();
                        if ui
                            .add_enabled(can_export_netlist, egui::Button::new("Export SPICE..."))
                            .clicked()
                        {
                            ui_state.request_export_netlist(NetlistExportFormat::Spice);
                            ui.close_menu();
                        }
                        layout.register("file.export_spice");

                        if ui
                            .add_enabled(can_export_netlist, egui::Button::new("Export Verilog..."))
                            .clicked()
                        {
                            ui_state.request_export_netlist(NetlistExportFormat::Verilog);
                            ui.close_menu();
                        }
                        layout.register("file.export_verilog");

                        if ui
                            .add_enabled(can_export_netlist, egui::Button::new("Export VHDL..."))
                            .clicked()
                        {
                            ui_state.request_export_netlist(NetlistExportFormat::Vhdl);
                            ui.close_menu();
                        }
                        layout.register("file.export_vhdl");

                        if ui.button("Export for xschem...").clicked() {
                            ui_state.request_export_xschem();
                            ui.close_menu();
                        }
                        layout.register("file.export_xschem");

                        if can_export_netlist {
                            ui.separator();
                            if ui.button("Make Symbol from Schematic").clicked() {
                                let _ = ui_state.make_symbol_from_active_schematic("classic");
                                ui.close_menu();
                            }
                            layout.register("file.make_symbol");

                            if ui.button("Make Symbol (Power Top/Bottom)").clicked() {
                                let _ = ui_state.make_symbol_from_active_schematic("power_tb");
                                ui.close_menu();
                            }
                            layout.register("file.make_symbol_power_tb");
                        }

                        ui.separator();

                        let windows = ui_state.panels.os_windows();
                        if ui
                            .add_enabled(windows, egui::Button::new("Move Tab to New Window"))
                            .on_disabled_hover_text("Needs the desktop app")
                            .clicked()
                        {
                            let _ = ui_state.move_tab_to_window(ui_state.active_tab_id());
                            ui.close_menu();
                        }
                        layout.register("file.move_to_window");

                        if ui.button(format!("Close Tab   [{mod_key}W]")).clicked() {
                            ui_state.close_active_tab();
                            ui.close_menu();
                        }
                        layout.register("file.close_tab");

                        // Only a host that installs updates offers to look for them.
                        if ui_state.app_updates().supported() {
                            ui.separator();
                            if ui.button("Check for Updates...").clicked() {
                                ui_state.check_for_updates();
                                ui.close_menu();
                            }
                            layout.register("file.check_updates");
                        }
                    });
                    layout.register_rect("top.file", file.response.rect);
                }

                // On a phone, Save stays in the File menu to leave the tabs room.
                if !phone {
                    let save_tip = format!("Save [{mod_key}S]");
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

                if phone && !on_home {
                    let past_state = ui_state.session.history().can_redo();
                    let hist_tip = if past_state {
                        "History (viewing past snapshot)"
                    } else {
                        "History timeline"
                    };
                    let hist_resp =
                        icon_button(ui, IconId::Clock, hist_tip, theme.text_primary, true);
                    if past_state {
                        let dot_pos = hist_resp.rect.right_top() + Vec2::new(-3.0, 4.0);
                        ui.painter().circle_filled(dot_pos, 3.0, theme.warning);
                    }
                    if hist_resp.clicked() {
                        ui_state.open_panel(PanelId::History);
                    }
                    layout.register_rect("top.history", hist_resp.rect);
                }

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

                        let theme_resp = if compact {
                            icon_button(
                                ui,
                                IconId::Palette,
                                &format!("UI Theme ({})", ui_state.theme_id.label()),
                                theme.text_primary,
                                true,
                            )
                        } else {
                            icon_label_button(
                                ui,
                                IconId::Palette,
                                ui_state.theme_id.label(),
                                false,
                                theme.text_primary,
                            )
                            .on_hover_text("UI Theme")
                        };
                        theme_menu(ui_state, ui, &theme_resp, layout);
                        layout.register_rect("top.theme", theme_resp.rect);

                        if ui_state.show_ai_features {
                            let pending = ui_state.session.proposals().len();
                            let label = if pending > 0 {
                                format!("AI Assistant ({pending})")
                            } else {
                                "AI Assistant".to_owned()
                            };
                            let resp = if compact {
                                icon_button(ui, IconId::Sparkles, &label, theme.accent, true)
                            } else {
                                icon_label_button(
                                    ui,
                                    IconId::Sparkles,
                                    &label,
                                    ui_state.panels.assistant.open,
                                    theme.accent,
                                )
                            };
                            if resp.clicked() {
                                ui_state.toggle_assistant_panel();
                            }
                            layout.register_rect("top.ai_assistant", resp.rect);
                        }

                        // The script console works on a schematic, so the start page hides it.
                        if !on_home {
                            let console_resp = if compact {
                                icon_button(
                                    ui,
                                    IconId::Terminal,
                                    "Toggle Script Console [Ctrl+`]",
                                    theme.text_primary,
                                    true,
                                )
                            } else {
                                icon_label_button(
                                    ui,
                                    IconId::Terminal,
                                    "Console",
                                    ui_state.panels.script_console.open,
                                    theme.text_primary,
                                )
                                .on_hover_text("Toggle Script Console [Ctrl+`]")
                            };
                            if console_resp.clicked() {
                                ui_state.toggle_script_console();
                            }
                            layout.register_rect("top.script_console", console_resp.rect);
                        }
                    }

                    if let Some(status) = ui_state.persistence_status.as_ref() {
                        let resp = render_persistence_badge(ui, status, theme, ultra_compact);
                        layout.register_rect("top.persistence_status", resp.rect);
                    }

                    if !on_home {
                        top_sim::show_top_sim(ui_state, ui, theme, layout, compact, upright_phone);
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
    ui_state: &mut FerroSchemUi,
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
