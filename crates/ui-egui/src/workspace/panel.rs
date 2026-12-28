// SPDX-License-Identifier: GPL-3.0-or-later
//! Dockable Workspace Explorer panel (`PanelId::Workspace`):
//! multi-root nested folder tree, file/folder creation, text search, problems, and testbenches.

use egui::{CollapsingHeader, RichText};

use crate::app::LunarSchemUi;
use crate::app::host_keys::with_keys;
use crate::app::tabs::{PlatformRequest, file_name_from_path};
use crate::app::types::{AppView, HostRuntimeKind, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::menu::{mark_menu_open, menu_button};
use crate::components::panel::PanelView;
use crate::components::search_box::SearchBox;
use crate::components::select_list::{ListRow, list_row};
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading, small_mono_font_id};
use crate::workspace::NewFileKind;
use crate::workspace::tree::{new_file_items, show_root_tree};

/// Body of the `Workspace` Explorer panel.
pub(crate) const VIEW: PanelView<LunarSchemUi> = PanelView {
    caption: |cx| {
        cx.workspace_name()
            .unwrap_or_else(|| "No workspace".to_owned())
    },
    document: |_| String::new(),
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body: |cx, ui, frame| show_workspace_panel_body(cx, ui, frame.theme, frame.layout),
};

fn show_workspace_panel_body(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;

    let filter_w = ui.available_width().max(120.0);
    let search = SearchBox::new(&mut ui_state.workspace_ui.filter)
        .hint("Filter files or search text...")
        .width(filter_w)
        .focus_pending(&mut ui_state.workspace_ui.search_focus_pending)
        .show(ui, theme);
    layout.register_rect("workspace_explorer.filter", search.response.rect);
    if search.submitted && ui_state.workspace_ui.root.is_some() {
        ui_state.request_search_workspace();
    }

    let Some(root) = ui_state.workspace_ui.root.clone() else {
        show_no_workspace_state(ui_state, ui, theme, layout, web);
        return;
    };

    ui.add_space(4.0);
    show_action_bar(ui_state, ui, theme, layout, &root);

    let query = ui_state.workspace_ui.filter.trim().to_owned();
    if !query.is_empty() {
        ui.add_space(4.0);
        let btn = UiButton::new()
            .label(&format!("Search Inside Files for \u{201c}{query}\u{201d}"))
            .variant(ButtonVariant::Secondary)
            .show(ui, theme);
        layout.register_rect("workspace_explorer.search", btn.rect);
        if btn.clicked() {
            ui_state.request_search_workspace();
        }
    }

    // The filter and tools stay put; the tree below them scrolls. The panel is
    // not a side card, so nothing around its body scrolls it.
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("workspace_explorer_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            show_workspace_contents(ui_state, ui, theme, layout, &root);
        });
}

