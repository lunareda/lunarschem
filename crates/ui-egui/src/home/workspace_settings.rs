// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspace settings view: every setting in effect, the file it came from, and a
//! small editor that saves one setting into the workspace file or the local file.

use egui::RichText;

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::form::Form;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading, small_mono_font_id};

/// The settings table and its editor.
pub(crate) fn show_settings(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    filter: &str,
) {
    ui.label(section_heading("Settings", theme));
    ui.label(muted_caption(
        "Click a setting to change it. The local file is for this computer only and is \
         not shared; API keys never go in either file.",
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
                ui.label(RichText::new(value).font(small_mono_font_id(ui)));
                ui.label(muted_caption(*layer, theme));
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

/// A setting's value as the user would type it.
fn value_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
