// SPDX-License-Identifier: GPL-3.0-or-later
//! `Cmd/Ctrl+P` Quick Open file switcher across the open workspace and attached folders.

use egui::{Align, Id, Layout, Rect};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::overlay::Overlay;
use crate::components::search_box::SearchBox;
use crate::components::select_list::{ListRow, SelectList};
use crate::components::sheet::{Sheet, SheetStop};
use crate::components::status::empty_state;
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::workspace::WorkspaceFileKind;

const LIST_HEIGHT: f32 = 280.0;
const MAX_SHOWN: usize = 80;

struct QuickOpenEntry {
    file_name: String,
    trailing: String,
    root: String,
    rel: String,
    icon: IconId,
}

/// Draw the `Cmd/Ctrl+P` Quick Open modal overlay (or Sheet on phones) when `quick_open.open` is `true`.
pub(crate) fn show_quick_open(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    bounds: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.workspace_ui.quick_open.open {
        return;
    }

    let matches = collect_quick_open_matches(ui_state);
    let mut chosen: Option<(String, String)> = None;
    let mut close = false;

    if crate::shell::phone::is_phone(ctx) {
        let sheet_bounds = crate::shell::phone::sheet_bounds(ctx, bounds, ui_state.keyboard_inset);
        let shown = Sheet::new(Id::new("phone_quick_open"), sheet_bounds, "Quick Open")
            .initial(SheetStop::Full)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                let search = SearchBox::new(&mut ui_state.workspace_ui.quick_open.query)
                    .hint("Open file in workspace...")
                    .focus_pending(&mut ui_state.workspace_ui.quick_open.focus_pending)
                    .keep_text_on_escape()
                    .show(ui, theme);
                if search.changed {
                    ui_state.workspace_ui.quick_open.selected = Some(0);
                }
                layout.register_rect("quick_open.input", search.rect);
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("phone_quick_open_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        render_quick_open_results(
                            ui,
                            theme,
                            ui_state,
                            layout,
                            &matches,
                            &mut chosen,
                        );
                        let visible = ui.clip_rect();
                        crate::shell::phone::keep_focused_field_in_view(ui, visible);
                    });
            });
        layout.register_rect("phone.sheet.quick_open", shown.rect);
        layout.register_rect("phone.sheet.quick_open.grip", shown.grip);
        layout.register_rect("quick_open.close", shown.close);
        close = shown.closed;
    } else {
        let max_w = (bounds.width() - 24.0).max(200.0);
        let width = (bounds.width() * 0.48).clamp(320.0_f32.min(max_w), 520.0_f32.min(max_w));
        let list_h = (bounds.height() - 150.0).clamp(120.0, LIST_HEIGHT);
        let overlay =
            Overlay::top_centre(Id::new("workspace_quick_open_modal"), bounds, 58.0, width)
                .backdrop(true)
                .show(ctx, theme, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        let search = SearchBox::new(&mut ui_state.workspace_ui.quick_open.query)
                            .hint("Open file in workspace...")
                            .width((width - 40.0).max(120.0))
                            .focus_pending(&mut ui_state.workspace_ui.quick_open.focus_pending)
                            .keep_text_on_escape()
                            .show(ui, theme);
                        if search.changed {
                            ui_state.workspace_ui.quick_open.selected = Some(0);
                        }
                        layout.register_rect("quick_open.input", search.rect);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let close_btn = icon_button(
                                ui,
                                IconId::Close,
                                "Close [Esc]",
                                theme.text_muted,
                                true,
                            );
                            if close_btn.clicked() {
                                close = true;
                            }
                            layout.register_rect("quick_open.close", close_btn.rect);
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("quick_open_scroll")
                        .max_height(list_h)
                        .min_scrolled_height(list_h)
                        .show(ui, |ui| {
                            render_quick_open_results(
                                ui,
                                theme,
                                ui_state,
                                layout,
                                &matches,
                                &mut chosen,
                            );
                        });
                });
        close |= overlay.clicked_outside;
    }

    if let Some((root, rel)) = chosen {
        ui_state.workspace_ui.quick_open.open = false;
        ui_state.workspace_ui.quick_open.query.clear();
        ui_state.workspace_ui.quick_open.selected = None;
        ui_state.request_open_workspace_file(&root, &rel);
    } else if close {
        ui_state.workspace_ui.quick_open.open = false;
        ui_state.workspace_ui.quick_open.query.clear();
        ui_state.workspace_ui.quick_open.selected = None;
    }
}

fn collect_quick_open_matches(ui_state: &FerroSchemUi) -> Vec<QuickOpenEntry> {
    let all_files = ui_state.all_workspace_files();
    let multi_root = !ui_state.workspace_ui.extra_folders.is_empty();
    let query = ui_state
        .workspace_ui
        .quick_open
        .query
        .trim()
        .to_ascii_lowercase();

    let mut matches: Vec<QuickOpenEntry> = all_files
        .into_iter()
        .filter(|(root_name, _, rel)| {
            query.is_empty()
                || rel.to_ascii_lowercase().contains(&query)
                || (multi_root && root_name.to_ascii_lowercase().contains(&query))
        })
        .take(MAX_SHOWN)
        .map(|(root_name, root, rel)| {
            let file_name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
            let folder = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            let trailing = if multi_root {
                if folder.is_empty() {
                    root_name
                } else {
                    format!("{root_name} · {folder}")
                }
            } else {
                folder.to_owned()
            };
            let icon = WorkspaceFileKind::classify(&rel).icon();
            QuickOpenEntry {
                file_name,
                trailing,
                root,
                rel,
                icon,
            }
        })
        .collect();

    // Exact filename matches rank first while filtering.
    if !query.is_empty() {
        matches.sort_by_key(|e| {
            let lower = e.file_name.to_ascii_lowercase();
            (
                !lower.starts_with(&query),
                !lower.contains(&query),
                e.rel.clone(),
            )
        });
    }
    matches
}

fn render_quick_open_results(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    ui_state: &mut FerroSchemUi,
    layout: &mut ShellLayoutSnapshot,
    matches: &[QuickOpenEntry],
    chosen: &mut Option<(String, String)>,
) {
    if ui_state.workspace_ui.root.is_none() {
        empty_state(
            ui,
            "No workspace open",
            "Open a workspace folder first to quick-open files.",
            theme,
        );
        return;
    }
    if matches.is_empty() {
        empty_state(ui, "No matching files", "Try another filename.", theme);
        return;
    }
    let rows: Vec<ListRow<'_>> = matches
        .iter()
        .map(|e| {
            let mut row = ListRow::new(&e.file_name).icon(Some(e.icon));
            if !e.trailing.is_empty() {
                row = row.trailing(&e.trailing);
            }
            row
        })
        .collect();
    let list = SelectList::new(ui_state.workspace_ui.quick_open.selected)
        .keyboard(true)
        .activate_on_click()
        .show(ui, theme, &rows, |_, _| {});
    if let Some(idx) = list.selected {
        ui_state.workspace_ui.quick_open.selected = Some(idx);
    }
    if let Some(idx) = list.activated
        && let Some(entry) = matches.get(idx)
    {
        *chosen = Some((entry.root.clone(), entry.rel.clone()));
    }
    for (entry, resp) in matches.iter().zip(list.rows) {
        let rect = resp.rect;
        let _ = resp.on_hover_text(&entry.rel);
        layout.register_rect(format!("quick_open.item.{}", entry.rel), rect);
    }
}