/// Everything below the tools: search results, the folder trees and the
/// Problems and Testbenches sections.
fn show_workspace_contents(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    root: &str,
) {
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let root = root.to_owned();
    if let Some(note) = &ui_state.workspace_ui.last_status_note {
        ui.add_space(2.0);
        ui.label(muted_caption(note, theme));
    }

    show_search_hits(ui_state, ui, theme, layout, &root);

    ui.add_space(2.0);
    let filter = ui_state.workspace_ui.filter.to_lowercase();
    let primary_name = ui_state
        .workspace_name()
        .unwrap_or_else(|| file_name_from_path(&root).to_owned());
    let primary_files = ui_state.workspace_ui.files.clone();
    let primary_dirs = ui_state.workspace_ui.dirs.clone();
    let multi_root = !ui_state.workspace_ui.extra_folders.is_empty();

    if multi_root {
        let header = CollapsingHeader::new(
            RichText::new(&primary_name)
                .strong()
                .color(theme.text_primary),
        )
        .id_salt(("workspace_explorer.root", &root))
        .default_open(true)
        .show(ui, |ui| {
            show_root_tree(
                ui_state,
                ui,
                theme,
                layout,
                &root,
                &primary_files,
                &primary_dirs,
                &filter,
                "workspace",
                true,
            );
        });
        layout.register_rect(
            "workspace_explorer.primary_root",
            header.header_response.rect,
        );
        primary_root_context_menu(&header.header_response, ui_state, &root);
    } else {
        ui.horizontal(|ui| {
            ui.label(section_heading(&primary_name, theme));
        });
        show_root_tree(
            ui_state,
            ui,
            theme,
            layout,
            &root,
            &primary_files,
            &primary_dirs,
            &filter,
            "workspace",
            true,
        );
    }

    let extras = ui_state.workspace_ui.extra_folders.clone();
    let mut detach_root: Option<String> = None;
    let mut switch_root: Option<String> = None;
    for (idx, extra) in extras.iter().enumerate() {
        ui.add_space(6.0);
        let id_prefix = format!("workspace.extra.{idx}");
        let header = CollapsingHeader::new(
            RichText::new(format!("{} (attached)", extra.name))
                .strong()
                .color(theme.text_primary),
        )
        .id_salt(("workspace_explorer.extra", &extra.root))
        .default_open(true)
        .show(ui, |ui| {
            show_root_tree(
                ui_state,
                ui,
                theme,
                layout,
                &extra.root,
                &extra.files,
                &extra.dirs,
                &filter,
                &id_prefix,
                false,
            );
        });
        layout.register_rect(
            format!("workspace_explorer.extra.{idx}"),
            header.header_response.rect,
        );
        header.header_response.context_menu(|ui| {
            mark_menu_open(ui.ctx());
            let readonly = ui_state.files_readonly(&extra.root);
            if !web && ui.button("Switch to This Workspace").clicked() {
                switch_root = Some(extra.root.clone());
                ui.close_menu();
            }
            if !readonly && let Some(kind) = new_file_items(ui) {
                ui_state.open_new_file_dialog(extra.root.clone(), String::new(), kind);
            }
            if !readonly && ui.button("New Folder...").clicked() {
                ui_state.open_new_folder_dialog(extra.root.clone(), String::new());
                ui.close_menu();
            }
            if !web && ui.button("Reveal in File Manager").clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::RevealInFileManager {
                        path: extra.root.clone(),
                    });
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Remove from Workspace").clicked() {
                detach_root = Some(extra.root.clone());
                ui.close_menu();
            }
        });
    }
    if let Some(target) = detach_root {
        ui_state.detach_workspace_folder(&target);
    }
    if let Some(target) = switch_root {
        ui_state.request_open_recent_workspace(&target);
    }

    show_workspace_sections(ui_state, ui, theme, layout, &root);
}

fn show_no_workspace_state(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    web: bool,
) {
    ui.add_space(6.0);
    ui.label(muted_caption(
        "Open a project folder to browse schematics, symbols, HDL, layouts and settings.",
        theme,
    ));
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let open = UiButton::new()
            .label("Open Workspace...")
            .variant(ButtonVariant::Primary)
            .show(ui, theme);
        layout.register_rect("workspace_explorer.open", open.rect);
        if open.clicked() {
            ui_state.request_open_workspace();
        }
        if !web {
            let new_ws = UiButton::new()
                .label("New Workspace...")
                .variant(ButtonVariant::Secondary)
                .show(ui, theme);
            layout.register_rect("workspace_explorer.new_workspace", new_ws.rect);
            if new_ws.clicked() {
                ui_state.open_new_workspace_dialog();
            }
        }
    });

    let recent = ui_state.workspace_ui.prefs.recent.clone();
    if !recent.is_empty() {
        ui.add_space(10.0);
        ui.label(section_heading("Recent Workspaces", theme));
        let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
        let mut action: Option<RecentWorkspaceAction> = None;
        let total_w = ui.available_width().max(120.0);
        let row_h = ui.spacing().interact_size.y.max(24.0);
        for (i, root) in recent.iter().take(6).enumerate() {
            let name = file_name_from_path(root);
            ui.allocate_ui_with_layout(
                egui::Vec2::new(total_w, row_h),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let remove = icon_button(
                        ui,
                        IconId::Close,
                        "Remove from Recent Workspaces",
                        theme.text_muted,
                        true,
                    );
                    layout.register_rect(
                        format!("workspace_explorer.recent.remove.{i}"),
                        remove.rect,
                    );
                    if remove.clicked() {
                        action = Some(RecentWorkspaceAction::Remove(root.clone()));
                    }

                    let row = ListRow::new(name).icon(Some(IconId::Folder));
                    let resp = list_row(ui, &row, false, theme).on_hover_text(root);
                    layout.register_rect(format!("workspace_explorer.recent.{i}"), resp.rect);
                    if resp.clicked() {
                        action = Some(RecentWorkspaceAction::Open(root.clone()));
                    }
                    if let Some(menu_action) = recent_workspace_context_menu(&resp, root, web) {
                        action = Some(menu_action);
                    }
                },
            );
        }
        if let Some(act) = action {
            apply_recent_workspace_action(ui_state, ui.ctx(), act);
        }
    }
}

pub(crate) enum RecentWorkspaceAction {
    Open(String),
    OpenNewWindow(String),
    Reveal(String),
    Terminal(String),
    CopyPath(String),
    Remove(String),
}

