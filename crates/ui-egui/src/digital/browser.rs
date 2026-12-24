// SPDX-License-Identifier: GPL-3.0-or-later
//! The Digital Sources part of the Browser: the open Verilog and VHDL files,
//! each opening its source in the Digital tab, and ways to add more.

use egui::Ui;

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::UiButton;
use crate::components::select_list::{ListRow, list_row};
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

/// Draw the section; a click is acted on after drawing. It is left out until
/// a source is open or the project names some, so a schematic-only Browser
/// stays as it was. Returns whether it was drawn.
pub(crate) fn show_browser_section(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> bool {
    let has_project = ui_state.project_folder().is_some()
        && !ui_state.session.project_config().digital.sources.is_empty()
        && ui_state.web_sim.is_none();
    let digital = &ui_state.digital;
    if digital.files.is_empty() && !has_project {
        return false;
    }
    ui.label(section_heading(
        format!("Digital Sources ({})", digital.files.len()),
        theme,
    ));
    if digital.files.is_empty() {
        ui.label(muted_caption("No Verilog or VHDL files open", theme));
    }
    let show = source_rows(ui_state, ui, theme, layout, "browser.digital");
    let mut open = false;
    let mut load = false;
    ui.horizontal_wrapped(|ui| {
        let button = UiButton::new()
            .icon(IconId::Upload)
            .label("Open...")
            .tooltip("Open .v, .sv, .vh, .vhd or .vhdl files")
            .show(ui, theme);
        open = button.clicked();
        layout.register_rect("browser.digital.open", button.rect);
        if has_project {
            let button = UiButton::new()
                .icon(IconId::FileText)
                .label("Project Sources")
                .tooltip("Open the files the project's [digital] sources name")
                .show(ui, theme);
            load = button.clicked();
            layout.register_rect("browser.digital.load_project", button.rect);
        }
    });
    if let Some(index) = show {
        ui_state.open_source(index);
    }
    if open {
        ui_state.request_open_hdl_files();
    }
    if load {
        ui_state.request_load_project_hdl();
    }
    true
}

/// A row for each source, marked while it has unsaved edits. Returns the one clicked.
pub(crate) fn source_rows(
    ui_state: &FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id: &str,
) -> Option<usize> {
    let digital = &ui_state.digital;
    let mut clicked = None;
    for (index, file) in digital.files.iter().enumerate() {
        let folder = file.path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mark = if file.is_dirty() { "*" } else { "" };
        let name = format!("{}{mark}", file.file_name());
        let mut row = ListRow::new(&name);
        if !folder.is_empty() {
            row = row.trailing(folder);
        }
        let response = list_row(ui, &row, index == digital.active, theme);
        if response.clicked() {
            clicked = Some(index);
        }
        layout.register_rect(format!("{id}.{index}"), response.rect);
    }
    clicked
}
