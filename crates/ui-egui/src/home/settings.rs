// SPDX-License-Identifier: GPL-3.0-or-later
//! Home > Keyboard Shortcuts: the searchable shortcut list.

use egui::{CornerRadius, Frame, Margin, RichText, Stroke};

use crate::app::host_keys::{KeyHost, key_host, shown};
use crate::app::{LunarSchemUi, ShellLayoutSnapshot, ToolMenu};
use crate::components::search_box::SearchBox;
use crate::shell::tools::TOOLS;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, page_heading, section_heading, small_mono_font_id};

/// Shared categorized shortcuts table used by both `Home -> Keyboard Shortcuts`
/// and the in-canvas `?` shortcuts overlay.
pub(crate) fn shortcut_categories() -> Vec<(&'static str, Vec<(String, &'static str)>)> {
    let mod_key = crate::app::types::primary_mod_label();
    let shift_mod = crate::app::types::shift_mod_label();
    let (zoom, run) = if key_host() == KeyHost::Desktop {
        (format!("{mod_key} + / -"), format!("F5 / {mod_key}Enter"))
    } else {
        ("+ / -".to_owned(), shown("F5"))
    };
    let mut categories: Vec<(&'static str, Vec<(String, &'static str)>)> = [
        (ToolMenu::Document, "Toolbar: Schematic and Symbol"),
        (ToolMenu::View, "Toolbar: View"),
        (ToolMenu::Edit, "Toolbar: Edit"),
        (ToolMenu::Inspect, "Toolbar: Inspect"),
        (ToolMenu::Simulate, "Toolbar: Simulate"),
    ]
    .into_iter()
    .map(|(menu, title)| {
        let rows = TOOLS
            .iter()
            .filter(|t| t.menu == menu && !t.shortcut.is_empty())
            .map(|t| (shown(&t.shortcut.replace("Ctrl/Cmd+", "Cmd+")), t.label))
            .collect();
        (title, rows)
    })
    .collect();
    categories.extend([
        (
            "Canvas & Accessibility",
            vec![
                ("?".to_owned(), "Toggle Keyboard Shortcuts overlay"),
                (
                    "Enter".to_owned(),
                    "Edit primary property of selected part or wire",
                ),
                (
                    "Arrow Keys".to_owned(),
                    "Nudge selection by 1 grid step (or pan when nothing selected)",
                ),
                ("Shift + Arrows".to_owned(), "Pan canvas"),
                (
                    "Space".to_owned(),
                    "Rotate while placing/moving, or flip wire Manhattan elbow",
                ),
                (
                    "Shift+M".to_owned(),
                    "Drag selected with connected wires (Rubberband)",
                ),
                (
                    "Tab (while moving)".to_owned(),
                    "Cycle wire rubberband (Off / Ortho / Straight)",
                ),
                (
                    "Esc".to_owned(),
                    "Cancel tool / close Inspector / clear selection",
                ),
                ("Shift + Click".to_owned(), "Toggle object in selection"),
                ("Shift+R".to_owned(), "Rotate 90° clockwise (alternate)"),
                (
                    "Shift+F".to_owned(),
                    "Flip horizontal while placing or moving",
                ),
                (format!("{mod_key}Z"), "Undo"),
                (format!("{shift_mod}Z"), "Redo"),
                (format!("{shift_mod}H"), "Toggle History timeline panel"),
                (format!("{mod_key}A"), "Select all"),
                ("F10".to_owned(), "Open the toolbar menus with the keyboard"),
            ],
        ),
        (
            "Navigation & View",
            vec![
                (format!("{mod_key}0"), "Fit design inside viewport"),
                (
                    "[ / ]".to_owned(),
                    "Finer / coarser grid spacing (2.5 / 5 / 10 / 20 / 40)",
                ),
                (zoom, "Zoom in / out (or Pinch / Scroll / + / -)"),
                (
                    "Left Drag".to_owned(),
                    "Pan canvas in Trackpad/Mouse presets (or move selected)",
                ),
                (
                    "Shift+Drag / Right / Middle".to_owned(),
                    "Marquee select (Trackpad default; configurable in Preferences)",
                ),
                (
                    "Space / Mid / Right / Alt+Drag".to_owned(),
                    "Pan canvas in any tool (short Right-click cancels)",
                ),
            ],
        ),
        (
            "Simulation, Scripting & Search",
            vec![
                (
                    "S / .".to_owned(),
                    "Add / Edit SPICE Directive or Simulation Command",
                ),
                (run, "Run what is in front"),
                (
                    format!("{mod_key}K / {shift_mod}P"),
                    "Open Search commands palette",
                ),
                (
                    "Ctrl+`".to_owned(),
                    "Toggle floating Script Console (Lua / Tcl / Python)",
                ),
                (
                    format!("{mod_key}Enter"),
                    "Run active Script Console buffer (when focused)",
                ),
                (
                    shown("Cmd+H"),
                    "Find & Replace across active sheet or hierarchy",
                ),
            ],
        ),
        (
            "File & Tabs",
            vec![
                (shown("Cmd+N"), "New schematic tab"),
                (format!("{mod_key}O"), "Open schematic or symbol file"),
                (format!("{mod_key}S"), "Save active document"),
                (format!("{shift_mod}S"), "Save active document as..."),
                (format!("{mod_key}P"), "Quick Open file in workspace"),
                (format!("{shift_mod}F"), "Focus Search in Workspace Files"),
                (shown("Cmd+W"), "Close active tab"),
            ],
        ),
    ]);
    // Those that the browser keeps for itself.
    for (_, rows) in &mut categories {
        rows.retain(|(keys, _)| !keys.is_empty());
    }
    categories
}

