// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-label visibility controls in the Inspector for placed schematic instances (issue #12).

use egui::Ui;
use lunarschem_render::InstanceLabelInfo;

use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::section::Section;
use crate::style::theme::UiTheme;
use crate::style::typography::muted_caption;

/// Render a foldable `Labels` section listing every expandable symbol text on `inst_idx`,
/// letting the user toggle individual parameters/annotations without mutating properties.
pub(crate) fn show_instance_labels_section(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    inst_idx: usize,
    labels: &[InstanceLabelInfo],
    all_texts_hidden: bool,
) {
    if labels.is_empty() {
        return;
    }

    let hidden_count = labels.iter().filter(|l| l.hidden).count();
    let visible_count = labels.len().saturating_sub(hidden_count);
    let param_indices: Vec<usize> = labels
        .iter()
        .filter(|l| l.is_param)
        .map(|l| l.text_idx)
        .collect();
    let any_param_visible = labels.iter().any(|l| l.is_param && !l.hidden);

    let state_id = ui.id().with(("inspector_labels_open", inst_idx));
    let mut open = ui
        .data(|d| d.get_temp::<bool>(state_id))
        .unwrap_or(hidden_count > 0 || labels.len() <= 6);

    let mut toggle_one: Option<(usize, bool)> = None;
    let mut show_all = false;
    let mut hide_params = false;

    ui.separator();
    Section::new("Visible Labels", &mut open)
        .count(visible_count)
        .show(
            ui,
            theme,
            |_| {},
            |ui| {
                if hidden_count > 0 || (!param_indices.is_empty() && any_param_visible) {
                    ui.horizontal_wrapped(|ui| {
                        if !param_indices.is_empty()
                            && any_param_visible
                            && ui.small_button("Hide Params").clicked()
                        {
                            hide_params = true;
                        }
                        if hidden_count > 0 && ui.small_button("Show All").clicked() {
                            show_all = true;
                        }
                    });
                }
                if all_texts_hidden {
                    ui.add(
                        egui::Label::new(muted_caption(
                            "All texts are currently hidden by hide_texts=true.",
                            theme,
                        ))
                        .wrap(),
                    );
                }
                for entry in labels {
                    let mut checked = !entry.hidden;
                    let display = compact_label(&entry.content, 34);
                    let resp = ui
                        .checkbox(&mut checked, display)
                        .on_hover_text(format!("{}\n({})", entry.content, entry.template));
                    layout.register_rect(
                        format!("inspector.label.toggle.{}", entry.text_idx),
                        resp.rect,
                    );
                    if resp.changed() {
                        toggle_one = Some((entry.text_idx, checked));
                    }
                }
            },
        );

    ui.data_mut(|d| d.insert_temp(state_id, open));

    if show_all {
        ui_state.show_all_instance_labels(inst_idx);
    } else if hide_params {
        ui_state.set_instance_label_visibility(inst_idx, &param_indices, false);
    } else if let Some((text_idx, visible)) = toggle_one {
        ui_state.set_instance_label_visibility(inst_idx, &[text_idx], visible);
    }
}

fn compact_label(text: &str, max_chars: usize) -> String {
    let single_line = text.replace(['\n', '\r'], " ");
    let mut chars = single_line.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}