pub(crate) fn recent_workspace_context_menu(
    response: &egui::Response,
    root: &str,
    web: bool,
) -> Option<RecentWorkspaceAction> {
    let mut picked = None;
    response.context_menu(|ui| {
        mark_menu_open(ui.ctx());
        if ui.button("Open Workspace").clicked() {
            picked = Some(RecentWorkspaceAction::Open(root.to_owned()));
            ui.close_menu();
        }
        if !web && ui.button("Open in New Window").clicked() {
            picked = Some(RecentWorkspaceAction::OpenNewWindow(root.to_owned()));
            ui.close_menu();
        }
        ui.separator();
        if !web {
            if ui.button("Reveal in File Manager").clicked() {
                picked = Some(RecentWorkspaceAction::Reveal(root.to_owned()));
                ui.close_menu();
            }
            if ui.button("Open in Terminal").clicked() {
                picked = Some(RecentWorkspaceAction::Terminal(root.to_owned()));
                ui.close_menu();
            }
        }
        if ui.button("Copy Path").clicked() {
            picked = Some(RecentWorkspaceAction::CopyPath(root.to_owned()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Remove from Recent").clicked() {
            picked = Some(RecentWorkspaceAction::Remove(root.to_owned()));
            ui.close_menu();
        }
    });
    picked
}

pub(crate) fn apply_recent_workspace_action(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    action: RecentWorkspaceAction,
) {
    match action {
        RecentWorkspaceAction::Open(root) => ui_state.request_open_recent_workspace(&root),
        RecentWorkspaceAction::OpenNewWindow(root) => {
            ui_state.request_open_workspace_new_window(Some(root));
        }
        RecentWorkspaceAction::Reveal(path) => {
            ui_state
                .platform_requests
                .push(PlatformRequest::RevealInFileManager { path });
        }
        RecentWorkspaceAction::Terminal(dir) => {
            ui_state
                .platform_requests
                .push(PlatformRequest::OpenInTerminal { dir });
        }
        RecentWorkspaceAction::CopyPath(path) => ctx.copy_text(path),
        RecentWorkspaceAction::Remove(root) => ui_state.forget_recent_workspace(&root),
    }
}

fn show_action_bar(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    root: &str,
) {
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let readonly = ui_state.files_readonly(root);
    ui.horizontal_wrapped(|ui| {
        if !readonly {
            let new_sch = icon_button(
                ui,
                IconId::FilePlus,
                "New Schematic in Workspace...",
                theme.text_primary,
                true,
            );
            layout.register_rect("workspace_explorer.new_schematic", new_sch.rect);
            if new_sch.clicked() {
                ui_state.new_workspace_file(root, NewFileKind::Schematic);
            }

            let new_sym = icon_button(
                ui,
                IconId::EditSymbol,
                "New Symbol in Workspace...",
                theme.text_primary,
                true,
            );
            layout.register_rect("workspace_explorer.new_symbol", new_sym.rect);
            if new_sym.clicked() {
                ui_state.new_workspace_file(root, NewFileKind::Symbol);
            }

            let new_hdl = icon_button(
                ui,
                IconId::FileText,
                "New Verilog File in Workspace...",
                theme.text_primary,
                true,
            );
            layout.register_rect("workspace_explorer.new_verilog", new_hdl.rect);
            if new_hdl.clicked() {
                ui_state.new_workspace_file(root, NewFileKind::Verilog);
            }

            let new_dir = icon_button(
                ui,
                IconId::FolderPlus,
                "New Folder in Workspace...",
                theme.text_primary,
                true,
            );
            layout.register_rect("workspace_explorer.new_folder", new_dir.rect);
            if new_dir.clicked() {
                ui_state.open_new_folder_dialog(root.to_owned(), String::new());
            }
        }

        let add_folder = icon_button(
            ui,
            IconId::FolderOpen,
            "Add Folder to Workspace...",
            theme.text_primary,
            true,
        );
        layout.register_rect("workspace_explorer.add_folder", add_folder.rect);
        if add_folder.clicked() {
            ui_state.request_add_workspace_folder();
        }

        let quick_open = icon_button(
            ui,
            IconId::Search,
            &with_keys("Quick Open File...", "Ctrl/Cmd+P"),
            theme.text_primary,
            true,
        );
        layout.register_rect("workspace_explorer.quick_open", quick_open.rect);
        if quick_open.clicked() {
            if crate::shell::phone::is_phone(ui.ctx()) {
                ui_state.close_panel(crate::components::panel::PanelId::Workspace);
            }
            ui_state.toggle_quick_open();
        }

        if !readonly {
            let refresh = icon_button(
                ui,
                IconId::Refresh,
                "Refresh Workspace Files",
                theme.text_primary,
                true,
            );
            layout.register_rect("workspace_explorer.refresh", refresh.rect);
            if refresh.clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::RefreshWorkspaceFiles { root: None });
            }
        }

        let info = ui_state.session.workspace_info();
        let has_config =
            info["shared_file"].as_str().is_some() || info["local_file"].as_str().is_some();

        let more = menu_button(ui, "...", |ui| {
            if ui.button("Workspace Settings...").clicked() {
                ui_state.view = AppView::Home;
                ui_state.home_section = crate::app::types::HomeSection::Workspace;
                ui.close_menu();
            }
            if ui.button("Quick Open File...").clicked() {
                if crate::shell::phone::is_phone(ui.ctx()) {
                    ui_state.close_panel(crate::components::panel::PanelId::Workspace);
                }
                ui_state.toggle_quick_open();
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Check Workspace").clicked() {
                run_workspace_check(ui_state);
                ui.close_menu();
            }
            if !web
                && !has_config
                && ui
                    .button("Initialize Workspace (lunarschem.toml)")
                    .clicked()
            {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::InitWorkspace {
                        root: root.to_owned(),
                        yaml: false,
                    });
                ui.close_menu();
            }
            if !web && ui.button("Update Lock File").clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::WorkspaceWriteLock {
                        root: root.to_owned(),
                    });
                ui.close_menu();
            }
            if !web && ui.button("Clean Output (simulation/ & netlist/)").clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::WorkspaceClean {
                        root: root.to_owned(),
                    });
                ui.close_menu();
            }
            if !web {
                ui.separator();
                if ui.button("Reveal in File Manager").clicked() {
                    ui_state
                        .platform_requests
                        .push(PlatformRequest::RevealInFileManager {
                            path: root.to_owned(),
                        });
                    ui.close_menu();
                }
                if ui.button("Open in Terminal").clicked() {
                    ui_state
                        .platform_requests
                        .push(PlatformRequest::OpenInTerminal {
                            dir: root.to_owned(),
                        });
                    ui.close_menu();
                }
                if ui.button("Open Workspace in New Window...").clicked() {
                    ui_state.request_open_workspace_new_window(Some(root.to_owned()));
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui.button("Close Workspace").clicked() {
                ui_state.close_window_workspace();
                ui.close_menu();
            }
        });
        layout.register_rect("workspace_explorer.more", more.response.rect);
    });
}

