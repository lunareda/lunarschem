// SPDX-License-Identifier: GPL-3.0-or-later
//! The Workspace page (its files, problems and settings), the recent workspaces on the
//! Start page, and the question asked before a workspace's tool paths are used.

use egui::{Context, Id, RichText};
use serde_json::Value;

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::{AppView, HostRuntimeKind, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::panel::PanelId;
use crate::components::search_box::SearchBox;
use crate::style::theme::UiTheme;
use crate::style::typography::{
    muted_caption, page_heading, panel_title, section_heading, small_mono_font_id,
};

/// Ask whether to use a workspace's tool paths, while one waits for an answer.
pub(crate) fn show_trust_prompt(
    ui_state: &mut LunarSchemUi,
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
                "\u{201c}{}\u{201d} sets programs and folders that LunarSchem would run:",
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

/// Recent workspaces on the Start page, with Open Workspace and New Workspace.
pub(crate) fn show_start_workspaces(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let readonly = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    ui.horizontal_wrapped(|ui| {
        ui.label(section_heading("Workspaces", theme));
        let open = UiButton::new().label("Open Workspace...").show(ui, theme);
        layout.register_rect("home.open_workspace", open.rect);
        if open.clicked() {
            ui_state.request_open_workspace();
        }
        if !readonly {
            let new_ws = UiButton::new().label("New Workspace...").show(ui, theme);
            layout.register_rect("home.new_workspace", new_ws.rect);
            if new_ws.clicked() {
                ui_state.open_new_workspace_dialog();
            }
        }
    });
    if let Some(name) = ui_state.workspace_name() {
        ui.label(muted_caption(format!("Open now: {name}"), theme));
    }
    recent_workspace_list(ui_state, ui, theme, layout, 5);
}

/// The Workspace page.
pub(crate) fn show_workspace_page(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let readonly = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let info = ui_state.session.workspace_info();
    if info["open"] != true {
        ui.label(page_heading("Workspace", theme));
        ui.label(muted_caption(
            "A workspace is a folder with a lunarschem.toml or lunarschem.yaml file: its \
             PDK, libraries, tools, corners and testbenches. Open or create one to use its settings.",
            theme,
        ));
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let open = UiButton::new()
                .label("Open Workspace...")
                .variant(ButtonVariant::Primary)
                .show(ui, theme);
            layout.register_rect("workspace.open", open.rect);
            if open.clicked() {
                ui_state.request_open_workspace();
            }
            if !readonly {
                let new_ws = UiButton::new()
                    .label("New Workspace...")
                    .variant(ButtonVariant::Secondary)
                    .show(ui, theme);
                layout.register_rect("workspace.new", new_ws.rect);
                if new_ws.clicked() {
                    ui_state.open_new_workspace_dialog();
                }
            }
        });
        ui.add_space(12.0);
        ui.label(section_heading("Recent Workspaces", theme));
        recent_workspace_list(ui_state, ui, theme, layout, usize::MAX);
        return;
    }

    let root = info["root"].as_str().unwrap_or_default().to_owned();
    ui.horizontal_wrapped(|ui| {
        ui.label(page_heading(
            info["name"].as_str().unwrap_or("Workspace"),
            theme,
        ));
        let open_other = UiButton::new().label("Switch / Open...").show(ui, theme);
        layout.register_rect("workspace.open_other", open_other.rect);
        if open_other.clicked() {
            ui_state.request_open_workspace();
        }
        if !readonly {
            let new_ws = UiButton::new().label("New Workspace...").show(ui, theme);
            layout.register_rect("workspace.new", new_ws.rect);
            if new_ws.clicked() {
                ui_state.open_new_workspace_dialog();
            }
        }
        let add_folder = UiButton::new().label("Add Folder...").show(ui, theme);
        layout.register_rect("workspace.add_folder", add_folder.rect);
        if add_folder.clicked() {
            ui_state.request_add_workspace_folder();
        }
        let close = UiButton::new().label("Close Workspace").show(ui, theme);
        layout.register_rect("workspace.close", close.rect);
        if close.clicked() {
            ui_state.close_window_workspace();
        }
    });
    ui.label(
        RichText::new(&root)
            .font(small_mono_font_id(ui))
            .color(theme.text_muted),
    );
    let files: Vec<&str> = ["shared_file", "local_file", "parent_root"]
        .iter()
        .filter_map(|k| info[*k].as_str())
        .collect();
    if files.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(muted_caption(
                "No workspace file yet. Saving a setting or initializing creates lunarschem.toml.",
                theme,
            ));
            if !readonly {
                let init_btn = UiButton::new()
                    .label("Initialize lunarschem.toml")
                    .variant(ButtonVariant::Secondary)
                    .show(ui, theme);
                layout.register_rect("workspace.init", init_btn.rect);
                if init_btn.clicked() {
                    ui_state
                        .platform_requests
                        .push(PlatformRequest::InitWorkspace {
                            root: root.clone(),
                            yaml: false,
                        });
                }
            }
        });
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let explorer_btn = UiButton::new()
            .label("Show Files Panel")
            .variant(ButtonVariant::Primary)
            .show(ui, theme);
        layout.register_rect("workspace.show_panel", explorer_btn.rect);
        if explorer_btn.clicked() {
            ui_state.view = AppView::Workspace;
            ui_state.open_panel(PanelId::Workspace);
        }
        let check_btn = UiButton::new().label("Check").show(ui, theme);
        layout.register_rect("workspace.check", check_btn.rect);
        if check_btn.clicked() {
            crate::workspace::panel::run_workspace_check(ui_state);
        }
        if !readonly {
            let lock_btn = UiButton::new().label("Update Lock").show(ui, theme);
            layout.register_rect("workspace.lock", lock_btn.rect);
            if lock_btn.clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::WorkspaceWriteLock { root: root.clone() });
            }
            let clean_btn = UiButton::new().label("Clean Output").show(ui, theme);
            layout.register_rect("workspace.clean", clean_btn.rect);
            if clean_btn.clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::WorkspaceClean { root: root.clone() });
            }
            let reveal_btn = UiButton::new().label("Reveal Folder").show(ui, theme);
            layout.register_rect("workspace.reveal", reveal_btn.rect);
            if reveal_btn.clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::RevealInFileManager { path: root.clone() });
            }
            let term_btn = UiButton::new().label("Terminal").show(ui, theme);
            layout.register_rect("workspace.terminal", term_btn.rect);
            if term_btn.clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::OpenInTerminal { dir: root.clone() });
            }
        }
    });
    if let Some(note) = &ui_state.workspace_ui.last_status_note {
        ui.label(muted_caption(note, theme));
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
    crate::home::workspace_files::show_search(ui_state, ui, theme, layout);

    ui.add_space(8.0);
    ui.label(section_heading("Files", theme));
    crate::home::workspace_files::show_files(ui_state, ui, theme, layout, &filter);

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

fn recent_workspace_list(
    ui_state: &mut LunarSchemUi,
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
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let total_w = ui.available_width().clamp(160.0, 680.0);
    let row_h = ui.spacing().interact_size.y.max(24.0);
    let mut action: Option<crate::workspace::panel::RecentWorkspaceAction> = None;
    for root in recent.iter().take(limit) {
        let name = crate::app::tabs::file_name_from_path(root);
        ui.allocate_ui_with_layout(
            egui::Vec2::new(total_w, row_h),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let remove = crate::style::icons::icon_button(
                    ui,
                    crate::style::icons::IconId::Close,
                    "Remove from Recent Workspaces",
                    theme.text_muted,
                    true,
                );
                layout.register_rect(format!("workspace.recent.remove.{root}"), remove.rect);
                if remove.clicked() {
                    action = Some(crate::workspace::panel::RecentWorkspaceAction::Remove(
                        root.clone(),
                    ));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let response = UiButton::new().label(name).show(ui, theme);
                    layout.register_rect(format!("workspace.recent.{root}"), response.rect);
                    if response.clicked() {
                        action = Some(crate::workspace::panel::RecentWorkspaceAction::Open(
                            root.clone(),
                        ));
                    }
                    if let Some(menu_action) =
                        crate::workspace::panel::recent_workspace_context_menu(&response, root, web)
                    {
                        action = Some(menu_action);
                    }
                    ui.add(egui::Label::new(muted_caption(root, theme)).truncate())
                        .on_hover_text(root);
                });
            },
        );
    }
    let mut reopen = ui_state.workspace_ui.prefs.reopen_last;
    let check = ui.checkbox(&mut reopen, "Open the last workspace at start");
    layout.register_rect("workspace.reopen_last", check.rect);
    ui_state.workspace_ui.prefs.reopen_last = reopen;
    if let Some(act) = action {
        crate::workspace::panel::apply_recent_workspace_action(ui_state, ui.ctx(), act);
    }
}
