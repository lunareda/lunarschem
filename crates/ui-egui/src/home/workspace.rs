// SPDX-License-Identifier: GPL-3.0-or-later
//! The Workspace page (its files, problems and settings), the recent workspaces on the
//! Start page, and the question asked before a workspace's tool paths are used.

use egui::{Context, Id, RichText};
use serde_json::Value;

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::search_box::SearchBox;
use crate::style::theme::UiTheme;
use crate::style::typography::{
    muted_caption, page_heading, panel_title, section_heading, small_mono_font_id,
};

/// Most files listed before the list asks for a filter.
const MAX_LISTED_FILES: usize = 200;

/// Ask whether to use a workspace's tool paths, while one waits for an answer.
pub(crate) fn show_trust_prompt(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(prompt) = ui_state.workspace_ui.trust_prompt.clone() else {
        return;
    };
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let outcome = Dialog::new(
        DialogButton::id("Use These Tools", "modal.workspace_trust.trust"),
        DialogButton::id("Not Now", "modal.workspace_trust.cancel"),
    )
    .enter(enter)
    .show_modal(ctx, theme, Id::new("workspace_trust_modal"), layout, |ui| {
        ui.label(panel_title("Use This Workspace's Tools?", theme));
        ui.separator();
        ui.label(
            RichText::new(format!(
                "\u{201c}{}\u{201d} sets programs and folders that FerroSchem would run:",
                prompt.name
            ))
            .strong(),
        );
        ui.add_space(4.0);
        for line in prompt.lines.iter().take(12) {
            ui.label(
                RichText::new(line)
                    .font(small_mono_font_id(ui))
                    .color(theme.text_primary),
            );
        }
        if prompt.lines.len() > 12 {
            ui.label(muted_caption(
                format!("and {} more", prompt.lines.len() - 12),
                theme,
            ));
        }
        ui.add_space(4.0);
        ui.label(muted_caption(
            "Only use them if you trust where this folder came from. Until then, the tools \
             found on this computer are used. You are asked again if these paths change.",
            theme,
        ));
    });
    match outcome {
        Some(DialogOutcome::Primary) => ui_state.answer_workspace_trust(true),
        Some(DialogOutcome::Cancel) => ui_state.answer_workspace_trust(false),
        _ => return,
    }
    ctx.request_repaint();
}

/// Recent workspaces on the Start page, with Open Workspace.
pub(crate) fn show_start_workspaces(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.horizontal(|ui| {
        ui.label(section_heading("Workspaces", theme));
        let open = UiButton::new().label("Open Workspace...").show(ui, theme);
        layout.register_rect("home.open_workspace", open.rect);
        if open.clicked() {
            ui_state.request_open_workspace();
        }
    });
    if let Some(name) = ui_state.workspace_name() {
        ui.label(muted_caption(format!("Open now: {name}"), theme));
    }
    recent_workspace_list(ui_state, ui, theme, layout, 5);
}

