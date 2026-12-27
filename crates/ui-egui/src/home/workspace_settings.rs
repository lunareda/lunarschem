// SPDX-License-Identifier: GPL-3.0-or-later
//! Structured workspace settings (General, PDK & Corners, Library Search Paths,
//! Testbenches) plus the Advanced key-value settings table and editor.

use egui::RichText;

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::{HostRuntimeKind, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::form::Form;
use crate::components::select::Select;
use crate::components::text_access::AcceptSetValue;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading, small_mono_font_id};

/// Structured workspace settings + Advanced key-value settings editor.
pub(crate) fn show_settings(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    filter: &str,
) {
    show_structured_sections(ui_state, ui, theme, layout);

    ui.add_space(12.0);
    ui.label(section_heading("All Settings (Advanced)", theme));
    ui.label(muted_caption(
        "Click any editable setting to load it into the editor below. The local file is for \
         this computer only and is not shared; API keys never go in either file.",
        theme,
    ));
    ui.add_space(4.0);
    let rows: Vec<(String, String, &'static str)> = ui_state
        .session
        .workspace()
        .map(|ws| {
            ws.settings()
                .into_iter()
                .map(|r| (r.key, value_text(&r.value), r.layer.label()))
                .collect()
        })
        .unwrap_or_default();
    let mut picked: Option<(String, String, bool)> = None;
    egui::Grid::new("workspace_settings_grid")
        .num_columns(3)
        .spacing([12.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            for (key, value, layer) in rows
                .iter()
                .filter(|(k, v, _)| filter.is_empty() || k.contains(filter) || v.contains(filter))
            {
                let read_only_key = key == "workspace.schema";
                if read_only_key {
                    ui.label(
                        RichText::new(key)
                            .font(small_mono_font_id(ui))
                            .color(theme.text_muted),
                    );
                } else {
                    let response = ui.add(
                        egui::Label::new(
                            RichText::new(key)
                                .font(small_mono_font_id(ui))
                                .color(theme.text_primary),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if response.clicked() {
                        picked = Some((key.clone(), value.clone(), *layer == "local file"));
                    }
                }
                ui.label(RichText::new(value).font(small_mono_font_id(ui)));
                ui.label(muted_caption(
                    if read_only_key {
                        "schema (read-only)"
                    } else {
                        *layer
                    },
                    theme,
                ));
                ui.end_row();
            }
        });
    if rows.is_empty() {
        ui.label(muted_caption("No settings yet.", theme));
    }
    if let Some((key, value, local)) = picked {
        let draft = &mut ui_state.workspace_ui.draft;
        draft.key = key;
        draft.value = value;
        draft.local = local;
    }

    ui.add_space(8.0);
    let mut save: Option<bool> = None;
    let mut remove = false;
    let draft = &mut ui_state.workspace_ui.draft;
    Form::new("workspace_setting_form").show(ui, |form| {
        let key = form.text("Setting", &mut draft.key);
        layout.register_rect("workspace.setting.key", key.rect);
        let value = form.text("Value", &mut draft.value);
        layout.register_rect("workspace.setting.value", value.rect);
        form.row("Save to", |ui| {
            let local = ui.checkbox(&mut draft.local, "local file (this computer only)");
            layout.register_rect("workspace.setting.local", local.rect);
        });
    });
    ui.horizontal_wrapped(|ui| {
        let enabled = !draft.key.trim().is_empty();
        let save_button = ui
            .add_enabled_ui(enabled, |ui| {
                UiButton::new()
                    .label("Save Setting")
                    .variant(ButtonVariant::Primary)
                    .show(ui, theme)
            })
            .inner;
        layout.register_rect("workspace.setting.save", save_button.rect);
        if save_button.clicked() {
            save = Some(draft.local);
        }
        let remove_button = ui
            .add_enabled_ui(enabled, |ui| {
                UiButton::new()
                    .label("Remove")
                    .variant(ButtonVariant::Danger)
                    .show(ui, theme)
            })
            .inner;
        layout.register_rect("workspace.setting.remove", remove_button.rect);
        remove = remove_button.clicked();
    });
    ui.label(muted_caption(
        "Values are read like the file: true, 27, \"text\" or [\"a\", \"b\"]; anything \
         else is kept as text. Example settings: pdk.corner, sim.temperature, tools.ngspice.",
        theme,
    ));
    let draft = ui_state.workspace_ui.draft.clone();
    if let Some(local) = save {
        ui_state.request_save_workspace_setting(&draft.key, Some(&draft.value), local);
    } else if remove {
        ui_state.request_save_workspace_setting(&draft.key, None, draft.local);
    }
}

fn show_structured_sections(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(ws) = ui_state.session.workspace().cloned() else {
        return;
    };
    let root = ws.root.clone();
    let web = ui_state.env_status.runtime == HostRuntimeKind::WebWasm;
    let readonly = ui_state.files_readonly(&root);
    let cfg = &ws.merged;

    // 1. General & PDK
    ui.label(section_heading("Project & PDK", theme));
    let mut name_draft = ui
        .data(|d| d.get_temp::<String>(ui.id().with(("ws_name_draft", &root))))
        .unwrap_or_else(|| cfg.project.name.clone().unwrap_or_else(|| ws.name()));
    let mut pdk_name_draft = ui
        .data(|d| d.get_temp::<String>(ui.id().with(("ws_pdk_name_draft", &root))))
        .unwrap_or_else(|| cfg.pdk.name.clone().unwrap_or_default());
    let mut pdk_root_draft = ui
        .data(|d| d.get_temp::<String>(ui.id().with(("ws_pdk_root_draft", &root))))
        .unwrap_or_else(|| cfg.pdk.root.clone().unwrap_or_default());
    let current_corner = cfg.pdk.corner.clone().unwrap_or_default();
    let mut corner_pick = current_corner.clone();

    let mut save_calls: Vec<(String, Option<String>, bool)> = Vec::new();

    Form::new("workspace_structured_form").show(ui, |form| {
        let narrow = crate::shell::phone::is_phone(form.ui().ctx());
        let field_max = if narrow { 150.0 } else { 220.0 };
        form.row("Project Name", |ui| {
            let w = (ui.available_width() - 60.0).clamp(100.0, field_max);
            ui.add(
                egui::TextEdit::singleline(&mut name_draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .desired_width(w),
            )
            .accept_set_value(ui, &mut name_draft);
            let save_name = ui
                .add_enabled_ui(!readonly, |ui| {
                    UiButton::new().label("Save").show(ui, theme)
                })
                .inner;
            layout.register_rect("workspace.structured.name.save", save_name.rect);
            if save_name.clicked() {
                let val = name_draft.trim();
                save_calls.push((
                    "project.name".to_owned(),
                    (!val.is_empty()).then(|| val.to_owned()),
                    false,
                ));
            }
        });

        form.row("PDK Name", |ui| {
            let w = (ui.available_width() - 60.0).clamp(100.0, field_max);
            ui.add(
                egui::TextEdit::singleline(&mut pdk_name_draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("e.g. sky130A, gf180mcuD")
                    .desired_width(w),
            )
            .accept_set_value(ui, &mut pdk_name_draft);
            let save_pdk = ui
                .add_enabled_ui(!readonly, |ui| {
                    UiButton::new().label("Save").show(ui, theme)
                })
                .inner;
            layout.register_rect("workspace.structured.pdk_name.save", save_pdk.rect);
            if save_pdk.clicked() {
                let val = pdk_name_draft.trim();
                save_calls.push((
                    "pdk.name".to_owned(),
                    (!val.is_empty()).then(|| val.to_owned()),
                    false,
                ));
            }
        });

        form.row("PDK Folder", |ui| {
            ui.horizontal_wrapped(|ui| {
                let w = (ui.available_width() - if narrow { 16.0 } else { 130.0 })
                    .clamp(100.0, field_max);
                ui.add(
                    egui::TextEdit::singleline(&mut pdk_root_draft)
                        .margin(crate::style::INPUT_MARGIN)
                        .hint_text("Local PDK path (saved locally)")
                        .desired_width(w),
                )
                .accept_set_value(ui, &mut pdk_root_draft);
                let browse = ui
                    .add_enabled_ui(!web, |ui| {
                        UiButton::new().label("Browse...").show(ui, theme)
                    })
                    .inner;
                layout.register_rect("workspace.structured.pdk_root.browse", browse.rect);
                if browse.clicked() {
                    ui_state.platform_requests.push(
                        PlatformRequest::BrowseWorkspaceFolderSetting {
                            root: root.clone(),
                            key: "pdk.root".to_owned(),
                            local: true,
                        },
                    );
                }
                let save_root = ui
                    .add_enabled_ui(!readonly, |ui| {
                        UiButton::new().label("Save").show(ui, theme)
                    })
                    .inner;
                layout.register_rect("workspace.structured.pdk_root.save", save_root.rect);
                if save_root.clicked() {
                    let val = pdk_root_draft.trim();
                    save_calls.push((
                        "pdk.root".to_owned(),
                        (!val.is_empty()).then(|| val.to_owned()),
                        true,
                    ));
                }
            });
        });

        if !cfg.corners.is_empty() || !current_corner.is_empty() {
            form.row("Default Corner", |ui| {
                let mut select = Select::new("workspace_structured_corner", &mut corner_pick)
                    .option(String::new(), "None")
                    .width(160.0);
                for corner_name in cfg.corners.keys() {
                    select = select.option(corner_name.clone(), corner_name.clone());
                }
                let resp = select.show(ui);
                layout.register_rect("workspace.structured.corner", resp.response.rect);
                if resp.changed && !readonly {
                    save_calls.push((
                        "pdk.corner".to_owned(),
                        (!corner_pick.is_empty()).then(|| corner_pick.clone()),
                        false,
                    ));
                }
            });
        }
    });

    ui.data_mut(|d| {
        d.insert_temp(ui.id().with(("ws_name_draft", &root)), name_draft);
        d.insert_temp(ui.id().with(("ws_pdk_name_draft", &root)), pdk_name_draft);
        d.insert_temp(ui.id().with(("ws_pdk_root_draft", &root)), pdk_root_draft);
    });

    // 2. Library Search Paths
    ui.add_space(10.0);
    ui.label(section_heading("Library Search Paths", theme));
    ui.label(muted_caption(
        "Folders searched for symbols and subcircuits (relative to the workspace, e.g. designs).",
        theme,
    ));
    let mut paths = cfg.libraries.search_paths.clone();
    let mut remove_idx: Option<usize> = None;
    for (idx, path) in paths.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(path)
                    .font(small_mono_font_id(ui))
                    .color(theme.text_primary),
            );
            if !readonly {
                let rem = UiButton::new().label("Remove").show(ui, theme);
                layout.register_rect(format!("workspace.structured.lib.remove.{idx}"), rem.rect);
                if rem.clicked() {
                    remove_idx = Some(idx);
                }
            }
        });
    }
    if paths.is_empty() {
        ui.label(muted_caption("No library search paths configured.", theme));
    }
    if let Some(idx) = remove_idx {
        paths.remove(idx);
        if let Ok(json_val) = serde_json::to_string(&paths) {
            save_calls.push((
                "libraries.search_paths".to_owned(),
                (!paths.is_empty()).then_some(json_val),
                false,
            ));
        }
    }
    if !readonly {
        ui.horizontal_wrapped(|ui| {
            let w = ui.available_width().clamp(120.0, 220.0);
            ui.add(
                egui::TextEdit::singleline(&mut ui_state.workspace_ui.lib_path_draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("e.g. designs or blocks/sym")
                    .desired_width(w),
            )
            .accept_set_value(ui, &mut ui_state.workspace_ui.lib_path_draft);
            let add_btn = UiButton::new().label("Add Path").show(ui, theme);
            layout.register_rect("workspace.structured.lib.add", add_btn.rect);
            if add_btn.clicked() {
                let candidate = ui_state.workspace_ui.lib_path_draft.trim().to_owned();
                if !candidate.is_empty() && !paths.contains(&candidate) {
                    paths.push(candidate);
                    ui_state.workspace_ui.lib_path_draft.clear();
                    if let Ok(json_val) = serde_json::to_string(&paths) {
                        save_calls.push((
                            "libraries.search_paths".to_owned(),
                            Some(json_val),
                            false,
                        ));
                    }
                }
            }
            if web {
                return;
            }
            let browse_lib = UiButton::new().label("Browse Folder...").show(ui, theme);
            layout.register_rect("workspace.structured.lib.browse", browse_lib.rect);
            if browse_lib.clicked() {
                ui_state
                    .platform_requests
                    .push(PlatformRequest::BrowseWorkspaceFolderSetting {
                        root: root.clone(),
                        key: "libraries.search_paths".to_owned(),
                        local: false,
                    });
            }
        });
    }

    // 3. Testbenches summary
    if !cfg.testbenches.is_empty() {
        ui.add_space(10.0);
        ui.label(section_heading("Testbenches", theme));
        let mut open_tb: Option<String> = None;
        for (name, tb) in &cfg.testbenches {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(name)
                        .font(small_mono_font_id(ui))
                        .color(theme.text_primary),
                );
                ui.label(muted_caption(&tb.file, theme));
                if let Some(analysis) = &tb.analysis {
                    ui.label(muted_caption(format!("({analysis})"), theme));
                }
                let open = UiButton::new().label("Open").show(ui, theme);
                layout.register_rect(format!("workspace.tb.open.{name}"), open.rect);
                if open.clicked() {
                    open_tb = Some(tb.file.clone());
                }
            });
        }
        if let Some(rel) = open_tb {
            ui_state.request_open_workspace_file(&root, &rel);
        }
    }

    for (key, value, local) in save_calls {
        ui_state.request_save_workspace_setting(&key, value.as_deref(), local);
    }
}

/// A setting's value as the user would type it.
fn value_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
