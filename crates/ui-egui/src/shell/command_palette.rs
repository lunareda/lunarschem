// SPDX-License-Identifier: GPL-3.0-or-later
//! Floating `Search commands [S]` command palette backed by `Session::execute("cmd.list", ...)`.

use egui::{Align, Id, Layout, Rect};
use serde::Deserialize;
use serde_json::Value;

use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::components::overlay::Overlay;
use crate::components::search_box::SearchBox;
use crate::components::select_list::{ListRow, SelectList};
use crate::components::status::empty_state;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;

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
        .filter(|e| ui_state.offers_command(&e.id))
        .filter(|e| {
            query.is_empty()
                || e.id.to_ascii_lowercase().contains(&query)
                || e.label.to_ascii_lowercase().contains(&query)
                || e.category.to_ascii_lowercase().contains(&query)
        })
        .collect();

    let width = (canvas_rect.width() * 0.48).clamp(320.0, 520.0);
    let mut run_id: Option<String> = None;
    let mut close = false;

    let overlay = Overlay::top_centre(Id::new("command_palette_modal"), canvas_rect, 58.0, width)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            ui.set_width(width);
            let mut keyboard_run = None;
            ui.horizontal(|ui| {
                let search = SearchBox::new(&mut ui_state.command_palette_query)
                    .hint("Type a command id, label, or category...")
                    .width(width - 40.0)
                    .focus_pending(&mut ui_state.command_palette_focus_pending)
                    .keep_text_on_escape()
                    .show(ui, theme);
                if search.changed {
                    ui_state.command_palette_selected = None;
                }
                layout.register_rect("palette.input", search.rect);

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
                        empty_state(ui, "No matching commands", "Try another word.", theme);
                        return;
                    }
                    let labels: Vec<String> = filtered
                        .iter()
                        .map(|e| format!("{}  [{}]", e.label, e.id))
                        .collect();
                    let rows: Vec<ListRow<'_>> = filtered
                        .iter()
                        .zip(&labels)
                        .map(|(e, label)| {
                            ListRow::new(label).trailing(&e.category).enabled(e.enabled)
                        })
                        .collect();
                    let list = SelectList::new(ui_state.command_palette_selected)
                        .keyboard(true)
                        .activate_on_click()
                        .show(ui, theme, &rows, |_, _| {});
                    if let Some(index) = list.selected {
                        ui_state.command_palette_selected = Some(index);
                    }
                    keyboard_run = list
                        .activated
                        .and_then(|i| filtered.get(i))
                        .map(|e| e.id.clone());
                    for entry in &filtered {
                        layout.register(format!("palette.item.{}", entry.id));
                    }
                });
            if keyboard_run.is_some() {
                run_id = keyboard_run;
            }
        });

    if let Some(id) = run_id {
        ui_state.execute_palette_command(&id);
        ui_state.command_palette_open = false;
        ui_state.command_palette_query.clear();
        ui_state.command_palette_selected = None;
    } else if close || overlay.clicked_outside {
        ui_state.command_palette_open = false;
        ui_state.command_palette_query.clear();
        ui_state.command_palette_selected = None;
    }
}

/// Run here at once: through the engine it would wait for the next frame.
pub(crate) const RESET_LAYOUT_ID: &str = "ui.layout.reset";

fn query_commands(ui_state: &mut FerroSchemUi) -> Vec<PaletteEntry> {
    ui_state
        .session
        .execute("cmd.list", &Value::Null)
        .ok()
        .and_then(|val| serde_json::from_value::<CmdListPayload>(val).ok())
        .map(|p| p.commands)
        .unwrap_or_default()
}