/// The Workspace page.
pub(crate) fn show_workspace_page(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let info = ui_state.session.workspace_info();
    if info["open"] != true {
        ui.label(page_heading("Workspace", theme));
        ui.label(muted_caption(
            "A workspace is a folder with a ferroschem.toml or ferroschem.yaml file: its \
             PDK, libraries, tools, corners and testbenches. Open one to use its settings.",
            theme,
        ));
        ui.add_space(8.0);
        let open = UiButton::new()
            .label("Open Workspace...")
            .variant(ButtonVariant::Primary)
            .show(ui, theme);
        layout.register_rect("workspace.open", open.rect);
        if open.clicked() {
            ui_state.request_open_workspace();
        }
        ui.add_space(12.0);
        ui.label(section_heading("Recent Workspaces", theme));
        recent_workspace_list(ui_state, ui, theme, layout, usize::MAX);
        return;
    }

    ui.horizontal_wrapped(|ui| {
        ui.label(page_heading(
            info["name"].as_str().unwrap_or("Workspace"),
            theme,
        ));
        let close = UiButton::new().label("Close Workspace").show(ui, theme);
        layout.register_rect("workspace.close", close.rect);
        if close.clicked() {
            ui_state.close_window_workspace();
        }
    });
    ui.label(
        RichText::new(info["root"].as_str().unwrap_or_default())
            .font(small_mono_font_id(ui))
            .color(theme.text_muted),
    );
    let files: Vec<&str> = ["shared_file", "local_file", "parent_root"]
        .iter()
        .filter_map(|k| info[*k].as_str())
        .collect();
    if files.is_empty() {
        ui.label(muted_caption(
            "No workspace file yet. Saving a setting below creates ferroschem.toml.",
            theme,
        ));
    }
    if info["needs_trust"] == true {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("This workspace's tool paths are not in use.").color(theme.warning),
            );
            let ask = UiButton::new().label("Review...").show(ui, theme);
            layout.register_rect("workspace.review_trust", ask.rect);
            if ask.clicked() {
                ui_state
                    .workspace_ui
                    .prefs
                    .trusted
                    .remove(info["root"].as_str().unwrap_or_default());
                ui_state.check_workspace_trust();
            }
        });
    }
    ui.add_space(8.0);
    show_issues(ui, theme, &info["issues"]);

    ui.add_space(6.0);
    let search = SearchBox::new(&mut ui_state.workspace_ui.filter)
        .hint("Filter files and settings")
        .width(280.0)
        .show(ui, theme);
    layout.register_rect("workspace.filter", search.response.rect);
    let filter = ui_state.workspace_ui.filter.to_lowercase();

    ui.add_space(8.0);
    ui.label(section_heading("Files", theme));
    show_files(ui_state, ui, theme, layout, &filter);

    ui.add_space(12.0);
    crate::home::workspace_settings::show_settings(ui_state, ui, theme, layout, &filter);
}

fn show_issues(ui: &mut egui::Ui, theme: &UiTheme, issues: &Value) {
    let Some(issues) = issues.as_array().filter(|i| !i.is_empty()) else {
        return;
    };
    ui.label(section_heading("Problems", theme));
    for issue in issues {
        let color = if issue["severity"] == "error" {
            theme.danger
        } else {
            theme.warning
        };
        let place = match issue["line"].as_u64() {
            Some(line) => format!("{}:{line}", issue["file"].as_str().unwrap_or_default()),
            None => issue["file"].as_str().unwrap_or_default().to_owned(),
        };
        ui.label(RichText::new(issue["message"].as_str().unwrap_or_default()).color(color));
        ui.label(muted_caption(place, theme));
        if let Some(hint) = issue["hint"].as_str() {
            ui.label(muted_caption(hint, theme));
        }
        ui.add_space(4.0);
    }
}

fn show_files(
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
    let matching: Vec<String> = ui_state
        .workspace_ui
        .files
        .iter()
        .filter(|f| filter.is_empty() || f.to_lowercase().contains(filter))
        .cloned()
        .collect();
    if matching.is_empty() {
        ui.label(muted_caption("No schematics or symbols here.", theme));
        return;
    }
    let mut open: Option<String> = None;
    for file in matching.iter().take(MAX_LISTED_FILES) {
        let response = UiButton::new().label(file).show(ui, theme);
        layout.register_rect(format!("workspace.file.{file}"), response.rect);
        if response.clicked() {
            open = Some(format!("{}/{file}", root.trim_end_matches('/')));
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

fn recent_workspace_list(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    limit: usize,
) {
    let recent = ui_state.workspace_ui.prefs.recent.clone();
    if recent.is_empty() {
        ui.label(muted_caption("No workspaces opened yet.", theme));
        return;
    }
    let mut open: Option<String> = None;
    for root in recent.iter().take(limit) {
        let name = crate::app::tabs::file_name_from_path(root);
        ui.horizontal(|ui| {
            let response = UiButton::new().label(name).show(ui, theme);
            layout.register_rect(format!("workspace.recent.{root}"), response.rect);
            if response.clicked() {
                open = Some(root.clone());
            }
            ui.label(muted_caption(root, theme));
        });
    }
    let mut reopen = ui_state.workspace_ui.prefs.reopen_last;
    let check = ui.checkbox(&mut reopen, "Open the last workspace at start");
    layout.register_rect("workspace.reopen_last", check.rect);
    ui_state.workspace_ui.prefs.reopen_last = reopen;
    if let Some(root) = open {
        ui_state.request_open_recent_workspace(&root);
    }
}
