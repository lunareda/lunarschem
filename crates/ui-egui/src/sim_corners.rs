// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-corner (PVT) Quick-Sim table and sequential asynchronous runner state machine.

use std::collections::VecDeque;
use std::path::Path;

use egui::RichText;
use ferroschem_sim::{CornerSpec, MAX_CORNERS, PrepareDiagnostic, default_pvt_corners};
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::tabs::PlatformRequest;
use crate::theme::UiTheme;
use crate::types::{ShellLayoutSnapshot, SimRunStatus};

/// One queued corner simulation deck awaiting asynchronous host execution.
#[derive(Debug, Clone)]
pub(crate) struct PendingCornerRun {
    pub(crate) corner: String,
    pub(crate) deck: String,
    pub(crate) timeout_ms: u64,
    pub(crate) working_dir: Option<String>,
    pub(crate) spiceinit: Option<String>,
    pub(crate) spiceinit_wasm: Option<String>,
}

/// Active corner run metadata paired with `SimUiState::active_run_id`.
#[derive(Debug, Clone)]
pub(crate) struct ActiveCornerRun {
    pub(crate) corner: String,
    pub(crate) append: bool,
    pub(crate) index_1based: usize,
    pub(crate) total: usize,
}

impl FerroSchemUi {
    /// Prepare and launch a sequential multi-corner simulation across all enabled
    /// corners in `self.sim_ui.corners`.
    pub fn trigger_run_corners(&mut self) {
        if self.session.document.as_schematic().is_none() {
            self.last_command_error =
                Some("Simulation is only available on schematic documents.".to_owned());
            return;
        }
        if let Err(err) = self.apply_sim_config_drafts() {
            self.sim_ui.status = SimRunStatus::Failed {
                message: err.clone(),
            };
            self.last_command_error = Some(err);
            return;
        }

        if let Err(err) = self.session.execute(
            "sim.corners.set",
            &json!({ "corners": self.sim_ui.corners }),
        ) {
            let msg = err.to_string();
            self.sim_ui.status = SimRunStatus::Failed {
                message: msg.clone(),
            };
            self.last_command_error = Some(msg);
            return;
        }

        let prepared = match self.session.execute("sim.corners.prepare", &Value::Null) {
            Ok(v) => v,
            Err(err) => {
                let msg = err.to_string();
                self.sim_ui.status = SimRunStatus::Failed {
                    message: msg.clone(),
                };
                self.last_command_error = Some(msg);
                return;
            }
        };

        if let Some(diags_val) = prepared.get("diagnostics")
            && let Ok(diags) = serde_json::from_value::<Vec<PrepareDiagnostic>>(diags_val.clone())
        {
            self.sim_ui.last_diagnostics = diags;
        } else {
            self.sim_ui.last_diagnostics.clear();
        }

        let working_dir = self
            .source_path
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .and_then(|d| {
                let s = d.to_string_lossy();
                (!s.is_empty()).then(|| s.into_owned())
            });

        let mut queue = VecDeque::new();
        if let Some(items) = prepared.get("corners").and_then(Value::as_array) {
            for item in items {
                let corner = item
                    .get("corner")
                    .and_then(Value::as_str)
                    .unwrap_or("corner")
                    .to_owned();
                let deck = item
                    .get("deck")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let timeout_ms = item
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(30_000);
                let spiceinit = item
                    .get("spiceinit")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let spiceinit_wasm = item
                    .get("spiceinit_wasm")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                queue.push_back(PendingCornerRun {
                    corner,
                    deck,
                    timeout_ms,
                    working_dir: working_dir.clone(),
                    spiceinit,
                    spiceinit_wasm,
                });
            }
        }

        let total = queue.len();
        let Some(first) = queue.pop_front() else {
            let msg = "No enabled corners prepared.".to_owned();
            self.sim_ui.status = SimRunStatus::Failed {
                message: msg.clone(),
            };
            self.last_command_error = Some(msg);
            return;
        };

        self.sim_ui.corner_queue = queue;
        self.dispatch_corner_run(first, false, 1, total);
    }

    pub(crate) fn dispatch_next_corner_run(
        &mut self,
        next_index_1based: usize,
        total: usize,
    ) -> bool {
        let Some(next) = self.sim_ui.corner_queue.pop_front() else {
            return false;
        };
        self.dispatch_corner_run(next, true, next_index_1based, total);
        true
    }

