// SPDX-License-Identifier: GPL-3.0-or-later
//! Top-bar Workspace Switcher dropdown (`top.workspace_switcher`).

use egui::{RichText, Ui};

use crate::app::LunarSchemUi;
use crate::app::tabs::file_name_from_path;
use crate::app::types::{AppView, HostRuntimeKind, ShellLayoutSnapshot, primary_mod_label};
use crate::components::menu::mark_menu_open;
use crate::components::panel::PanelId;
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::muted_caption;

/// Render the Workspace Switcher dropdown in the Top App Bar.
pub(crate) fn show_workspace_switcher(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let readonly = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let active_root = ui_state.workspace_ui.root.clone();
    let active_name = ui_state.workspace_name();
    let display = active_name.as_deref().map(|name| truncate_label(name, 18));
    let mod_key = primary_mod_label();

    // Only the name of an open workspace is worth the room.
    let button = match &display {
        Some(name) => egui::Button::new(format!("      {name}")).fill(theme.surface_card),
        None => egui::Button::new("")
            .min_size(egui::Vec2::splat(22.0))
            .frame(false),
    };
    let mut open_recent: Option<String> = None;

    let menu = egui::menu::menu_custom_button(ui, button, |ui| {
        mark_menu_open(ui.ctx());
        ui.set_min_width(230.0);
        ui.set_max_width(340.0);

        if let Some(root) = &active_root {
            ui.label(
                RichText::new(active_name.as_deref().unwrap_or("Workspace"))
                    .strong()
                    .color(theme.text_primary),
            );
            ui.label(muted_caption(root, theme));
            ui.separator();
        }

        let recent = ui_state.workspace_ui.prefs.recent.clone();
        if !recent.is_empty() {
            ui.label(muted_caption("Recent Workspaces", theme));
            for (idx, root) in recent.iter().take(6).enumerate() {
                let is_current = active_root.as_deref() == Some(root.as_str());
                let name = file_name_from_path(root);
                let row_label = if is_current {
                    format!("\u{2713} {name}")
                } else {
                    format!("  {name}")
                };
                let resp = ui
                    .selectable_label(is_current, row_label)
                    .on_hover_text(root);
                layout.register_rect(format!("top.workspace.recent.{idx}"), resp.rect);
                if resp.clicked() {
                    if !is_current {
                        open_recent = Some(root.clone());
                    }
                    ui.close_menu();
                }
            }
            ui.separator();
        }

        let open_btn = ui.button("Open Workspace...");
        layout.register_rect("top.workspace.open", open_btn.rect);
        if open_btn.clicked() {
            ui_state.request_open_workspace();
            ui.close_menu();
        }

        if !readonly {
            let new_btn = ui.button("New Workspace...");
            layout.register_rect("top.workspace.new", new_btn.rect);
            if new_btn.clicked() {
                ui_state.open_new_workspace_dialog();
                ui.close_menu();
            }
        }

        let add_btn = ui.add_enabled(
            active_root.is_some(),
            egui::Button::new("Add Folder to Workspace..."),
        );
        layout.register_rect("top.workspace.add_folder", add_btn.rect);
        if add_btn.clicked() {
            ui_state.request_add_workspace_folder();
            ui.close_menu();
        }

        if !readonly {
            let new_win_btn = ui.button("Open Workspace in New Window...");
            layout.register_rect("top.workspace.new_window", new_win_btn.rect);
            if new_win_btn.clicked() {
                ui_state.request_open_workspace_new_window(None);
                ui.close_menu();
            }
        }

        ui.separator();

        let files_btn = ui.button("Workspace Files Panel");
        layout.register_rect("top.workspace.panel", files_btn.rect);
        if files_btn.clicked() {
            ui_state.view = AppView::Workspace;
            ui_state.open_panel(PanelId::Workspace);
            ui.close_menu();
        }

        let quick_btn = ui.add_enabled(
            active_root.is_some(),
            egui::Button::new(format!("Quick Open File...   [{mod_key}P]")),
        );
        layout.register_rect("top.workspace.quick_open", quick_btn.rect);
        if quick_btn.clicked() {
            ui_state.toggle_quick_open();
            ui.close_menu();
        }

        let settings_btn = ui.button("Workspace Settings...");
        layout.register_rect("top.workspace.settings", settings_btn.rect);
        if settings_btn.clicked() {
            ui_state.view = AppView::Home;
            ui_state.home_section = crate::app::types::HomeSection::Workspace;
            ui.close_menu();
        }

        if active_root.is_some() {
            ui.separator();
            let close_btn = ui.button("Close Workspace");
            layout.register_rect("top.workspace.close", close_btn.rect);
            if close_btn.clicked() {
                ui_state.close_window_workspace();
                ui.close_menu();
            }
        }
    });

    if display.is_none() {
        menu.response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Workspace"));
    }
    let rect = menu
        .response
        .on_hover_text(active_root.as_deref().unwrap_or("Open or switch workspace"))
        .rect;
    let (x, size) = if display.is_some() {
        (rect.left() + 11.0, 12.0)
    } else {
        (rect.center().x, 16.0)
    };
    let icon_rect =
        egui::Rect::from_center_size(egui::pos2(x, rect.center().y), egui::Vec2::splat(size));
    let icon_color = if active_root.is_some() {
        theme.accent_hover
    } else {
        theme.text_primary
    };
    paint_icon(ui.painter(), icon_rect, IconId::Folder, icon_color);
    layout.register_rect("top.workspace_switcher", rect);

    if let Some(root) = open_recent {
        ui_state.request_open_recent_workspace(&root);
    }
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}
