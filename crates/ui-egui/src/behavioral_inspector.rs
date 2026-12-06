// SPDX-License-Identifier: GPL-3.0-or-later
//! Context Inspector section for Tier 1 Behavioral (`B`-source) blocks:
//! live equation validation, preset switcher, net probe helpers, and
//! parameterized multi-pin equation summaries.

use egui::{Color32, ComboBox, RichText};
use ferroschem_sim::{
    BehavioralKind, BehavioralSeverity, behavioral_presets, format_behavioral_summary,
    validate_bsource_expr,
};
use serde_json::json;

use crate::app::{FerroSchemUi, ShellLayoutSnapshot};
use crate::theme::UiTheme;

const MAX_NET_CHIPS: usize = 8;

/// Return `true` when the inspected instance represents a Tier 1 behavioral block.
#[must_use]
pub(crate) fn is_behavioral_instance(symbol: &str, props: &[(String, String)]) -> bool {
    let lower = symbol.to_ascii_lowercase();
    lower.contains("bsource")
        || lower.contains("comparator_ideal")
        || props.iter().any(|(k, _)| k == "func")
            && props
                .iter()
                .any(|(k, v)| k == "type" && (v == "behavioral" || v == "source"))
}

/// Render the Behavioral Block inspector card when `is_behavioral_instance` is `true`.
pub(crate) fn show_behavioral_inspector_section(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    instance_idx: usize,
    symbol: &str,
    prop_pairs: &[(String, String)],
) {
    if !is_behavioral_instance(symbol, prop_pairs) {
        return;
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Behavioral Block")
                .strong()
                .color(theme.accent),
        );
        ui.label(
            RichText::new("Tier 1 (Desktop + Web)")
                .small()
                .color(theme.text_muted),
        );
    });
    layout.register("inspector.behavioral.card");

    let lower = symbol.to_ascii_lowercase();
    let is_equation_bsource = lower.ends_with("bsource.sym")
        || lower.ends_with("bsource.fsym")
        || prop_pairs.iter().any(|(k, _)| k == "func");

    if is_equation_bsource {
        let current_func = ui_state
            .inspector_prop_drafts
            .get("func")
            .cloned()
            .or_else(|| {
                prop_pairs
                    .iter()
                    .find(|(k, _)| k == "func")
                    .map(|(_, v)| v.clone())
            })
            .unwrap_or_default();

        let validation = validate_bsource_expr(&current_func);
        let status_color = if validation.valid {
            if theme.is_dark {
                Color32::from_rgb(0x4a, 0xd2, 0x7b)
            } else {
                Color32::from_rgb(0x1b, 0x7f, 0x3b)
            }
        } else {
            theme.danger
        };
        let status_text = if validation.valid {
            match validation.kind {
                Some(BehavioralKind::Voltage) => "Valid V-source",
                Some(BehavioralKind::Current) => "Valid I-source",
                None => "Valid B-source",
            }
        } else {
            "Invalid equation"
        };

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(status_text)
                    .small()
                    .strong()
                    .color(status_color),
            );
            ui.label(
                RichText::new(format_behavioral_summary(&validation))
                    .small()
                    .color(theme.text_muted),
            );
        });
        layout.register("inspector.behavioral.status");

        for diag in validation.diagnostics.iter().take(3) {
            let color = match diag.severity {
                BehavioralSeverity::Error => theme.danger,
                BehavioralSeverity::Warning => theme.text_muted,
            };
            ui.label(RichText::new(&diag.message).small().color(color));
        }

        let mut selected_preset_func: Option<String> = None;
        let active_preset_label = behavioral_presets()
            .iter()
            .find(|p| p.func == current_func.trim())
            .map_or("Custom equation", |p| p.label);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Preset:").small());
            ComboBox::from_id_salt(("behavioral_preset", instance_idx))
                .selected_text(active_preset_label)
                .width(150.0)
                .show_ui(ui, |ui| {
                    for preset in behavioral_presets() {
                        let is_selected = preset.func == current_func.trim();
                        if ui
                            .selectable_label(
                                is_selected,
                                format!("{} ({})", preset.label, preset.category),
                            )
                            .on_hover_text(preset.description)
                            .clicked()
                        {
                            selected_preset_func = Some(preset.func.to_owned());
                        }
                    }
                });
        });
        layout.register("inspector.behavioral.preset");

        let mut net_names: Vec<String> = Vec::new();
        if let Some(conn) = ui_state.connectivity.as_ref() {
            for net in &conn.nets {
                if !net.is_unnamed && !net.name.is_empty() && !net_names.contains(&net.name) {
                    net_names.push(net.name.clone());
                    if net_names.len() >= MAX_NET_CHIPS {
                        break;
                    }
                }
            }
        }

        let mut chip_append: Option<String> = None;
        if !net_names.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Probes:").small().color(theme.text_muted));
                for net_name in &net_names {
                    let probe = format!("V({net_name})");
                    if ui.small_button(&probe).clicked() {
                        let next_expr = if current_func.trim().is_empty() {
                            format!("V={probe}")
                        } else {
                            format!("{} + {probe}", current_func.trim_end())
                        };
                        chip_append = Some(next_expr);
                    }
                }
            });
            layout.register("inspector.behavioral.probes");
        }

        if let Some(next_func) = selected_preset_func.or(chip_append) {
            let target = json!({ "kind": "instance", "index": instance_idx });
            if ui_state.set_property(target, "func", &next_func).is_ok() {
                ui_state
                    .inspector_prop_drafts
                    .insert("func".to_owned(), next_func);
            }
        }
        return;
    }

    // Parameterized multi-pin behavioral blocks (`bsource_diff`, `comparator_ideal`, `bsource_limiter`).
    let lookup = |k: &str, default: &str| -> String {
        ui_state
            .inspector_prop_drafts
            .get(k)
            .cloned()
            .or_else(|| {
                prop_pairs
                    .iter()
                    .find(|(pk, _)| pk == k)
                    .map(|(_, pv)| pv.clone())
            })
            .unwrap_or_else(|| default.to_owned())
    };
    let preview = if lower.contains("bsource_diff") {
        format!("V = ({}) * V(inp, inm)", lookup("gain", "100"))
    } else if lower.contains("comparator_ideal") {
        format!(
            "V = {}..{} @ gain={}",
            lookup("vlow", "0"),
            lookup("vhigh", "3.3"),
            lookup("gain", "1000")
        )
    } else {
        format!(
            "V = {} + {} * tanh({} * V(in, ref))",
            lookup("vcm", "1.65"),
            lookup("vswing", "1.65"),
            lookup("gain", "10")
        )
    };
    ui.label(RichText::new(preview).small().color(theme.text_muted));
    layout.register("inspector.behavioral.status");
}