    fn dispatch_corner_run(
        &mut self,
        pending: PendingCornerRun,
        append: bool,
        index_1based: usize,
        total: usize,
    ) {
        let run_id = self.sim_ui.next_run_id;
        self.sim_ui.next_run_id = self.sim_ui.next_run_id.saturating_add(1);
        self.sim_ui.active_run_id = Some(run_id);
        self.sim_ui.last_prepared_deck = Some(pending.deck.clone());
        self.last_command_error = None;
        self.sim_ui.status = SimRunStatus::Running {
            run_id,
            summary: format!("Corner {index_1based}/{total} ({})", pending.corner),
        };
        self.sim_ui.active_corner = Some(ActiveCornerRun {
            corner: pending.corner,
            append,
            index_1based,
            total,
        });
        self.platform_requests.push(PlatformRequest::RunSimulation {
            run_id,
            tab_id: self.active_tab_id,
            deck: pending.deck,
            timeout_ms: pending.timeout_ms,
            working_dir: pending.working_dir,
            spiceinit: pending.spiceinit,
            spiceinit_wasm: pending.spiceinit_wasm,
        });
        if self.auto_fit_on_sim && !append {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }
}

/// Render the collapsible Corners (PVT) configuration table inside Quick-Sim.
pub(crate) fn show_corners_section(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.separator();
    let corner_count = ui_state.sim_ui.corners.len();
    let header_label = if corner_count == 0 {
        "Corners (PVT)".to_owned()
    } else {
        format!("Corners ({corner_count})")
    };
    let toggle_resp = ui.selectable_label(ui_state.sim_ui.show_corners_section, header_label);
    if toggle_resp.clicked() {
        ui_state.sim_ui.show_corners_section = !ui_state.sim_ui.show_corners_section;
    }
    layout.register("sim.corners.toggle");

    if !ui_state.sim_ui.show_corners_section {
        return;
    }

    let is_running = matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. });
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("Preset: tt/ff/ss").clicked() {
            ui_state.sim_ui.corners = default_pvt_corners();
            let _ = ui_state
                .session
                .execute("sim.corners.set", &json!({ "preset": "pvt" }));
        }
        layout.register("sim.corners.preset_pvt");

        let can_add = ui_state.sim_ui.corners.len() < MAX_CORNERS;
        if ui
            .add_enabled(can_add, egui::Button::new("+ Add").small())
            .clicked()
        {
            let mut idx = ui_state.sim_ui.corners.len() + 1;
            let name = loop {
                let cand = format!("c{idx}");
                if !ui_state
                    .sim_ui
                    .corners
                    .iter()
                    .any(|c| c.name.eq_ignore_ascii_case(&cand))
                {
                    break cand;
                }
                idx = idx.saturating_add(1);
            };
            ui_state.sim_ui.corners.push(CornerSpec::new(name));
        }
        layout.register("sim.corners.add");

        let has_enabled = ui_state.sim_ui.corners.iter().any(|c| c.enabled);
        if ui
            .add_enabled(
                !is_running && has_enabled,
                egui::Button::new("Run Corners").small(),
            )
            .clicked()
        {
            ui_state.trigger_run_corners();
        }
        layout.register("sim.corners.run");
    });

    if ui_state.sim_ui.corners.is_empty() {
        ui.label(
            RichText::new("Click `Preset: tt/ff/ss` or `+ Add` to configure PVT corners.")
                .small()
                .color(theme.text_muted),
        );
        return;
    }

    let mut remove_idx: Option<usize> = None;
    egui::Grid::new("sim_corners_table")
        .num_columns(5)
        .spacing([4.0, 4.0])
        .show(ui, |ui| {
            ui.label(RichText::new("On").small().color(theme.text_muted));
            ui.label(RichText::new("Name").small().color(theme.text_muted));
            ui.label(RichText::new("Temp °C").small().color(theme.text_muted));
            ui.label(RichText::new(".lib sec").small().color(theme.text_muted));
            ui.label("");
            ui.end_row();

            for (idx, corner) in ui_state.sim_ui.corners.iter_mut().enumerate() {
                ui.checkbox(&mut corner.enabled, "");
                ui.add(egui::TextEdit::singleline(&mut corner.name).desired_width(52.0));

                ui.horizontal(|ui| {
                    if let Some(temp) = &mut corner.temp_c {
                        ui.add(
                            egui::DragValue::new(temp)
                                .speed(1.0)
                                .range(-273.0..=1000.0)
                                .suffix("°C"),
                        );
                        if ui.small_button("×").on_hover_text("Clear .temp").clicked() {
                            corner.temp_c = None;
                        }
                    } else if ui.small_button("+Temp").clicked() {
                        corner.temp_c = Some(27.0);
                    }
                });

                let mut lib_buf = corner.lib_section.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut lib_buf)
                            .hint_text("tt/ff/ss")
                            .desired_width(58.0),
                    )
                    .changed()
                {
                    corner.lib_section = (!lib_buf.trim().is_empty()).then_some(lib_buf);
                }

                if ui
                    .small_button("×")
                    .on_hover_text("Remove corner")
                    .clicked()
                {
                    remove_idx = Some(idx);
                }
                ui.end_row();
            }
        });

    if let Some(idx) = remove_idx
        && idx < ui_state.sim_ui.corners.len()
    {
        ui_state.sim_ui.corners.remove(idx);
    }
}

pub(crate) fn corner_stem_from_filename(file_name: &str) -> String {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("overlay");
    stem.to_owned()
}
