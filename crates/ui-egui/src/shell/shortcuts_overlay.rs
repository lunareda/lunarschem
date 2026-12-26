// SPDX-License-Identifier: GPL-3.0-or-later
//! In-canvas Keyboard Shortcuts reference overlay (`?`) for desktop, web, and
//! mobile (`SizeClass::Phone` portrait/landscape).

use egui::{Align, Context, Id, Layout, Rect};

use crate::app::{AppView, HomeSection, LunarSchemUi, ShellLayoutSnapshot};
use crate::components::overlay::Overlay;
use crate::components::search_box::SearchBox;
use crate::components::sheet::{Sheet, SheetStop};
use crate::components::status::empty_state;
use crate::home::settings::{keycap_pill, shortcut_categories};
use crate::shell::phone::{is_phone, keep_focused_field_in_view, sheet_bounds};
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title, section_heading};

/// Open or close Keyboard Shortcuts: as the Home page on Home, and as the
/// centred overlay over a document.
pub(crate) fn toggle_shortcuts(ui_state: &mut LunarSchemUi) {
    if ui_state.view == AppView::Workspace {
        ui_state.shortcuts_overlay_open = !ui_state.shortcuts_overlay_open;
        if ui_state.shortcuts_overlay_open {
            ui_state.command_palette_open = false;
            ui_state.workspace_ui.quick_open.open = false;
            ui_state.preferences_open = false;
        } else {
            ui_state.shortcuts_overlay_query.clear();
        }
    } else {
        ui_state.home_section = HomeSection::Shortcuts;
    }
}

/// Render the searchable Keyboard Shortcuts overlay when `ui_state.shortcuts_overlay_open`.
pub(crate) fn show_shortcuts_overlay(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    bounds: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.shortcuts_overlay_open {
        return;
    }

    if is_phone(ctx) {
        let phone_bounds = sheet_bounds(ctx, bounds, ui_state.keyboard_inset);
        let shown = Sheet::new(
            Id::new("phone_shortcuts_sheet"),
            phone_bounds,
            "Keyboard Shortcuts",
        )
        .initial(SheetStop::Full)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            let search = SearchBox::new(&mut ui_state.shortcuts_overlay_query)
                .hint("Filter shortcuts...")
                .keep_text_on_escape()
                .show(ui, theme);
            layout.register_rect("shortcuts.search", search.response.rect);
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .id_salt("phone_shortcuts_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    show_shortcut_groups(ui, &ui_state.shortcuts_overlay_query, theme, layout);
                    let visible = ui.clip_rect();
                    keep_focused_field_in_view(ui, visible);
                });
        });
        layout.register_rect("shortcuts.overlay", shown.rect);
        layout.register_rect("shortcuts.close", shown.close);
        if shown.closed {
            ui_state.shortcuts_overlay_open = false;
            ui_state.shortcuts_overlay_query.clear();
        }
        return;
    }

    let width = (bounds.width() - 32.0).clamp(320.0, 680.0);
    let height = (bounds.height() - 64.0).clamp(260.0, 520.0);
    let mut close_clicked = false;
    let overlay = Overlay::centred(Id::new("shortcuts_overlay"), bounds)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            ui.set_width(width);
            ui.set_height(height);
            ui.horizontal(|ui| {
                ui.label(panel_title("Keyboard Shortcuts", theme));
                ui.label(muted_caption("Press ? or Esc to close", theme));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close =
                        icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true);
                    if close.clicked() {
                        close_clicked = true;
                    }
                    layout.register_rect("shortcuts.close", close.rect);
                });
            });
            ui.add_space(4.0);
            let search = SearchBox::new(&mut ui_state.shortcuts_overlay_query)
                .hint("Filter shortcuts (resistor, vsource, rotate, probe...)")
                .width(width - 4.0)
                .keep_text_on_escape()
                .show(ui, theme);
            layout.register_rect("shortcuts.search", search.response.rect);
            ui.separator();

            let scroll_h = (height - 86.0).max(140.0);
            egui::ScrollArea::vertical()
                .id_salt("shortcuts_overlay_scroll")
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    show_shortcut_groups(ui, &ui_state.shortcuts_overlay_query, theme, layout);
                });
        });
    layout.register_rect("shortcuts.overlay", overlay.rect);
    if close_clicked || overlay.clicked_outside {
        ui_state.shortcuts_overlay_open = false;
        ui_state.shortcuts_overlay_query.clear();
    }
}

fn show_shortcut_groups(
    ui: &mut egui::Ui,
    raw_query: &str,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let query = raw_query.trim().to_ascii_lowercase();
    let mut idx = 0usize;
    let mut any = false;
    for (cat_name, rows) in shortcut_categories() {
        let filtered: Vec<(String, &'static str)> = rows
            .into_iter()
            .filter(|(k, d)| {
                query.is_empty()
                    || k.to_ascii_lowercase().contains(&query)
                    || d.to_ascii_lowercase().contains(&query)
                    || cat_name.to_ascii_lowercase().contains(&query)
            })
            .collect();
        if filtered.is_empty() {
            continue;
        }
        any = true;
        ui.label(section_heading(cat_name, theme));
        ui.add_space(3.0);
        for (key, desc) in filtered {
            let row = ui.horizontal_wrapped(|ui| {
                keycap_pill(ui, &key, theme);
                ui.add(egui::Label::new(desc).wrap());
            });
            layout.register_rect(format!("shortcuts.row.{idx}"), row.response.rect);
            idx += 1;
        }
        ui.add_space(8.0);
    }
    if !any {
        empty_state(
            ui,
            "No matching shortcuts",
            "Try another keyword or clear the search filter.",
            theme,
        );
    }
}
