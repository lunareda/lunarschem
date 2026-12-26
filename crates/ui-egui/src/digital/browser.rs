// SPDX-License-Identifier: GPL-3.0-or-later
//! The Digital Sources part of the Browser: the open Verilog and VHDL files,
//! each opening its source in the Digital tab, and ways to add more.

use egui::Ui;

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::UiButton;
use crate::components::select_list::{ListRow, list_row};
use crate::digital::state::ModuleEntry;
use crate::shell::phone::is_phone;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

/// Draw the section; a click is acted on after drawing. It is left out until
/// a source is open or the project names some, so a schematic-only Browser
/// stays as it was. Returns whether it was drawn.
pub(crate) fn show_browser_section(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> bool {
    let has_project = ui_state.session.digital_folder().is_some()
        && !ui_state.session.project_config().digital.sources.is_empty()
        && ui_state.web_sim.is_none();
    let digital = &ui_state.digital;
    if !digital.has_sources() && !has_project {
        return false;
    }
    ui.label(section_heading(
        format!("Digital Sources ({})", digital.sources().count()),
        theme,
    ));
    if !digital.has_sources() {
        ui.label(muted_caption("No Verilog or VHDL files open", theme));
    }
    let show = source_rows(ui_state, ui, theme, layout, "browser.digital");
    ui_state.refresh_hdl_modules();
    let module = module_tree(ui_state, ui, theme, layout);
    let mut open = false;
    let mut load = false;
    let mut new = false;
    ui.horizontal_wrapped(|ui| {
        let button = UiButton::new()
            .icon(IconId::Upload)
            .label("Open...")
            .tooltip("Open .v, .sv, .vh, .vhd or .vhdl files")
            .show(ui, theme);
        open = button.clicked();
        layout.register_rect("browser.digital.open", button.rect);
        if !is_phone(ui.ctx()) {
            let button = UiButton::new()
                .icon(IconId::Plus)
                .label("New")
                .tooltip("Start a new Verilog testbench")
                .show(ui, theme);
            new = button.clicked();
            layout.register_rect("browser.digital.new", button.rect);
        }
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
    if let Some(name) = module {
        ui_state.show_module(&name);
    }
    if open {
        ui_state.request_open_hdl_files();
    }
    if new {
        ui_state.new_hdl_file();
    }
    if load {
        ui_state.request_load_project_hdl();
    }
    true
}

/// Most rows of the module tree. A module used in many places is listed in each.
const MAX_TREE_ROWS: usize = 500;

/// The modules under the ones that use them, each with its depth. The first are those that no
/// other uses; one that no file has is left out.
fn tree_rows(modules: &[ModuleEntry]) -> Vec<(usize, &ModuleEntry)> {
    let used = |name: &String| {
        let others = modules.iter().filter(|other| &other.name != name);
        others
            .flat_map(|other| &other.uses)
            .any(|used| used == name)
    };
    let find = |name: &String| modules.iter().find(|module| &module.name == name);
    let mut rows: Vec<(usize, &ModuleEntry)> = Vec::new();
    let tops = modules.iter().rev().filter(|module| !used(&module.name));
    let mut open: Vec<(usize, &ModuleEntry)> = tops.map(|module| (0, module)).collect();
    // The way from the top to the row before: a module that uses itself ends there.
    let mut above: Vec<&str> = Vec::new();
    while let Some((depth, module)) = open.pop() {
        if rows.len() >= MAX_TREE_ROWS {
            break;
        }
        above.truncate(depth);
        rows.push((depth, module));
        if !above.contains(&module.name.as_str()) {
            let uses = module.uses.iter().rev().filter_map(find);
            open.extend(uses.map(|used| (depth.saturating_add(1), used)));
        }
        above.push(&module.name);
    }
    rows
}

/// The module tree. Returns the module clicked.
fn module_tree(
    ui_state: &LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> Option<String> {
    let rows = tree_rows(&ui_state.digital.modules);
    if rows.is_empty() {
        return None;
    }
    let mut clicked = None;
    ui.label(section_heading("Modules", theme));
    for (index, (depth, module)) in rows.into_iter().enumerate() {
        let mut row = ListRow::new(&module.name).depth(depth);
        if module.testbench {
            row = row.trailing("testbench");
        }
        let response = list_row(ui, &row, false, theme);
        if response.clicked() {
            clicked = Some(module.name.clone());
        }
        layout.register_rect(format!("browser.module.{index}"), response.rect);
    }
    clicked
}

/// A row for each source, marked while it has unsaved edits. Returns the one clicked.
pub(crate) fn source_rows(
    ui_state: &LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id: &str,
) -> Option<usize> {
    let digital = &ui_state.digital;
    let front = ui_state
        .front_source()
        .and_then(|tab| ui_state.source_file(tab))
        .map(|file| file.id);
    let mut clicked = None;
    let sources = digital.files.iter().enumerate();
    for (index, file) in sources.filter(|(_, file)| file.is_source()) {
        let folder = file.path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mark = if file.is_dirty() { "*" } else { "" };
        let name = format!("{}{mark}", file.file_name());
        let mut row = ListRow::new(&name);
        if !folder.is_empty() {
            row = row.trailing(folder);
        }
        let response = list_row(ui, &row, front == Some(file.id), theme);
        if response.clicked() {
            clicked = Some(index);
        }
        layout.register_rect(format!("{id}.{index}"), response.rect);
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Modules are listed under each one that uses them, and one that uses itself ends the row.
    #[test]
    fn modules_are_listed_under_the_ones_that_use_them() {
        let module = |name: &str, uses: &[&str]| ModuleEntry {
            name: name.to_owned(),
            testbench: false,
            path: String::new(),
            uses: uses.iter().map(|&used| used.to_owned()).collect(),
        };
        let modules = [
            module("fifo", &["ram", "elsewhere"]),
            module("ram", &[]),
            module("tb", &["chip", "ram"]),
            module("chip", &["fifo", "tree"]),
            module("tree", &["tree"]),
        ];
        let rows: Vec<(usize, &str)> = tree_rows(&modules)
            .into_iter()
            .map(|(depth, module)| (depth, module.name.as_str()))
            .collect();
        let expected = [
            (0, "tb"),
            (1, "chip"),
            (2, "fifo"),
            (3, "ram"),
            (2, "tree"),
            (3, "tree"),
            (1, "ram"),
        ];
        assert_eq!(rows, expected);
    }
}