fn primary_root_context_menu(response: &egui::Response, ui_state: &mut LunarSchemUi, root: &str) {
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let readonly = ui_state.files_readonly(root);
    response.context_menu(|ui| {
        mark_menu_open(ui.ctx());
        if !readonly && let Some(kind) = new_file_items(ui) {
            ui_state.open_new_file_dialog(root.to_owned(), String::new(), kind);
        }
        if !readonly && ui.button("New Folder...").clicked() {
            ui_state.open_new_folder_dialog(root.to_owned(), String::new());
            ui.close_menu();
        }
        if !web {
            ui.separator();
            if ui.button("Reveal in File Manager").clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::RevealInFileManager {
                        path: root.to_owned(),
                    });
                ui.close_menu();
            }
            if ui.button("Open in Terminal").clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::OpenInTerminal {
                        dir: root.to_owned(),
                    });
                ui.close_menu();
            }
        }
    });
}

fn show_search_hits(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    root: &str,
) {
    let Some(search) = ui_state.workspace_ui.search.clone() else {
        return;
    };
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(section_heading(
            format!("Search: \u{201c}{}\u{201d}", search.query),
            theme,
        ));
        let clear = UiButton::new().label("Clear").show(ui, theme);
        layout.register_rect("workspace_explorer.search_clear", clear.rect);
        if clear.clicked() {
            ui_state.workspace_ui.search = None;
        }
    });
    let summary = match (search.hits.len(), search.truncated) {
        (0, _) => format!("No matches in {} files.", search.searched),
        (n, false) => format!("{n} match(es) in {} files.", search.searched),
        (n, true) => format!("First {n} matches; narrow your query."),
    };
    ui.label(muted_caption(summary, theme));
    let mut open_hit = None;
    for (idx, hit) in search.hits.iter().take(60).enumerate() {
        let place = format!("{}:{}", hit.file, hit.line);
        let btn = UiButton::new().label(&place).show(ui, theme);
        layout.register_rect(format!("workspace_explorer.hit.{idx}"), btn.rect);
        if btn.clicked() {
            open_hit = Some(hit);
        }
        ui.label(
            RichText::new(&hit.text)
                .font(small_mono_font_id(ui))
                .color(theme.text_muted),
        );
    }
    if let Some(hit) = open_hit {
        ui_state.open_search_hit(root, hit);
    }
}

