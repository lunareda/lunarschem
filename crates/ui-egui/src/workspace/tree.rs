// SPDX-License-Identifier: GPL-3.0-or-later
//! Recursive folder tree for the primary workspace and any attached multi-root folders.

use std::collections::{BTreeMap, BTreeSet};

use egui::{CollapsingHeader, RichText};

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::menu::mark_menu_open;
use crate::components::select_list::{ListRow, list_row};
use crate::style::icons::{IconId, paint_icon};
use crate::style::layout::InputMode;
use crate::style::theme::UiTheme;
use crate::style::typography::muted_caption;
use crate::workspace::{
    NewFileKind, WorkspaceFileKind, duplicate_rel_path, normalize_path, validate_move_target,
};

/// Most files shown in one root before asking the user to filter.
pub const MAX_LISTED_FILES: usize = 300;
/// A folder with at most this many files in its subtree starts open.
const OPEN_FOLDER_FILES: usize = 40;

#[derive(Debug, Default)]
struct FolderNode {
    subdirs: BTreeMap<String, FolderNode>,
    /// Relative paths (from workspace root) of files directly in this folder.
    files: Vec<String>,
}

impl FolderNode {
    fn insert_dir(&mut self, rel_dir: &str) {
        let mut node = self;
        for part in rel_dir.split('/').filter(|p| !p.is_empty()) {
            node = node.subdirs.entry(part.to_owned()).or_default();
        }
    }

    fn insert_file(&mut self, rel_file: &str) {
        let mut parts: Vec<&str> = rel_file.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return;
        }
        parts.pop();
        let mut node = self;
        for dir in parts {
            node = node.subdirs.entry(dir.to_owned()).or_default();
        }
        node.files.push(rel_file.to_owned());
    }

    fn file_count(&self) -> usize {
        self.files.len() + self.subdirs.values().map(Self::file_count).sum::<usize>()
    }
}