/// Categorized & searchable `Keyboard Shortcuts` page.
pub(crate) fn show_home_shortcuts(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(page_heading("Keyboard Shortcuts", theme));
    ui.label(muted_caption(
        "Quick reference for schematic capture, symbol drawing, simulation, and scripting.",
        theme,
    ));
    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        let search_w = (ui.available_width() - 90.0).clamp(160.0, 320.0);
        SearchBox::new(&mut ui_state.home_ui.shortcuts_query)
            .hint("Filter shortcuts (wire, probe, zoom, undo...)")
            .width(search_w)
            .show(ui, theme);
    });
    ui.add_space(10.0);

    let categories = shortcut_categories();

    let query = ui_state.home_ui.shortcuts_query.trim().to_ascii_lowercase();
    let card_inner_w = (ui.available_width().min(880.0) - 22.0).max(180.0);
    let mut shortcut_idx = 0usize;
    let mut any_shown = false;

    for (cat_name, rows) in categories {
        let filtered_rows: Vec<(String, &'static str)> = rows
            .into_iter()
            .filter(|(k, d)| {
                query.is_empty()
                    || k.to_ascii_lowercase().contains(&query)
                    || d.to_ascii_lowercase().contains(&query)
                    || cat_name.to_ascii_lowercase().contains(&query)
            })
            .collect();
        if filtered_rows.is_empty() {
            continue;
        }
        any_shown = true;
        theme.card_frame().show(ui, |ui| {
            ui.set_width(card_inner_w);
            ui.label(section_heading(cat_name, theme));
            ui.add_space(4.0);
            for (key, desc) in filtered_rows {
                let row_resp = ui.horizontal_wrapped(|ui| {
                    keycap_pill(ui, &key, theme);
                    ui.add(egui::Label::new(desc).wrap());
                });
                layout.register_rect(
                    format!("home.shortcut.{shortcut_idx}"),
                    row_resp.response.rect,
                );
                shortcut_idx += 1;
                ui.add_space(2.0);
            }
        });
        ui.add_space(8.0);
    }

    if !any_shown {
        theme.card_frame().show(ui, |ui| {
            ui.label(section_heading("No matching shortcuts", theme));
            ui.label(muted_caption(
                "Try a different keyword or clear the search box.",
                theme,
            ));
        });
    }
}

pub(crate) fn keycap_pill(ui: &mut egui::Ui, key: &str, theme: &UiTheme) {
    Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(key)
                    .font(small_mono_font_id(ui))
                    .color(theme.text_primary),
            );
        });
}