fn show_workspace_sections(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    root: &str,
) {
    let info = ui_state.session.workspace_info();
    if let Some(issues) = info["issues"].as_array().filter(|i| !i.is_empty()) {
        ui.add_space(8.0);
        CollapsingHeader::new(
            RichText::new(format!("Problems ({})", issues.len())).color(theme.warning),
        )
        .id_salt("workspace_explorer.problems")
        .default_open(true)
        .show(ui, |ui| {
            for issue in issues {
                let color = if issue["severity"] == "error" {
                    theme.danger
                } else {
                    theme.warning
                };
                ui.label(RichText::new(issue["message"].as_str().unwrap_or_default()).color(color));
                ui.label(muted_caption(
                    issue["file"].as_str().unwrap_or_default(),
                    theme,
                ));
            }
        });
    }

    let testbenches: Vec<(String, String)> = ui_state
        .session
        .workspace()
        .map(|ws| {
            ws.merged
                .testbenches
                .iter()
                .map(|(name, tb)| (name.clone(), tb.file.clone()))
                .collect()
        })
        .unwrap_or_default();
    if !testbenches.is_empty() {
        ui.add_space(6.0);
        CollapsingHeader::new(
            RichText::new(format!("Testbenches ({})", testbenches.len())).color(theme.text_primary),
        )
        .id_salt("workspace_explorer.testbenches")
        .default_open(false)
        .show(ui, |ui| {
            let mut open_tb: Option<String> = None;
            for (name, file) in &testbenches {
                let row = ListRow::new(name)
                    .icon(Some(IconId::Play))
                    .trailing(file.as_str());
                let resp = list_row(ui, &row, false, theme).on_hover_text(file);
                layout.register_rect(format!("workspace_explorer.tb.{name}"), resp.rect);
                if resp.clicked() {
                    open_tb = Some(file.clone());
                }
            }
            if let Some(rel) = open_tb {
                ui_state.request_open_workspace_file(root, &rel);
            }
        });
    }
}

/// The folder that new files of `kind` go to: `designs`, or `rtl` for Verilog, when the workspace
/// has it.
pub(crate) fn default_subdir(ui_state: &LunarSchemUi, kind: NewFileKind) -> String {
    let folder = match kind {
        NewFileKind::Schematic | NewFileKind::Symbol => "designs",
        NewFileKind::Verilog => "rtl",
    };
    let inside = |path: &String| {
        path.strip_prefix(folder)
            .is_some_and(|r| r.starts_with('/'))
    };
    let listed = &ui_state.workspace_ui;
    if listed.dirs.iter().any(|d| d == folder) || listed.files.iter().any(inside) {
        folder.to_owned()
    } else {
        String::new()
    }
}

impl LunarSchemUi {
    /// Ask for the name of a new file of `kind`, in the folder of the workspace for it.
    pub(crate) fn new_workspace_file(&mut self, root: &str, kind: NewFileKind) {
        let dir = default_subdir(self, kind);
        self.open_new_file_dialog(root.to_owned(), dir, kind);
    }

    /// Start a new Verilog file: in the workspace when one is open, else in a tab.
    pub(crate) fn new_verilog_file(&mut self) {
        match self.workspace_ui.root.clone() {
            Some(root) if self.web_sim.is_none() => {
                self.new_workspace_file(&root, NewFileKind::Verilog);
            }
            _ => self.new_hdl_file(),
        }
    }
}

/// Run `workspace.check` via the engine and summarize into `last_status_note` + toast.
pub(crate) fn run_workspace_check(ui_state: &mut LunarSchemUi) {
    match ui_state
        .session
        .execute("workspace.check", &serde_json::Value::Null)
    {
        Ok(val) => {
            let errors = val["errors"].as_u64().unwrap_or(0);
            let warnings = val["warnings"].as_u64().unwrap_or(0);
            let summary = if errors == 0 && warnings == 0 {
                "Workspace check: OK (0 errors, 0 warnings)".to_owned()
            } else {
                format!("Workspace check: {errors} error(s), {warnings} warning(s)")
            };
            let severity = if errors > 0 {
                crate::components::toast::Severity::Error
            } else if warnings > 0 {
                crate::components::toast::Severity::Info
            } else {
                crate::components::toast::Severity::Success
            };
            ui_state.workspace_ui.last_status_note = Some(summary.clone());
            ui_state.toasts.push(severity, summary);
        }
        Err(err) => ui_state.report_error(err.to_string()),
    }
}
