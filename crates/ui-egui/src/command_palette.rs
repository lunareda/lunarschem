// SPDX-License-Identifier: GPL-3.0-or-later
//! Floating `Search commands [S]` command palette backed by `Session::execute("cmd.list", ...)`.

use egui::{Align, Area, Id, Key, Layout, Order, Pos2, Rect, RichText, TextEdit, Vec2};
use serde::Deserialize;
use serde_json::Value;

use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::icons::{IconId, icon_button, paint_icon};
use crate::theme::UiTheme;

#[derive(Debug, Clone, Deserialize)]
struct PaletteEntry {
    id: String,
    label: String,
    category: String,
    enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct CmdListPayload {
    commands: Vec<PaletteEntry>,
}

/// Show the `Search commands [S]` modal palette when `ui_state.command_palette_open` is `true`.
pub fn show_command_palette(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.command_palette_open {
        return;
    }

    let entries = query_commands(ui_state);
    let query = ui_state.command_palette_query.trim().to_ascii_lowercase();
    let filtered: Vec<PaletteEntry> = entries
        .into_iter()
        .filter(|e| {
            query.is_empty()
                || e.id.to_ascii_lowercase().contains(&query)
                || e.label.to_ascii_lowercase().contains(&query)
                || e.category.to_ascii_lowercase().contains(&query)
        })
        .collect();

    let width = (canvas_rect.width() * 0.48).clamp(320.0, 520.0);
    let pos = Pos2::new(
        canvas_rect.center().x - width * 0.5,
        canvas_rect.top() + 58.0,
    );

    let mut run_id: Option<String> = None;
    let mut close = false;

    Area::new(Id::new("command_palette_modal"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                    paint_icon(ui.painter(), icon_rect, IconId::Search, theme.accent);
                    let input_resp = ui.add(
                        TextEdit::singleline(&mut ui_state.command_palette_query)
                            .hint_text("Type a command id, label, or category...")
                            .desired_width(width - 68.0),
                    );
                    if ui_state.command_palette_focus_pending {
                        input_resp.request_focus();
                        ui_state.command_palette_focus_pending = false;
                    }
                    layout.register("palette.input");

                    if ui.input(|i| i.key_pressed(Key::Enter))
                        && let Some(first_enabled) = filtered.iter().find(|e| e.enabled)
                    {
                        run_id = Some(first_enabled.id.clone());
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true)
                            .clicked()
                        {
                            close = true;
                        }
                        layout.register("palette.close");
                    });
                });

                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("command_palette_scroll")
                    .max_height(280.0)
                    .show(ui, |ui| {
                        if filtered.is_empty() {
                            ui.label(
                                RichText::new("No matching commands.")
                                    .small()
                                    .color(theme.text_muted),
                            );
                            return;
                        }
                        for entry in &filtered {
                            ui.add_enabled_ui(entry.enabled, |ui| {
                                ui.horizontal(|ui| {
                                    let row_resp = ui.selectable_label(
                                        false,
                                        format!("{}  [{}]", entry.label, entry.id),
                                    );
                                    if row_resp.clicked() {
                                        run_id = Some(entry.id.clone());
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(&entry.category)
                                                .small()
                                                .color(theme.text_muted),
                                        );
                                    });
                                });
                            });
                            layout.register(format!("palette.item.{}", entry.id));
                        }
                    });
            });
        });

    if let Some(id) = run_id {
        ui_state.execute_palette_command(&id);
        ui_state.command_palette_open = false;
        ui_state.command_palette_query.clear();
    } else if close {
        ui_state.command_palette_open = false;
        ui_state.command_palette_query.clear();
    }
}

fn query_commands(ui_state: &mut FerroSchemUi) -> Vec<PaletteEntry> {
    ui_state
        .session
        .execute("cmd.list", &Value::Null)
        .ok()
        .and_then(|val| serde_json::from_value::<CmdListPayload>(val).ok())
        .map(|p| p.commands)
        .unwrap_or_default()
}
