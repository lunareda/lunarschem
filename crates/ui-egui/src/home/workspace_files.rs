// SPDX-License-Identifier: GPL-3.0-or-later
//! The Workspace page's file tree and the search inside the workspace's files.

use std::collections::BTreeMap;

use egui::{CollapsingHeader, RichText};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::{ButtonVariant, UiButton};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading, small_mono_font_id};

/// Most files listed before the list asks for a filter.
const MAX_LISTED_FILES: usize = 200;
/// A folder with at most this many files starts open.
const OPEN_FOLDER_FILES: usize = 40;

/// The Search Inside Files button, and the hits of the last search.
pub(crate) fn show_search(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let query = ui_state.workspace_ui.filter.trim().to_owned();
    if !query.is_empty() {
        ui.add_space(4.0);
        let label = format!("Search Inside Files for \u{201c}{query}\u{201d}");
        let button = UiButton::new()
            .label(&label)
            .variant(ButtonVariant::Secondary)
            .show(ui, theme);
        layout.register_rect("workspace.search", button.rect);
        if button.clicked() {
            ui_state.request_search_workspace();
        }
    }
    let Some(search) = ui_state.workspace_ui.search.clone() else {
        return;
    };
    let Some(root) = ui_state.workspace_ui.root.clone() else {
        return;
    };
    ui.add_space(8.0);
    ui.label(section_heading(
        format!("Lines with \u{201c}{}\u{201d}", search.query),
        theme,
    ));
    let summary = match (search.hits.len(), search.truncated) {
        (0, _) => format!("None in {} files.", search.searched),
        (n, false) => format!("{n} in {} files.", search.searched),
        (n, true) => format!("The first {n}; type more to narrow it down."),
    };
    ui.label(muted_caption(summary, theme));
    let mut open = None;
    for (index, hit) in search.hits.iter().enumerate() {
        let place = format!("{}:{}", hit.file, hit.line);
        let response = UiButton::new().label(&place).show(ui, theme);
        layout.register_rect(format!("workspace.hit.{index}"), response.rect);
        if response.clicked() {
            open = Some(format!("{}/{}", root.trim_end_matches('/'), hit.file));
        }
        ui.label(
            RichText::new(&hit.text)
                .font(small_mono_font_id(ui))
                .color(theme.text_muted),
        );
    }
    let close = UiButton::new().label("Clear Search").show(ui, theme);
    layout.register_rect("workspace.search.clear", close.rect);
    if close.clicked() {
        ui_state.workspace_ui.search = None;
    }
    if let Some(path) = open {
        ui_state.request_open_recent(path);
    }
}

/// The workspace's design files, in a tree of folders.
pub(crate) fn show_files(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    filter: &str,
) {
    let Some(root) = ui_state.workspace_ui.root.clone() else {
        ui.label(muted_caption(
            "Open the folder with Open Workspace to list its designs.",
            theme,
        ));
        return;
    };
    let matching: Vec<&String> = ui_state
        .workspace_ui
        .files
        .iter()
        .filter(|f| filter.is_empty() || f.to_lowercase().contains(filter))
        .collect();
    if matching.is_empty() {
        ui.label(muted_caption("No schematics or symbols here.", theme));
        return;
    }
    let mut folders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for file in matching.iter().take(MAX_LISTED_FILES) {
        let (dir, _) = file.rsplit_once('/').unwrap_or(("", file.as_str()));
        folders.entry(dir).or_default().push(file.as_str());
    }
    let mut open: Option<String> = None;
    let filtering = !filter.is_empty();
    for (dir, files) in &folders {
        let mut list = |ui: &mut egui::Ui| {
            for file in files {
                let name = file.rsplit('/').next().unwrap_or(file);
                let response = UiButton::new().label(name).show(ui, theme);
                layout.register_rect(format!("workspace.file.{file}"), response.rect);
                if response.clicked() {
                    open = Some(format!("{}/{file}", root.trim_end_matches('/')));
                }
            }
        };
        if dir.is_empty() {
            list(ui);
        } else {
            CollapsingHeader::new(RichText::new(format!("{dir}/")).color(theme.text_primary))
                .id_salt(("workspace.folder", *dir))
                .default_open(files.len() <= OPEN_FOLDER_FILES)
                .open(filtering.then_some(true))
                .show(ui, list);
        }
    }
    if matching.len() > MAX_LISTED_FILES {
        ui.label(muted_caption(
            format!(
                "{} more; type in the filter to find one",
                matching.len() - MAX_LISTED_FILES
            ),
            theme,
        ));
    }
    if let Some(path) = open {
        ui_state.request_open_recent(path);
    }
}
