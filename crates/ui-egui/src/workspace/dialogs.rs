// SPDX-License-Identifier: GPL-3.0-or-later
//! Modal dialogs for creating workspaces, files, folders, renaming, and deleting.

use egui::{Context, Id, RichText};

use lunarschem_script::WorkspaceFormat;
use lunarschem_script::starter::{Starter, WorkspaceKind};

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::app::workspace_ui::WorkspaceDialogState;
use crate::components::button::UiButton;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::form::Form;
use crate::components::segmented::Segmented;
use crate::components::select::Select;
use crate::components::text_access::AcceptSetValue;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};
use crate::workspace::{join_rel, validate_entry_name, validate_move_target};

/// Draw the active workspace modal dialog, if one is open.
pub(crate) fn show_workspace_dialog(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(mut dialog) = ui_state.workspace_ui.dialog.clone() else {
        return;
    };
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let mut pick_parent_dir = false;
    let mut rects: Vec<(&'static str, egui::Rect)> = Vec::new();

    enum Outcome {
        Keep(WorkspaceDialogState),
        Cancel,
        Submit(Vec<PlatformRequest>),
        SubmitKeep(WorkspaceDialogState, Vec<PlatformRequest>),
        /// Save the tab, which it closes or not, to this file.
        Save(u64, bool, String),
    }

    let result = match &mut dialog {
        WorkspaceDialogState::NewWorkspace {
            parent_dir,
            name,
            kind,
            format_yaml,
            pdk,
            use_designs_dir,
            init_git,
            error,
        } => {
            // An empty name puts the workspace in the chosen folder itself.
            let validation = if name.trim().is_empty() {
                Ok(String::new())
            } else {
                validate_entry_name(name).map_err(str::to_owned)
            };
            let location = parent_dir.trim().trim_end_matches(['/', '\\']).to_owned();
            let problem: Option<String> = if location.is_empty() {
                Some("Choose the folder for the workspace.".to_owned())
            } else {
                validation.as_ref().err().map(|e| format!("Name: {e}"))
            };
            let can_submit = problem.is_none();
            let shown_error = error.clone().or_else(|| problem.clone());
            let outcome = Dialog::new(
                DialogButton::id("Create Workspace", "modal.workspace_dialog.confirm"),
                DialogButton::id("Cancel", "modal.workspace_dialog.cancel"),
            )
            .error(shown_error.as_deref())
            .enter(enter && can_submit)
            .show_modal(ctx, theme, Id::new("workspace_new_modal"), layout, |ui| {
                ui.label(panel_title("New Workspace", theme));
                ui.separator();
                Form::new("workspace_new_form").show(ui, |form| {
                    form.row("Folder", |ui| {
                        let w = (ui.available_width() - 90.0).clamp(100.0, 220.0);
                        let resp = ui
                            .add(
                                egui::TextEdit::singleline(parent_dir)
                                    .margin(crate::style::INPUT_MARGIN)
                                    .hint_text("/path/to/projects")
                                    .desired_width(w),
                            )
                            .accept_set_value(ui, parent_dir);
                        if resp.changed() {
                            *error = None;
                        }
                        let browse = UiButton::new().label("Browse...").show(ui, theme);
                        rects.push(("modal.workspace_dialog.browse_parent", browse.rect));
                        if browse.clicked() {
                            pick_parent_dir = true;
                        }
                    });
                    let name_resp = form.text("New subfolder", name);
                    if name_resp.changed() {
                        *error = None;
                    }
                    rects.push(("modal.workspace_dialog.name", name_resp.rect));
                    form.row("For", |ui| {
                        let resp = Segmented::new(Some(*kind))
                            .options(WorkspaceKind::ALL.map(|kind| (kind, kind.label())))
                            .show(ui, theme);
                        for (kind, option) in &resp.options {
                            let id = match kind {
                                WorkspaceKind::Analog => "modal.workspace_dialog.analog",
                                WorkspaceKind::Digital => "modal.workspace_dialog.digital",
                                WorkspaceKind::Mixed => "modal.workspace_dialog.mixed",
                            };
                            rects.push((id, option.rect));
                        }
                        if let Some(picked) = resp.picked {
                            *kind = picked;
                        }
                    });
                    form.row("Config format", |ui| {
                        let resp = Segmented::new(Some(usize::from(*format_yaml)))
                            .option(0, "lunarschem.toml")
                            .option(1, "lunarschem.yaml")
                            .show(ui, theme);
                        if let Some(picked) = resp.picked {
                            *format_yaml = picked == 1;
                        }
                    });
                    form.row("PDK", |ui| {
                        Select::new("workspace_new_pdk", pdk)
                            .option(String::new(), "None")
                            .option("sky130A".to_owned(), "SKY130 (sky130A)")
                            .option("gf180mcuD".to_owned(), "GF180MCU (gf180mcuD)")
                            .option("ihp-sg13g2".to_owned(), "IHP SG13G2")
                            .width(160.0)
                            .show(ui);
                    });
                    form.row("Options", |ui| {
                        ui.vertical(|ui| {
                            if *kind == WorkspaceKind::Analog {
                                ui.checkbox(use_designs_dir, "Create designs/ subfolder");
                            }
                            ui.checkbox(init_git, "Initialize Git repository");
                        });
                    });
                });
                if let Ok(clean_name) = &validation
                    && !location.is_empty()
                {
                    let target = if clean_name.is_empty() {
                        location.clone()
                    } else {
                        format!("{location}/{clean_name}")
                    };
                    if kind.has_digital() {
                        ui.label(muted_caption(
                            "Starts with a small counter in rtl, its testbench in tb, and a folder for layouts.",
                            theme,
                        ));
                    }
                    ui.label(muted_caption(
                        format!("Workspace folder: {target} (must be empty or new)"),
                        theme,
                    ));
                } else {
                    ui.label(muted_caption(
                        "Leave New subfolder empty to make the chosen folder the workspace.",
                        theme,
                    ));
                }
            });
            match outcome {
                Some(DialogOutcome::Primary) if can_submit => {
                    let clean = validation.unwrap_or_default();
                    let request = PlatformRequest::CreateNewWorkspace {
                        parent_dir: Some(location),
                        starter: Starter {
                            name: clean,
                            pdk: (!pdk.trim().is_empty()).then(|| pdk.trim().to_owned()),
                            kind: *kind,
                            format: if *format_yaml {
                                WorkspaceFormat::Yaml
                            } else {
                                WorkspaceFormat::Toml
                            },
                            designs_dir: *use_designs_dir || *kind == WorkspaceKind::Mixed,
                        },
                        init_git: *init_git,
                    };
                    // Stays open until the host answers (see `finish_new_workspace`).
                    *error = None;
                    Outcome::SubmitKeep(dialog, vec![request])
                }
                Some(DialogOutcome::Cancel) => Outcome::Cancel,
                _ => Outcome::Keep(dialog),
            }
        }
        WorkspaceDialogState::NewFile {
            root,
            dir,
            name,
            kind,
        } => {
            let (title, ext) = (kind.title(), kind.extension());
            let validation = validate_entry_name(name);
            let error_msg = validation.as_ref().err().copied();
            let focus_id = Id::new("workspace_new_file_focus");
            let tried_id = Id::new("workspace_new_file_tried");
            let tried_empty = ctx.data(|d| d.get_temp::<bool>(tried_id).unwrap_or(false));
            let outcome = Dialog::new(
                DialogButton::id("Create", "modal.workspace_dialog.confirm"),
                DialogButton::id("Cancel", "modal.workspace_dialog.cancel"),
            )
            .error(if name.is_empty() && !tried_empty {
                None
            } else {
                error_msg
            })
            .enter(enter && validation.is_ok())
            .show_modal(
                ctx,
                theme,
                Id::new("workspace_new_file_modal"),
                layout,
                |ui| {
                    ui.label(panel_title(title, theme));
                    ui.separator();
                    let folder_label = if dir.is_empty() {
                        "(workspace root)".to_owned()
                    } else {
                        format!("{dir}/")
                    };
                    ui.label(muted_caption(format!("In {folder_label}"), theme));
                    ui.add_space(4.0);
                    Form::new("workspace_new_file_form").show(ui, |form| {
                        let resp = form.name("File name", name);
                        if ctx.data(|d| !d.get_temp::<bool>(focus_id).unwrap_or(false)) {
                            resp.request_focus();
                            ctx.data_mut(|d| d.insert_temp(focus_id, true));
                        }
                        rects.push(("modal.workspace_dialog.name", resp.rect));
                    });
                    ui.label(muted_caption(
                        format!("If no extension is typed, `{ext}` is added automatically."),
                        theme,
                    ));
                },
            );
            match outcome {
                Some(DialogOutcome::Primary) if validation.is_ok() => {
                    ctx.data_mut(|d| {
                        d.remove::<bool>(focus_id);
                        d.remove::<bool>(tried_id);
                    });
                    let file_name = kind.file_name(&validation.unwrap_or_default());
                    let rel_path = join_rel(dir, &file_name);
                    Outcome::Submit(vec![PlatformRequest::CreateWorkspaceFile {
                        root: root.clone(),
                        rel_path,
                        kind: *kind,
                    }])
                }
                Some(DialogOutcome::Primary) => {
                    ctx.data_mut(|d| d.insert_temp(tried_id, true));
                    Outcome::Keep(dialog)
                }
                Some(DialogOutcome::Cancel) => {
                    ctx.data_mut(|d| {
                        d.remove::<bool>(focus_id);
                        d.remove::<bool>(tried_id);
                    });
                    Outcome::Cancel
                }
                _ => Outcome::Keep(dialog),
            }
        }
        WorkspaceDialogState::NewFolder { root, dir, name } => {
            let validation = validate_entry_name(name);
            let error_msg = validation.as_ref().err().copied();
            let focus_id = Id::new("workspace_new_folder_focus");
            let tried_id = Id::new("workspace_new_folder_tried");
            let tried_empty = ctx.data(|d| d.get_temp::<bool>(tried_id).unwrap_or(false));
            let outcome = Dialog::new(
                DialogButton::id("Create Folder", "modal.workspace_dialog.confirm"),
                DialogButton::id("Cancel", "modal.workspace_dialog.cancel"),
            )
            .error(if name.is_empty() && !tried_empty {
                None
            } else {
                error_msg
            })
            .enter(enter && validation.is_ok())
            .show_modal(
                ctx,
                theme,
                Id::new("workspace_new_folder_modal"),
                layout,
                |ui| {
                    ui.label(panel_title("New Folder", theme));
                    ui.separator();
                    let folder_label = if dir.is_empty() {
                        "(workspace root)".to_owned()
                    } else {
                        format!("{dir}/")
                    };
                    ui.label(muted_caption(format!("Inside {folder_label}"), theme));
                    ui.add_space(4.0);
                    Form::new("workspace_new_folder_form").show(ui, |form| {
                        let resp = form.name("Folder name", name);
                        if ctx.data(|d| !d.get_temp::<bool>(focus_id).unwrap_or(false)) {
                            resp.request_focus();
                            ctx.data_mut(|d| d.insert_temp(focus_id, true));
                        }
                        rects.push(("modal.workspace_dialog.name", resp.rect));
                    });
                },
            );
            match outcome {
                Some(DialogOutcome::Primary) if validation.is_ok() => {
                    ctx.data_mut(|d| {
                        d.remove::<bool>(focus_id);
                        d.remove::<bool>(tried_id);
                    });
                    let clean = validation.unwrap_or_default();
                    let rel_path = join_rel(dir, &clean);
                    Outcome::Submit(vec![PlatformRequest::CreateWorkspaceDir {
                        root: root.clone(),
                        rel_path,
                    }])
                }
                Some(DialogOutcome::Primary) => {
                    ctx.data_mut(|d| d.insert_temp(tried_id, true));
                    Outcome::Keep(dialog)
                }
                Some(DialogOutcome::Cancel) => {
                    ctx.data_mut(|d| {
                        d.remove::<bool>(focus_id);
                        d.remove::<bool>(tried_id);
                    });
                    Outcome::Cancel
                }
                _ => Outcome::Keep(dialog),
            }
        }
        WorkspaceDialogState::Rename {
            root,
            old_rel,
            new_name,
        } => {
            let validation = validate_entry_name(new_name);
            let error_msg = validation.as_ref().err().copied();
            let focus_id = Id::new("workspace_rename_focus");
            let tried_id = Id::new("workspace_rename_tried");
            let tried_empty = ctx.data(|d| d.get_temp::<bool>(tried_id).unwrap_or(false));
            let outcome = Dialog::new(
                DialogButton::id("Rename", "modal.workspace_dialog.confirm"),
                DialogButton::id("Cancel", "modal.workspace_dialog.cancel"),
            )
            .error(if new_name.is_empty() && !tried_empty {
                None
            } else {
                error_msg
            })
            .enter(enter && validation.is_ok())
            .show_modal(
                ctx,
                theme,
                Id::new("workspace_rename_modal"),
                layout,
                |ui| {
                    ui.label(panel_title("Rename", theme));
                    ui.separator();
                    ui.label(muted_caption(format!("Current: {old_rel}"), theme));
                    ui.add_space(4.0);
                    Form::new("workspace_rename_form").show(ui, |form| {
                        let resp = form.name("New name", new_name);
                        if ctx.data(|d| !d.get_temp::<bool>(focus_id).unwrap_or(false)) {
                            resp.request_focus();
                            ctx.data_mut(|d| d.insert_temp(focus_id, true));
                        }
                        rects.push(("modal.workspace_dialog.name", resp.rect));
                    });
                },
            );
            match outcome {
                Some(DialogOutcome::Primary) if validation.is_ok() => {
                    ctx.data_mut(|d| {
                        d.remove::<bool>(focus_id);
                        d.remove::<bool>(tried_id);
                    });
                    let clean = validation.unwrap_or_default();
                    let parent = old_rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                    let new_rel = join_rel(parent, &clean);
                    Outcome::Submit(vec![PlatformRequest::RenameWorkspaceEntry {
                        root: root.clone(),
                        old_rel: old_rel.clone(),
                        new_rel,
                    }])
                }
                Some(DialogOutcome::Primary) => {
                    ctx.data_mut(|d| d.insert_temp(tried_id, true));
                    Outcome::Keep(dialog)
                }
                Some(DialogOutcome::Cancel) => {
                    ctx.data_mut(|d| {
                        d.remove::<bool>(focus_id);
                        d.remove::<bool>(tried_id);
                    });
                    Outcome::Cancel
                }
                _ => Outcome::Keep(dialog),
            }
        }
        WorkspaceDialogState::Move {
            root,
            old_rel,
            is_dir,
            target_dir,
        } => {
            let options =
                move_target_options(ui_state.workspace_ui.dirs_for_root(root), old_rel, *is_dir);
            let validation = validate_move_target(old_rel, target_dir, *is_dir);
            let error_msg = validation.as_ref().err().copied();
            let outcome = Dialog::new(
                DialogButton::id("Move", "modal.workspace_dialog.confirm"),
                DialogButton::id("Cancel", "modal.workspace_dialog.cancel"),
            )
            .error(error_msg)
            .enter(enter && validation.is_ok())
            .show_modal(ctx, theme, Id::new("workspace_move_modal"), layout, |ui| {
                ui.label(panel_title("Move to Folder", theme));
                ui.separator();
                ui.label(muted_caption(format!("Item: {old_rel}"), theme));
                ui.add_space(4.0);
                Form::new("workspace_move_form").show(ui, |form| {
                    form.row("Destination", |ui| {
                        let select_w = ui.available_width().clamp(120.0, 220.0);
                        let mut select = Select::new("workspace_move_target", target_dir);
                        for dir in &options {
                            let label = if dir.is_empty() {
                                "(workspace root)".to_owned()
                            } else {
                                dir.clone()
                            };
                            select = select.option(dir.clone(), label);
                        }
                        let resp = select.width(select_w).show(ui);
                        rects.push(("modal.workspace_dialog.move_target", resp.response.rect));
                    });
                });
            });
            match outcome {
                Some(DialogOutcome::Primary) => match validation {
                    Ok(new_rel) => Outcome::Submit(vec![PlatformRequest::RenameWorkspaceEntry {
                        root: root.clone(),
                        old_rel: old_rel.clone(),
                        new_rel,
                    }]),
                    Err(_) => Outcome::Keep(dialog),
                },
                Some(DialogOutcome::Cancel) => Outcome::Cancel,
                _ => Outcome::Keep(dialog),
            }
        }
        WorkspaceDialogState::Delete { root, rel, is_dir } => {
            let confirm_label = if *is_dir {
                "Delete Folder"
            } else {
                "Delete File"
            };
            let outcome = Dialog::without_primary(DialogButton::id(
                "Cancel",
                "modal.workspace_dialog.cancel",
            ))
            .danger(DialogButton::id(
                confirm_label,
                "modal.workspace_dialog.confirm",
            ))
            .enter(false)
            .show_modal(
                ctx,
                theme,
                Id::new("workspace_delete_modal"),
                layout,
                |ui| {
                    ui.label(panel_title(
                        if *is_dir {
                            "Delete Folder?"
                        } else {
                            "Delete File?"
                        },
                        theme,
                    ));
                    ui.separator();
                    ui.label(
                        RichText::new(format!("\u{201c}{rel}\u{201d} will be removed from disk."))
                            .color(theme.text_primary),
                    );
                    if *is_dir {
                        ui.label(
                            RichText::new("Everything inside this folder will also be removed.")
                                .color(theme.warning),
                        );
                    }
                },
            );
            match outcome {
                Some(DialogOutcome::Extra) => {
                    Outcome::Submit(vec![PlatformRequest::DeleteWorkspaceEntry {
                        root: root.clone(),
                        rel_path: rel.clone(),
                        is_dir: *is_dir,
                    }])
                }
                Some(DialogOutcome::Cancel | DialogOutcome::Primary) => Outcome::Cancel,
                None => Outcome::Keep(dialog),
            }
        }
        WorkspaceDialogState::SaveAs {
            root,
            tab_id,
            close,
            dir,
            name,
        } => {
            let folders = move_target_options(ui_state.workspace_ui.dirs_for_root(root), "", false);
            let validation = validate_entry_name(name);
            let outcome = Dialog::new(
                DialogButton::id("Save", "modal.workspace_dialog.confirm"),
                DialogButton::id("Cancel", "modal.workspace_dialog.cancel"),
            )
            .error(validation.as_ref().err().copied())
            .enter(enter && validation.is_ok())
            .show_modal(
                ctx,
                theme,
                Id::new("workspace_save_as_modal"),
                layout,
                |ui| {
                    ui.label(panel_title("Save As", theme));
                    ui.separator();
                    ui.label(muted_caption(format!("In {root}"), theme));
                    ui.add_space(4.0);
                    Form::new("workspace_save_as_form").show(ui, |form| {
                        let resp = form.name("File name", name);
                        rects.push(("modal.workspace_dialog.name", resp.rect));
                        form.row("Folder", |ui| {
                            let width = ui.available_width().clamp(120.0, 220.0);
                            let mut select = Select::new("workspace_save_as_folder", dir);
                            for folder in &folders {
                                let label = if folder.is_empty() {
                                    "(workspace root)".to_owned()
                                } else {
                                    folder.clone()
                                };
                                select = select.option(folder.clone(), label);
                            }
                            let resp = select.width(width).show(ui);
                            rects.push(("modal.workspace_dialog.save_folder", resp.response.rect));
                        });
                    });
                },
            );
            match (outcome, validation) {
                (Some(DialogOutcome::Primary), Ok(clean)) => {
                    Outcome::Save(*tab_id, *close, format!("{root}/{}", join_rel(dir, &clean)))
                }
                (Some(DialogOutcome::Cancel), _) => Outcome::Cancel,
                _ => Outcome::Keep(dialog),
            }
        }
    };

    for (id, rect) in rects {
        layout.register_rect(id, rect);
    }
    if pick_parent_dir {
        ui_state
            .platform_requests
            .push(PlatformRequest::PickNewWorkspaceParentDir);
    }
    match result {
        Outcome::Keep(state) => {
            ui_state.workspace_ui.dialog = Some(state);
        }
        Outcome::Cancel => {
            ui_state.workspace_ui.dialog = None;
        }
        Outcome::Submit(requests) => {
            ui_state.workspace_ui.dialog = None;
            ui_state.platform_requests.extend(requests);
        }
        Outcome::Save(tab_id, close, path) => {
            ui_state.workspace_ui.dialog = None;
            ui_state.save_named(tab_id, close, path);
        }
        Outcome::SubmitKeep(state, requests) => {
            ui_state.workspace_ui.dialog = Some(state);
            ui_state.platform_requests.extend(requests);
        }
    }
    ctx.request_repaint();
}

/// Destination folders selectable in the Move dialog, excluding self/descendants.
pub(crate) fn move_target_options(dirs: &[String], old_rel: &str, is_dir: bool) -> Vec<String> {
    let old = old_rel.trim_matches('/');
    let mut out = vec![String::new()];
    let mut rest: Vec<String> = dirs
        .iter()
        .map(|d| d.trim_matches('/').to_owned())
        .filter(|d| !d.is_empty())
        .filter(|d| !is_dir || (d != old && !d.starts_with(&format!("{old}/"))))
        .collect();
    rest.sort();
    rest.dedup();
    out.extend(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::move_target_options;

    #[test]
    fn move_target_options_excludes_self_and_nested_descendants() {
        let dirs = vec![
            "blocks".to_owned(),
            "blocks/sub".to_owned(),
            "sim".to_owned(),
        ];
        assert_eq!(
            move_target_options(&dirs, "blocks", true),
            vec![String::new(), "sim".to_owned()]
        );
        assert_eq!(
            move_target_options(&dirs, "blocks/sub/ota.lsch", false),
            vec![
                String::new(),
                "blocks".to_owned(),
                "blocks/sub".to_owned(),
                "sim".to_owned()
            ]
        );
    }
}