enum TreeAction {
    OpenFile(String),
    NewFile { dir: String, kind: NewFileKind },
    NewFolder { dir: String },
    Rename { rel: String },
    Move { old_rel: String, new_rel: String },
    OpenMove { rel: String, is_dir: bool },
    DuplicateFile { src_rel: String, dst_rel: String },
    Delete { rel: String, is_dir: bool },
    AddToLibrarySearch { rel_dir: String },
    Reveal { rel: String },
    CopyPath { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkspaceDragPayload {
    root: String,
    rel: String,
    is_dir: bool,
}

/// Draw a recursive folder + file tree for one workspace root.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_root_tree(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    root: &str,
    files: &[String],
    dirs: &[String],
    filter: &str,
    id_prefix: &str,
    is_primary: bool,
) {
    let needle = filter.trim().to_ascii_lowercase();
    let matching_files: Vec<&String> = files
        .iter()
        .filter(|f| needle.is_empty() || f.to_ascii_lowercase().contains(&needle))
        .collect();
    let matching_dirs: Vec<&String> = dirs
        .iter()
        .filter(|d| needle.is_empty() || d.to_ascii_lowercase().contains(&needle))
        .collect();

    if matching_files.is_empty() && matching_dirs.is_empty() {
        let msg = if needle.is_empty() {
            "Empty folder — use + Schematic or + Folder"
        } else {
            "No matching files or folders"
        };
        ui.label(muted_caption(msg, theme));
        return;
    }

    let mut tree = FolderNode::default();
    for dir in &matching_dirs {
        tree.insert_dir(dir);
    }
    for file in matching_files.iter().take(MAX_LISTED_FILES) {
        tree.insert_file(file);
    }

    let active_path = ui_state.front_path().map(|path| normalize_path(&path));
    let dirty_paths: BTreeSet<String> = ui_state
        .unsaved_paths()
        .map(|path| normalize_path(&path))
        .collect();
    // Another file came to the front: open its folders once, so that it is seen.
    let memory = egui::Id::new(("workspace_tree_shown", id_prefix, root));
    let before: Option<Option<String>> = ui.data(|d| d.get_temp(memory));
    let reveal = before.as_ref() != Some(&active_path);
    ui.data_mut(|d| d.insert_temp(memory, active_path.clone()));

    let readonly = ui_state.files_readonly(root);
    let web = ui_state.env_status.runtime == crate::app::types::HostRuntimeKind::WebWasm;
    // A finger that moves on the list scrolls it. Files are then moved from their menu.
    let draggable = !readonly
        && !crate::shell::phone::is_phone(ui.ctx())
        && InputMode::of_ctx(ui.ctx()) != InputMode::Touch;
    let ctx_info = TreeRenderContext {
        root,
        id_prefix,
        active_path: active_path.as_deref(),
        dirty_paths: &dirty_paths,
        reveal,
        files,
        filtering: !needle.is_empty(),
        is_primary,
        readonly,
        draggable,
        web,
    };

    let mut actions: Vec<TreeAction> = Vec::new();
    if draggable
        && egui::DragAndDrop::payload::<WorkspaceDragPayload>(ui.ctx())
            .is_some_and(|p| p.root == root && p.rel.contains('/'))
    {
        let (drop_rect, drop_resp) = ui.allocate_exact_size(
            egui::Vec2::new(ui.available_width().max(40.0), 26.0),
            egui::Sense::hover(),
        );
        let hovered_valid = drop_resp
            .dnd_hover_payload::<WorkspaceDragPayload>()
            .filter(|p| p.root == root)
            .and_then(|p| validate_move_target(&p.rel, "", p.is_dir).ok());
        let stroke_color = if hovered_valid.is_some() {
            theme.accent
        } else {
            theme.border_subtle
        };
        if hovered_valid.is_some() {
            ui.painter()
                .rect_filled(drop_rect, 4.0, theme.accent.gamma_multiply(0.14));
        }
        ui.painter().rect_stroke(
            drop_rect,
            4.0,
            egui::Stroke::new(
                if hovered_valid.is_some() {
                    1.5_f32
                } else {
                    1.0_f32
                },
                stroke_color,
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            drop_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop here to move to workspace root",
            egui::FontId::proportional(11.0),
            if hovered_valid.is_some() {
                theme.accent
            } else {
                theme.text_muted
            },
        );
        if let Some(released) = drop_resp.dnd_release_payload::<WorkspaceDragPayload>()
            && released.root == root
            && let Ok(new_rel) = validate_move_target(&released.rel, "", released.is_dir)
        {
            actions.push(TreeAction::Move {
                old_rel: (*released.rel).to_owned(),
                new_rel,
            });
        }
        ui.add_space(4.0);
    }
    render_node(ui, theme, layout, &tree, "", &ctx_info, &mut actions);

    if matching_files.len() > MAX_LISTED_FILES {
        ui.label(muted_caption(
            format!(
                "{} more file(s); type in the filter to narrow down",
                matching_files.len() - MAX_LISTED_FILES
            ),
            theme,
        ));
    }

    apply_actions(ui.ctx(), ui_state, root, actions);
}

struct TreeRenderContext<'a> {
    root: &'a str,
    id_prefix: &'a str,
    active_path: Option<&'a str>,
    dirty_paths: &'a BTreeSet<String>,
    /// The active file has just come to the front.
    reveal: bool,
    files: &'a [String],
    filtering: bool,
    is_primary: bool,
    readonly: bool,
    /// Whether a drag moves a file or folder.
    draggable: bool,
    /// In a browser, which has no file manager to show a file in.
    web: bool,
}

fn render_node(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    node: &FolderNode,
    current_rel: &str,
    cx: &TreeRenderContext<'_>,
    actions: &mut Vec<TreeAction>,
) {
    for (dir_name, child) in &node.subdirs {
        let rel_dir = if current_rel.is_empty() {
            dir_name.clone()
        } else {
            format!("{current_rel}/{dir_name}")
        };
        let count = child.file_count();
        let default_open = count <= OPEN_FOLDER_FILES;
        let inside = || {
            let path = cx.active_path?;
            let rel = path
                .strip_prefix(&normalize_path(cx.root))?
                .strip_prefix('/')?;
            rel.strip_prefix(&rel_dir)?.strip_prefix('/')
        };
        let open_override = (cx.filtering || (cx.reveal && inside().is_some())).then_some(true);
        let label = if count == 0 {
            format!("{dir_name}/  (no design files)")
        } else {
            format!("{dir_name}/")
        };
        let hover_col = theme.accent_hover;
        let muted_col = theme.text_muted;
        let header = CollapsingHeader::new(RichText::new(label).color(if count == 0 {
            theme.text_muted
        } else {
            theme.text_primary
        }))
        .id_salt((cx.id_prefix, "dir", cx.root, &rel_dir))
        .icon(move |ui, openness, response| {
            let icon = if openness > 0.5 {
                IconId::FolderOpen
            } else {
                IconId::Folder
            };
            let color = if response.hovered() {
                hover_col
            } else {
                muted_col
            };
            paint_icon(ui.painter(), response.rect, icon, color);
        })
        .default_open(default_open)
        .open(open_override)
        .show(ui, |ui| {
            render_node(ui, theme, layout, child, &rel_dir, cx, actions);
        });
        layout.register_rect(
            format!("{}.folder.{rel_dir}", cx.id_prefix),
            header.header_response.rect,
        );
        if cx.draggable {
            let drag_resp = header.header_response.interact(egui::Sense::drag());
            if drag_resp.drag_started() {
                drag_resp.dnd_set_drag_payload(WorkspaceDragPayload {
                    root: cx.root.to_owned(),
                    rel: rel_dir.clone(),
                    is_dir: true,
                });
            }
            if let Some(payload) = header
                .header_response
                .dnd_hover_payload::<WorkspaceDragPayload>()
                && payload.root == cx.root
                && validate_move_target(&payload.rel, &rel_dir, payload.is_dir).is_ok()
            {
                ui.painter().rect_stroke(
                    header.header_response.rect.expand(1.0),
                    3.0,
                    egui::Stroke::new(1.5_f32, theme.accent),
                    egui::StrokeKind::Inside,
                );
                if let Some(released) = header
                    .header_response
                    .dnd_release_payload::<WorkspaceDragPayload>()
                    && released.root == cx.root
                    && let Ok(new_rel) =
                        validate_move_target(&released.rel, &rel_dir, released.is_dir)
                {
                    actions.push(TreeAction::Move {
                        old_rel: (*released.rel).to_owned(),
                        new_rel,
                    });
                }
            }
        }
        header.header_response.context_menu(|ui| {
            mark_menu_open(ui.ctx());
            folder_context_menu(ui, &rel_dir, cx, actions);
        });
    }

    for rel_file in &node.files {
        let file_name = rel_file.rsplit('/').next().unwrap_or(rel_file);
        let full = format!("{}/{rel_file}", normalize_path(cx.root));
        let is_active = cx.active_path == Some(full.as_str());
        let is_dirty = cx.dirty_paths.contains(full.as_str());
        let kind = WorkspaceFileKind::classify(rel_file);
        let display_name = if is_dirty {
            format!("{file_name}*")
        } else {
            file_name.to_owned()
        };
        let badge = WorkspaceFileKind::badge(rel_file);
        let mut row = ListRow::new(&display_name)
            .icon(Some(kind.icon()))
            .draggable(cx.draggable);
        if !badge.is_empty() {
            row = row.trailing(badge);
        }
        let resp = ui
            .scope(|ui| {
                if crate::shell::phone::is_phone(ui.ctx()) {
                    ui.spacing_mut().interact_size.y = 32.0;
                }
                list_row(ui, &row, is_active, theme)
            })
            .inner
            .on_hover_text(rel_file);
        layout.register_rect(format!("{}.file.{rel_file}", cx.id_prefix), resp.rect);
        if is_active && cx.reveal {
            resp.scroll_to_me(None);
        }
        if cx.draggable && resp.drag_started() {
            resp.dnd_set_drag_payload(WorkspaceDragPayload {
                root: cx.root.to_owned(),
                rel: rel_file.clone(),
                is_dir: false,
            });
        }
        if resp.clicked() {
            actions.push(TreeAction::OpenFile(rel_file.clone()));
        }
        resp.context_menu(|ui| {
            mark_menu_open(ui.ctx());
            file_context_menu(ui, rel_file, cx, actions);
        });
    }
}

/// The menu rows for a new file of each kind. Returns the one chosen.
pub(crate) fn new_file_items(ui: &mut egui::Ui) -> Option<NewFileKind> {
    let mut chosen = None;
    for kind in NewFileKind::ALL {
        if ui.button(format!("{}...", kind.title())).clicked() {
            chosen = Some(kind);
            ui.close_menu();
        }
    }
    chosen
}

fn folder_context_menu(
    ui: &mut egui::Ui,
    rel_dir: &str,
    cx: &TreeRenderContext<'_>,
    actions: &mut Vec<TreeAction>,
) {
    if !cx.readonly
        && let Some(kind) = new_file_items(ui)
    {
        actions.push(TreeAction::NewFile {
            dir: rel_dir.to_owned(),
            kind,
        });
    }
    if ui
        .add_enabled(!cx.readonly, egui::Button::new("New Folder..."))
        .clicked()
    {
        actions.push(TreeAction::NewFolder {
            dir: rel_dir.to_owned(),
        });
        ui.close_menu();
    }
    ui.separator();
    if cx.is_primary
        && ui
            .add_enabled(
                !cx.readonly,
                egui::Button::new("Add to Library Search Paths"),
            )
            .clicked()
    {
        actions.push(TreeAction::AddToLibrarySearch {
            rel_dir: rel_dir.to_owned(),
        });
        ui.close_menu();
    }
    if !cx.web && ui.button("Reveal in File Manager").clicked() {
        actions.push(TreeAction::Reveal {
            rel: rel_dir.to_owned(),
        });
        ui.close_menu();
    }
    if ui.button("Copy Relative Path").clicked() {
        actions.push(TreeAction::CopyPath {
            text: rel_dir.to_owned(),
        });
        ui.close_menu();
    }
    if !cx.readonly {
        ui.separator();
        if ui.button("Rename...").clicked() {
            actions.push(TreeAction::Rename {
                rel: rel_dir.to_owned(),
            });
            ui.close_menu();
        }
        if ui.button("Move to Folder...").clicked() {
            actions.push(TreeAction::OpenMove {
                rel: rel_dir.to_owned(),
                is_dir: true,
            });
            ui.close_menu();
        }
        if ui.button("Delete Folder...").clicked() {
            actions.push(TreeAction::Delete {
                rel: rel_dir.to_owned(),
                is_dir: true,
            });
            ui.close_menu();
        }
    }
}

fn file_context_menu(
    ui: &mut egui::Ui,
    rel_file: &str,
    cx: &TreeRenderContext<'_>,
    actions: &mut Vec<TreeAction>,
) {
    if ui.button("Open").clicked() {
        actions.push(TreeAction::OpenFile(rel_file.to_owned()));
        ui.close_menu();
    }
    if !cx.web && ui.button("Reveal in File Manager").clicked() {
        actions.push(TreeAction::Reveal {
            rel: rel_file.to_owned(),
        });
        ui.close_menu();
    }
    if ui.button("Copy Relative Path").clicked() {
        actions.push(TreeAction::CopyPath {
            text: rel_file.to_owned(),
        });
        ui.close_menu();
    }
    if !cx.readonly {
        ui.separator();
        if ui.button("Rename...").clicked() {
            actions.push(TreeAction::Rename {
                rel: rel_file.to_owned(),
            });
            ui.close_menu();
        }
        if ui.button("Move to Folder...").clicked() {
            actions.push(TreeAction::OpenMove {
                rel: rel_file.to_owned(),
                is_dir: false,
            });
            ui.close_menu();
        }
        if ui.button("Duplicate").clicked() {
            actions.push(TreeAction::DuplicateFile {
                src_rel: rel_file.to_owned(),
                dst_rel: duplicate_rel_path(rel_file, cx.files),
            });
            ui.close_menu();
        }
        if ui.button("Delete...").clicked() {
            actions.push(TreeAction::Delete {
                rel: rel_file.to_owned(),
                is_dir: false,
            });
            ui.close_menu();
        }
    }
}

fn apply_actions(
    ctx: &egui::Context,
    ui_state: &mut LunarSchemUi,
    root: &str,
    actions: Vec<TreeAction>,
) {
    let norm_root = normalize_path(root);
    for action in actions {
        match action {
            TreeAction::OpenFile(rel) => {
                ui_state.request_open_workspace_file(root, &rel);
                if crate::shell::phone::is_phone(ctx) {
                    ui_state.close_panel(crate::components::panel::PanelId::Workspace);
                }
            }
            TreeAction::NewFile { dir, kind } => {
                ui_state.open_new_file_dialog(root.to_owned(), dir, kind);
            }
            TreeAction::NewFolder { dir } => {
                ui_state.open_new_folder_dialog(root.to_owned(), dir);
            }
            TreeAction::Rename { rel } => {
                ui_state.open_rename_dialog(root.to_owned(), rel);
            }
            TreeAction::Move { old_rel, new_rel } => {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::RenameWorkspaceEntry {
                        root: root.to_owned(),
                        old_rel,
                        new_rel,
                    });
            }
            TreeAction::OpenMove { rel, is_dir } => {
                ui_state.open_move_dialog(root.to_owned(), rel, is_dir);
            }
            TreeAction::DuplicateFile { src_rel, dst_rel } => {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::DuplicateWorkspaceFile {
                        root: root.to_owned(),
                        src_rel,
                        dst_rel,
                    });
            }
            TreeAction::Delete { rel, is_dir } => {
                ui_state.open_delete_dialog(root.to_owned(), rel, is_dir);
            }
            TreeAction::AddToLibrarySearch { rel_dir } => {
                let mut paths = ui_state
                    .session
                    .workspace()
                    .map(|ws| ws.merged.libraries.search_paths.clone())
                    .unwrap_or_default();
                if !paths.contains(&rel_dir) {
                    paths.push(rel_dir);
                    if let Ok(json_val) = serde_json::to_string(&paths) {
                        ui_state.request_save_workspace_setting(
                            "libraries.search_paths",
                            Some(&json_val),
                            false,
                        );
                    }
                }
            }
            TreeAction::Reveal { rel } => {
                let path = if rel.is_empty() {
                    norm_root.clone()
                } else {
                    format!("{norm_root}/{rel}")
                };
                ui_state
                    .platform_requests
                    .push(PlatformRequest::RevealInFileManager { path });
            }
            TreeAction::CopyPath { text } => {
                ctx.copy_text(text.clone());
                ui_state.toasts.push(
                    crate::components::toast::Severity::Info,
                    format!("Copied path: {text}"),
                );
            }
        }
    }
}
