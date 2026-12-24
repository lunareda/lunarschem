// SPDX-License-Identifier: GPL-3.0-or-later
//! The Workspace page's nested file tree and the search inside the workspace's files.

use egui::RichText;

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::{HostRuntimeKind, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading, small_mono_font_id};
use crate::workspace::NewFileKind;
use crate::workspace::tree::show_root_tree;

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
            open = Some(hit.file.clone());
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
    if let Some(rel) = open {
        ui_state.request_open_workspace_file(&root, &rel);
    }
}

/// The workspace's files and folders, in a nested tree (plus attached folders).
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
    let readonly = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    if !readonly {
        ui.horizontal_wrapped(|ui| {
            let new_sch = UiButton::new().label("+ Schematic...").show(ui, theme);
            layout.register_rect("workspace.new_schematic", new_sch.rect);
            if new_sch.clicked() {
                ui_state.new_workspace_file(&root, NewFileKind::Schematic);
            }
            let new_sym = UiButton::new().label("+ Symbol...").show(ui, theme);
            layout.register_rect("workspace.new_symbol", new_sym.rect);
            if new_sym.clicked() {
                ui_state.new_workspace_file(&root, NewFileKind::Symbol);
            }
            let new_hdl = UiButton::new().label("+ Verilog...").show(ui, theme);
            layout.register_rect("workspace.new_verilog", new_hdl.rect);
            if new_hdl.clicked() {
                ui_state.new_workspace_file(&root, NewFileKind::Verilog);
            }
            let new_dir = UiButton::new().label("+ Folder...").show(ui, theme);
            layout.register_rect("workspace.new_folder", new_dir.rect);
            if new_dir.clicked() {
                ui_state.open_new_folder_dialog(root.clone(), String::new());
            }
            let refresh = UiButton::new().label("Refresh").show(ui, theme);
            layout.register_rect("workspace.refresh", refresh.rect);
            if refresh.clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::RefreshWorkspaceFiles { root: None });
            }
        });
        ui.add_space(4.0);
    }

    let files = ui_state.workspace_ui.files.clone();
    let dirs = ui_state.workspace_ui.dirs.clone();
    show_root_tree(
        ui_state,
        ui,
        theme,
        layout,
        &root,
        &files,
        &dirs,
        filter,
        "workspace",
        true,
    );

    let extras = ui_state.workspace_ui.extra_folders.clone();
    let mut detach: Option<String> = None;
    for (idx, extra) in extras.iter().enumerate() {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(section_heading(format!("Attached: {}", extra.name), theme));
            let remove = UiButton::new().label("Remove").show(ui, theme);
            layout.register_rect(format!("workspace.extra.{idx}.remove"), remove.rect);
            if remove.clicked() {
                detach = Some(extra.root.clone());
            }
        });
        show_root_tree(
            ui_state,
            ui,
            theme,
            layout,
            &extra.root,
            &extra.files,
            &extra.dirs,
            filter,
            &format!("workspace.extra.{idx}"),
            false,
        );
    }
    if let Some(target) = detach {
        ui_state.detach_workspace_folder(&target);
    }
}
