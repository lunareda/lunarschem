// SPDX-License-Identifier: GPL-3.0-or-later
//! Quick-Sim configuration & log drawer, async simulation request/delivery
//! helpers, click-net probing, and DC operating-point canvas badge synthesis.

use std::collections::{BTreeMap, VecDeque};
use std::io::BufRead;
use std::path::Path;

use egui::{Align, Area, Id, Layout, Order, Pos2, Rect, RichText};
use ferroschem_core::Point;
use ferroschem_engine::base64;
use ferroschem_sim::{AcSweepKind, AnalysisMode, CornerSpec, PrepareDiagnostic, RawLoadOptions};
use ferroschem_waveform::{format_si, resolve_trace_signal};
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::canvas_probe::ProbeRequest;
use crate::icons::{IconId, icon_button, icon_label_button};
use crate::sim_corners::{ActiveCornerRun, PendingCornerRun, corner_stem_from_filename};
use crate::tabs::{PlatformRequest, TabSlot, suggested_netlist_name};
use crate::theme::UiTheme;
use crate::types::{
    NetlistExportFormat, OpBadge, ShellLayoutSnapshot, SimDelivery, SimRunStatus, WaveformViewMode,
};

/// Per-tab Quick-Sim UI state, parameter draft buffers, and cached DC operating point.
#[derive(Debug, Clone)]
pub struct SimUiState {
    pub drawer_open: bool,
    pub status: SimRunStatus,
    pub next_run_id: u64,
    pub active_run_id: Option<u64>,
    pub show_op_badges: bool,
    pub show_unnamed_op_badges: bool,
    pub mode: AnalysisMode,
    pub dc_source: String,
    pub dc_start: String,
    pub dc_stop: String,
    pub dc_step: String,
    pub ac_sweep: AcSweepKind,
    pub ac_points: String,
    pub ac_fstart: String,
    pub ac_fstop: String,
    pub tran_step: String,
    pub tran_stop: String,
    pub tran_start: String,
    pub tran_uic: bool,
    pub custom_directives: String,
    pub save_currents: bool,
    pub timeout_ms: String,
    pub synced_config_rev: Option<u64>,
    pub last_diagnostics: Vec<PrepareDiagnostic>,
    pub pending_probes: Vec<ProbeRequest>,
    pub cached_op_rev: Option<u64>,
    pub cached_op_voltages: BTreeMap<String, f64>,
    pub last_prepared_deck: Option<String>,
    pub show_deck_preview: bool,
    pub show_log_preview: bool,
    pub corners: Vec<CornerSpec>,
    pub show_corners_section: bool,
    pub(crate) corner_queue: VecDeque<PendingCornerRun>,
    pub(crate) active_corner: Option<ActiveCornerRun>,
}

impl Default for SimUiState {
    fn default() -> Self {
        Self {
            drawer_open: false,
            status: SimRunStatus::Idle,
            next_run_id: 1,
            active_run_id: None,
            show_op_badges: true,
            show_unnamed_op_badges: false,
            mode: AnalysisMode::Auto,
            dc_source: "V1".to_owned(),
            dc_start: "0".to_owned(),
            dc_stop: "5".to_owned(),
            dc_step: "0.1".to_owned(),
            ac_sweep: AcSweepKind::Dec,
            ac_points: "20".to_owned(),
            ac_fstart: "1".to_owned(),
            ac_fstop: "10Meg".to_owned(),
            tran_step: "10u".to_owned(),
            tran_stop: "5m".to_owned(),
            tran_start: String::new(),
            tran_uic: false,
            custom_directives: String::new(),
            save_currents: true,
            timeout_ms: "30000".to_owned(),
            synced_config_rev: None,
            last_diagnostics: Vec::new(),
            pending_probes: Vec::new(),
            cached_op_rev: None,
            cached_op_voltages: BTreeMap::new(),
            last_prepared_deck: None,
            show_deck_preview: false,
            show_log_preview: true,
            corners: Vec::new(),
            show_corners_section: false,
            corner_queue: VecDeque::new(),
            active_corner: None,
        }
    }
}

/// Short UI label for [`AnalysisMode`].
#[must_use]
pub const fn analysis_mode_label(mode: AnalysisMode) -> &'static str {
    match mode {
        AnalysisMode::Auto => "Auto",
        AnalysisMode::Op => ".op",
        AnalysisMode::Dc => ".dc",
        AnalysisMode::Ac => ".ac",
        AnalysisMode::Tran => ".tran",
        AnalysisMode::Custom => "Custom",
    }
}

/// All [`AnalysisMode`] variants in UI selector order.
pub const ALL_ANALYSIS_MODES: [AnalysisMode; 6] = [
    AnalysisMode::Auto,
    AnalysisMode::Op,
    AnalysisMode::Dc,
    AnalysisMode::Ac,
    AnalysisMode::Tran,
    AnalysisMode::Custom,
];

impl FerroSchemUi {
    /// Synchronize Quick-Sim draft fields from `self.session.sim_config()` when revision changes.
    pub fn sync_sim_drafts_from_session(&mut self) {
        let rev = self.session.revision();
        if self.sim_ui.synced_config_rev == Some(rev) {
            return;
        }
        let cfg = self.session.sim_config().clone();
        self.sim_ui.mode = cfg.mode;
        if let Some(dc) = cfg.dc {
            self.sim_ui.dc_source = dc.source;
            self.sim_ui.dc_start = dc.start;
            self.sim_ui.dc_stop = dc.stop;
            self.sim_ui.dc_step = dc.step;
        }
        if let Some(ac) = cfg.ac {
            self.sim_ui.ac_sweep = ac.sweep;
            self.sim_ui.ac_points = ac.points.to_string();
            self.sim_ui.ac_fstart = ac.f_start;
            self.sim_ui.ac_fstop = ac.f_stop;
        }
        if let Some(tran) = cfg.tran {
            self.sim_ui.tran_step = tran.step;
            self.sim_ui.tran_stop = tran.stop;
            self.sim_ui.tran_start = tran.start.unwrap_or_default();
            self.sim_ui.tran_uic = tran.uic;
        }
        if let Some(custom) = cfg.custom_directives {
            self.sim_ui.custom_directives = custom;
        }
        self.sim_ui.save_currents = cfg.save_currents;
        if let Some(t) = cfg.timeout_ms {
            self.sim_ui.timeout_ms = t.to_string();
        }
        if !self.session.sim_corners().is_empty() {
            self.sim_ui.corners = self.session.sim_corners().to_vec();
        }
        self.sim_ui.synced_config_rev = Some(self.session.revision());
    }

    /// Push the Quick-Sim draft parameters into `Session::execute("sim.config.set", ...)`.
    pub fn apply_sim_config_drafts(&mut self) -> Result<(), String> {
        let mode_str = match self.sim_ui.mode {
            AnalysisMode::Auto => "auto",
            AnalysisMode::Op => "op",
            AnalysisMode::Dc => "dc",
            AnalysisMode::Ac => "ac",
            AnalysisMode::Tran => "tran",
            AnalysisMode::Custom => "custom",
        };
        let timeout_ms: Option<u64> = self.sim_ui.timeout_ms.trim().parse::<u64>().ok();

        let mut payload = json!({
            "mode": mode_str,
            "save_currents": self.sim_ui.save_currents,
        });
        if let Some(t) = timeout_ms
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert("timeout_ms".to_owned(), json!(t));
        }
        if let Some(obj) = payload.as_object_mut() {
            match self.sim_ui.mode {
                AnalysisMode::Auto | AnalysisMode::Op => {}
                AnalysisMode::Dc => {
                    obj.insert(
                        "dc".to_owned(),
                        json!({
                            "source": self.sim_ui.dc_source.trim(),
                            "start": self.sim_ui.dc_start.trim(),
                            "stop": self.sim_ui.dc_stop.trim(),
                            "step": self.sim_ui.dc_step.trim(),
                        }),
                    );
                }
                AnalysisMode::Ac => {
                    let ac_points: u32 =
                        self.sim_ui.ac_points.trim().parse::<u32>().map_err(|_| {
                            "AC points/decade must be a positive integer".to_owned()
                        })?;
                    obj.insert(
                        "ac".to_owned(),
                        json!({
                            "sweep": self.sim_ui.ac_sweep.as_spice_keyword(),
                            "points": ac_points,
                            "f_start": self.sim_ui.ac_fstart.trim(),
                            "f_stop": self.sim_ui.ac_fstop.trim(),
                        }),
                    );
                }
                AnalysisMode::Tran => {
                    let start = self.sim_ui.tran_start.trim();
                    obj.insert(
                        "tran".to_owned(),
                        json!({
                            "step": self.sim_ui.tran_step.trim(),
                            "stop": self.sim_ui.tran_stop.trim(),
                            "start": if start.is_empty() { Value::Null } else { Value::String(start.to_owned()) },
                            "uic": self.sim_ui.tran_uic,
                        }),
                    );
                }
                AnalysisMode::Custom => {
                    obj.insert(
                        "custom_directives".to_owned(),
                        json!(self.sim_ui.custom_directives),
                    );
                }
            }
        }

        self.session
            .execute("sim.config.set", &payload)
            .map_err(|e| e.to_string())?;
        if !self.session.sim_corners().is_empty() {
            self.sim_ui.corners = self.session.sim_corners().to_vec();
        }
        self.sim_ui.synced_config_rev = Some(self.session.revision());
        Ok(())
    }

    /// Prepare the batch SPICE deck via `sim.prepare` and enqueue [`PlatformRequest::RunSimulation`].
    pub fn trigger_run_sim(&mut self) {
        self.sim_ui.corner_queue.clear();
        self.sim_ui.active_corner = None;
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

        let prepared = match self.session.execute("sim.prepare", &Value::Null) {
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

        let deck = prepared
            .get("deck")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let summary = prepared
            .get("analysis_summary")
            .and_then(Value::as_str)
            .unwrap_or("batch")
            .to_owned();
        let timeout_ms = prepared
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(30_000);
        if let Some(diags_val) = prepared.get("diagnostics")
            && let Ok(diags) = serde_json::from_value::<Vec<PrepareDiagnostic>>(diags_val.clone())
        {
            self.sim_ui.last_diagnostics = diags;
        } else {
            self.sim_ui.last_diagnostics.clear();
        }

        let run_id = self.sim_ui.next_run_id;
        self.sim_ui.next_run_id = self.sim_ui.next_run_id.saturating_add(1);
        self.sim_ui.active_run_id = Some(run_id);
        self.sim_ui.last_prepared_deck = Some(deck.clone());
        self.last_command_error = None;
        self.sim_ui.status = SimRunStatus::Running {
            run_id,
            summary: summary.clone(),
        };

        let spiceinit = prepared
            .get("spiceinit")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let spiceinit_wasm = prepared
            .get("spiceinit_wasm")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        let working_dir = self
            .source_path
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .and_then(|d| {
                let s = d.to_string_lossy();
                (!s.is_empty()).then(|| s.into_owned())
            });

        self.platform_requests.push(PlatformRequest::RunSimulation {
            run_id,
            tab_id: self.active_tab_id,
            deck,
            timeout_ms,
            working_dir,
            spiceinit,
            spiceinit_wasm,
        });
        if self.auto_fit_on_sim {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }

    /// Cancel an in-flight simulation for the active tab.
    pub fn cancel_running_sim(&mut self) {
        self.sim_ui.corner_queue.clear();
        self.sim_ui.active_corner = None;
        if let Some(run_id) = self.sim_ui.active_run_id.take() {
            self.platform_requests
                .push(PlatformRequest::CancelSimulation { run_id });
            self.sim_ui.status = SimRunStatus::Idle;
        }
    }

    /// Deliver an asynchronous simulation outcome for `(run_id, tab_id)`.
    ///
    /// Stale or cancelled `run_id` results or closed tabs are safely ignored.
    pub fn deliver_sim_result(
        &mut self,
        run_id: u64,
        tab_id: u64,
        outcome: Result<SimDelivery, String>,
    ) {
        if self.active_tab_id == tab_id {
            if self.sim_ui.active_run_id != Some(run_id) {
                return;
            }
            self.sim_ui.active_run_id = None;
            let active_corner = self.sim_ui.active_corner.take();
            match outcome {
                Err(msg) => {
                    self.sim_ui.corner_queue.clear();
                    let full_msg = if let Some(ac) = active_corner {
                        format!("Corner `{}` failed: {msg}", ac.corner)
                    } else {
                        msg
                    };
                    self.sim_ui.status = SimRunStatus::Failed {
                        message: full_msg.clone(),
                    };
                    self.last_command_error = Some(full_msg);
                }
                Ok(delivery) => {
                    let b64 = base64::encode(&delivery.raw_bytes);
                    let mut params = json!({ "raw_base64": b64, "log": delivery.log });
                    if let Some(ac) = &active_corner
                        && let Some(obj) = params.as_object_mut()
                    {
                        obj.insert("append".to_owned(), json!(ac.append));
                        obj.insert("corner".to_owned(), json!(ac.corner));
                    }
                    match self.session.execute("sim.load_raw", &params) {
                        Ok(_) => {
                            self.last_command_error = None;
                            self.sim_ui.cached_op_rev = None;
                            if let Some(ac) = active_corner {
                                let rev = self.session.revision();
                                if let Some(ds) = self.session.sim_dataset().cloned() {
                                    self.waveform_ui.reconcile_dataset(&ds, rev);
                                    if ds.plots.iter().any(|p| p.point_count() > 1)
                                        && self.waveform_ui.mode == WaveformViewMode::Closed
                                    {
                                        self.set_waveform_mode(WaveformViewMode::SplitRight);
                                    }
                                }
                                if self.dispatch_next_corner_run(ac.index_1based + 1, ac.total) {
                                    return;
                                }
                                self.sim_ui.status = SimRunStatus::Completed {
                                    summary: format!("Completed {} corners", ac.total),
                                    duration_ms: delivery.duration_ms,
                                };
                                self.finish_loaded_dataset();
                            } else {
                                let summary = self
                                    .session
                                    .sim_dataset()
                                    .map_or_else(|| "completed".to_owned(), format_dataset_status);
                                self.sim_ui.status = SimRunStatus::Completed {
                                    summary,
                                    duration_ms: delivery.duration_ms,
                                };
                                self.finish_loaded_dataset();
                            }
                        }
                        Err(err) => {
                            self.sim_ui.corner_queue.clear();
                            let msg = format!("failed to parse simulation output: {err}");
                            self.sim_ui.status = SimRunStatus::Failed {
                                message: msg.clone(),
                            };
                            self.last_command_error = Some(msg);
                        }
                    }
                }
            }
            return;
        }

        // Handle delivery into an inactive parked tab.
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot
                && tab.id == tab_id
            {
                if tab.sim_ui.active_run_id != Some(run_id) {
                    return;
                }
                tab.sim_ui.active_run_id = None;
                match outcome {
                    Err(msg) => {
                        tab.sim_ui.status = SimRunStatus::Failed { message: msg };
                    }
                    Ok(delivery) => {
                        let b64 = base64::encode(&delivery.raw_bytes);
                        if tab
                            .session
                            .execute(
                                "sim.load_raw",
                                &json!({ "raw_base64": b64, "log": delivery.log }),
                            )
                            .is_ok()
                        {
                            tab.sim_ui.status = SimRunStatus::Completed {
                                summary: "completed".to_owned(),
                                duration_ms: delivery.duration_ms,
                            };
                            tab.sim_ui.cached_op_rev = None;
                            if let Some(ds) = tab.session.sim_dataset().cloned() {
                                tab.waveform_ui
                                    .reconcile_dataset(&ds, tab.session.revision());
                                if ds.plots.iter().any(|p| p.point_count() > 1)
                                    && tab.waveform_ui.mode == WaveformViewMode::Closed
                                {
                                    tab.waveform_ui.mode = WaveformViewMode::SplitRight;
                                }
                            }
                        }
                    }
                }
                return;
            }
        }
    }

    /// Load external `.raw` file bytes into the active tab and open the Waveform Viewer.
    pub fn deliver_raw_import(&mut self, file_name: &str, bytes: &[u8]) {
        self.deliver_raw_import_with_options(file_name, bytes, false, None);
    }

    /// Load external `.raw` bytes with optional corner overlay (`append`) and explicit label.
    pub fn deliver_raw_import_with_options(
        &mut self,
        file_name: &str,
        bytes: &[u8],
        append: bool,
        corner: Option<String>,
    ) {
        let corner_label = corner.or_else(|| append.then(|| corner_stem_from_filename(file_name)));
        let b64 = base64::encode(bytes);
        let mut params = json!({
            "raw_base64": b64,
            "log": format!("Imported {file_name}"),
            "append": append,
        });
        if let Some(c) = corner_label
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("corner".to_owned(), json!(c));
        }
        match self.session.execute("sim.load_raw", &params) {
            Ok(_) => {
                let pts = self
                    .session
                    .sim_dataset()
                    .and_then(|d| d.plots.last())
                    .map_or(0, |p| p.point_count());
                self.sim_ui.status = SimRunStatus::Completed {
                    summary: if append {
                        format!("Overlaid {file_name} ({pts} pts)")
                    } else {
                        format!("Loaded {file_name} ({pts} pts)")
                    },
                    duration_ms: None,
                };
                self.last_command_error = None;
                self.sim_ui.cached_op_rev = None;
                self.finish_loaded_dataset();
                if self.waveform_ui.mode == WaveformViewMode::Closed {
                    self.set_waveform_mode(WaveformViewMode::SplitRight);
                }
            }
            Err(err) => {
                self.last_command_error = Some(format!("Failed to import `{file_name}`: {err}"));
            }
        }
    }

    /// Stream an external `.raw` waveform file from any bounded [`BufRead`] source
    /// using online min-max envelope decimation when the dataset is large.
    pub fn deliver_raw_stream<R: BufRead>(
        &mut self,
        file_name: &str,
        reader: R,
        append: bool,
        corner: Option<String>,
    ) {
        let mut opts = RawLoadOptions::streaming_default();
        opts.corner_label = corner.or_else(|| append.then(|| corner_stem_from_filename(file_name)));
        match self.session.load_raw_reader(
            reader,
            &opts,
            append,
            Some(format!("Imported {file_name}")),
        ) {
            Ok(_) => {
                let pts = self
                    .session
                    .sim_dataset()
                    .and_then(|d| d.plots.last())
                    .map_or(0, |p| p.point_count());
                self.sim_ui.status = SimRunStatus::Completed {
                    summary: if append {
                        format!("Overlaid {file_name} ({pts} pts)")
                    } else {
                        format!("Streamed {file_name} ({pts} pts)")
                    },
                    duration_ms: None,
                };
                self.last_command_error = None;
                self.sim_ui.cached_op_rev = None;
                self.finish_loaded_dataset();
                if self.waveform_ui.mode == WaveformViewMode::Closed {
                    self.set_waveform_mode(WaveformViewMode::SplitRight);
                }
            }
            Err(err) => {
                self.last_command_error = Some(format!("Failed to stream `{file_name}`: {err}"));
            }
        }
    }

    fn finish_loaded_dataset(&mut self) {
        let Some(ds) = self.session.sim_dataset().cloned() else {
            return;
        };
        let rev = self.session.revision();
        self.waveform_ui.reconcile_dataset(&ds, rev);
        let pending = std::mem::take(&mut self.sim_ui.pending_probes);
        for req in pending {
            self.handle_probe_request(req);
        }
        if ds.plots.iter().any(|p| p.point_count() > 1)
            && self.waveform_ui.mode == WaveformViewMode::Closed
        {
            self.set_waveform_mode(WaveformViewMode::SplitRight);
        }
        if self.auto_fit_on_sim {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }

    /// Enqueue [`PlatformRequest::ImportRawFile`] to replace the current waveform dataset.
    pub fn request_import_raw(&mut self) {
        self.platform_requests
            .push(PlatformRequest::ImportRawFile { append: false });
    }

    /// Enqueue [`PlatformRequest::ImportRawFile`] to overlay a `.raw` file onto existing plots.
    pub fn request_overlay_raw(&mut self) {
        self.platform_requests
            .push(PlatformRequest::ImportRawFile { append: true });
    }

    /// Enqueue [`PlatformRequest::ExportRawFile`] with the current session's raw `.raw` bytes.
    pub fn request_export_raw(&mut self) {
        let Some(bytes) = self.session.sim_last_raw_bytes() else {
            self.last_command_error =
                Some("No raw simulation bytes available to export.".to_owned());
            return;
        };
        let base = suggested_netlist_name(
            self.session.document_name.as_deref(),
            NetlistExportFormat::Spice,
        );
        let stem = base.strip_suffix(".cir").unwrap_or(&base);
        self.platform_requests.push(PlatformRequest::ExportRawFile {
            suggested_name: format!("{stem}.raw"),
            bytes: bytes.to_vec(),
        });
    }

    /// Enqueue [`PlatformRequest::ExportPlotImage`] for SVG/PNG plot export.
    pub fn queue_export_plot_image(&mut self, suggested_name: String, mime: &str, bytes: Vec<u8>) {
        self.platform_requests
            .push(PlatformRequest::ExportPlotImage {
                suggested_name,
                mime: mime.to_owned(),
                bytes,
            });
    }

    /// Execute a multimodal [`ProbeRequest`] (voltage, differential, current, or power).
    pub fn handle_probe_request(&mut self, req: ProbeRequest) {
        match req {
            ProbeRequest::Voltage { net, new_pane } => self.probe_net(&net, new_pane),
            ProbeRequest::Differential {
                net_a,
                net_b,
                new_pane,
            } => {
                self.selected_net = Some(net_a.clone());
                let expr = format!("v({net_a}) - v({net_b})");
                let label = format!("V({net_a}, {net_b})");
                self.probe_expression_request(
                    ProbeRequest::Differential {
                        net_a,
                        net_b,
                        new_pane,
                    },
                    &expr,
                    &label,
                    new_pane,
                    false,
                );
            }
            ProbeRequest::Current {
                expr,
                label,
                new_pane,
            } => {
                self.probe_expression_request(
                    ProbeRequest::Current {
                        expr: expr.clone(),
                        label: label.clone(),
                        new_pane,
                    },
                    &expr,
                    &label,
                    new_pane,
                    true,
                );
            }
            ProbeRequest::Power {
                expr,
                label,
                new_pane,
            } => {
                self.probe_expression_request(
                    ProbeRequest::Power {
                        expr: expr.clone(),
                        label: label.clone(),
                        new_pane,
                    },
                    &expr,
                    &label,
                    new_pane,
                    true,
                );
            }
        }
    }

    fn open_or_notify_probed_waveform(&mut self, display_name: &str) {
        if self.waveform_ui.mode == WaveformViewMode::Closed {
            if self.waveform_ui.prefer_tab_probing {
                self.waveform_ui.unread_probes = self.waveform_ui.unread_probes.saturating_add(1);
                self.waveform_ui.probe_toast =
                    Some((format!("Probed {display_name} in Waveforms tab"), 180));
            } else {
                self.set_waveform_mode(WaveformViewMode::SplitRight);
            }
        }
    }

    fn probe_expression_request(
        &mut self,
        queued_req: ProbeRequest,
        expr: &str,
        label: &str,
        new_pane: bool,
        requires_currents: bool,
    ) {
        let Some(dataset) = self.session.sim_dataset().cloned() else {
            if !self.sim_ui.pending_probes.contains(&queued_req) {
                self.sim_ui.pending_probes.push(queued_req);
            }
            self.last_command_error = Some(format!(
                "Queued probe {label} — run simulation [F5] to display waveform."
            ));
            return;
        };

        let plot_idx = self
            .waveform_ui
            .active_plot_idx
            .min(dataset.plots.len().saturating_sub(1));
        let Some(plot) = dataset.plots.get(plot_idx) else {
            return;
        };

        match resolve_trace_signal(plot, expr) {
            Ok(_) => {
                self.waveform_ui
                    .toggle_trace_with_label(expr, Some(label), new_pane);
                self.open_or_notify_probed_waveform(label);
            }
            Err(err) => {
                self.last_command_error = Some(if requires_currents {
                    format!(
                        "Unable to plot {label} (`{expr}`): {err}. Enable \"Save device currents (.option savecurrents)\" in Setup & Log and re-run [F5]."
                    )
                } else {
                    format!("Unable to plot {label} (`{expr}`): {err}.")
                });
            }
        }
    }

    /// Probe net `net_name` (`V(net)`) in the interactive Waveform Viewer.
    pub fn probe_net(&mut self, net_name: &str, new_pane: bool) {
        self.selected_net = Some(net_name.to_owned());
        let Some(dataset) = self.session.sim_dataset().cloned() else {
            let req = ProbeRequest::Voltage {
                net: net_name.to_owned(),
                new_pane: false,
            };
            if !self.sim_ui.pending_probes.contains(&req) {
                self.sim_ui.pending_probes.push(req);
            }
            self.last_command_error = Some(format!(
                "Queued probe V({net_name}) — run simulation [F5] to display waveform."
            ));
            return;
        };

        let plot_idx = self
            .waveform_ui
            .active_plot_idx
            .min(dataset.plots.len().saturating_sub(1));
        let Some(plot) = dataset.plots.get(plot_idx) else {
            return;
        };
        let v_target = format!("v({net_name})");
        let matched = plot
            .signals
            .iter()
            .find(|s| {
                s.name.eq_ignore_ascii_case(&v_target) || s.name.eq_ignore_ascii_case(net_name)
            })
            .map(|s| s.name.clone());

        if let Some(sig_name) = matched {
            self.waveform_ui.toggle_trace(&sig_name, new_pane);
            self.open_or_notify_probed_waveform(&sig_name);
        } else {
            self.last_command_error = Some(format!(
                "Signal V({net_name}) not found in plot `{}` (saved nodes: {}).",
                plot.plot_name,
                plot.signals.len().saturating_sub(1)
            ));
        }
    }

    /// Compute DC operating-point voltage badges anchored to schematic net positions.
    pub fn compute_op_badges(&mut self) -> Vec<OpBadge> {
        if !self.sim_ui.show_op_badges || self.session.sim_dataset().is_none() {
            return Vec::new();
        }
        let rev = self.session.revision();
        if self.sim_ui.cached_op_rev != Some(rev) {
            self.sim_ui.cached_op_voltages.clear();
            if let Ok(val) = self.session.execute("sim.op.summary", &Value::Null)
                && let Some(nodes) = val.get("node_voltages").and_then(Value::as_array)
            {
                for node in nodes {
                    if let (Some(sig), Some(v)) = (
                        node.get("name").and_then(Value::as_str),
                        node.get("value").and_then(Value::as_f64),
                    ) && v.is_finite()
                    {
                        self.sim_ui
                            .cached_op_voltages
                            .insert(sig.to_ascii_lowercase(), v);
                    }
                }
            }
            self.sim_ui.cached_op_rev = Some(rev);
        }

        let Some(sch) = self.session.document.as_schematic() else {
            return Vec::new();
        };
        let Some(conn) = &self.connectivity else {
            return Vec::new();
        };
        let stale = self.session.is_sim_stale();
        let mut badges = Vec::new();

        for net in &conn.nets {
            if net.is_unnamed && !self.sim_ui.show_unnamed_op_badges {
                continue;
            }
            let lower = net.name.to_ascii_lowercase();
            let v_key = format!("v({lower})");
            let voltage = self
                .sim_ui
                .cached_op_voltages
                .get(&v_key)
                .or_else(|| self.sim_ui.cached_op_voltages.get(&lower))
                .copied()
                .or_else(|| (lower == "0" || lower == "gnd").then_some(0.0));
            let Some(v) = voltage else {
                continue;
            };
            let Some(anchor) = find_net_anchor_point(net.name.as_str(), sch, conn) else {
                continue;
            };
            let formatted = format_si(v, "V", 3);
            let label = if stale {
                format!("~{formatted}")
            } else {
                formatted
            };
            badges.push(OpBadge {
                net: net.name.clone(),
                world_pos: anchor,
                voltage: v,
                label,
                is_unnamed: net.is_unnamed,
                stale,
            });
        }
        badges
    }
}

fn format_dataset_status(dataset: &ferroschem_waveform::WaveformDataset) -> String {
    match dataset.plots.as_slice() {
        [] => "completed".to_owned(),
        [only] => format!("{} ({} pts)", only.plot_name, only.point_count()),
        [first, second] => format!(
            "{} ({} pts), {} ({} pts)",
            first.plot_name,
            first.point_count(),
            second.plot_name,
            second.point_count()
        ),
        [first, rest @ ..] => format!(
            "{} ({} pts) + {} more",
            first.plot_name,
            first.point_count(),
            rest.len()
        ),
    }
}

fn find_net_anchor_point(
    net_name: &str,
    sch: &ferroschem_core::Schematic,
    conn: &crate::types::UiConnectivityCache,
) -> Option<Point> {
    if let Some(port) = conn.ports.iter().find(|p| p.net == net_name)
        && let Some(inst) = sch.instances.get(port.instance_index)
    {
        return Some(Point::new(inst.pos.x, inst.pos.y - 14.0));
    }
    for inst in &sch.instances {
        if inst.props.get("lab").is_some_and(|l| l == net_name) {
            return Some(Point::new(inst.pos.x, inst.pos.y - 14.0));
        }
    }
    for (wire_idx_str, w_net) in &conn.wire_to_net {
        if w_net == net_name
            && let Ok(idx) = wire_idx_str.parse::<usize>()
            && let Some(wire) = sch.wires.get(idx)
        {
            return Some(Point::new(
                (wire.a.x + wire.b.x) * 0.5,
                (wire.a.y + wire.b.y) * 0.5 - 10.0,
            ));
        }
    }
    if let Some(pin_net) = conn.pin_to_net.iter().find(|pn| pn.net == net_name)
        && let Some(inst) = sch.instances.get(pin_net.instance_index)
    {
        return Some(Point::new(inst.pos.x, inst.pos.y - 14.0));
    }
    None
}

/// Floating Quick-Sim Configuration & Log drawer anchored below the floating ribbon.
pub fn show_sim_drawer(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.sim_ui.drawer_open || ui_state.session.document.as_schematic().is_none() {
        return;
    }
    ui_state.sync_sim_drafts_from_session();

    let top_y = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 52.0, |r| r.bottom() + 8.0);
    let left_x = layout
        .browser_rect
        .map_or(canvas_rect.left() + 12.0, |r| r.right() + 10.0);
    let right_limit = [
        layout.inspector_rect.map(|r| r.left() - 10.0),
        layout.assistant_panel_rect.map(|r| r.left() - 10.0),
    ]
    .into_iter()
    .flatten()
    .fold(canvas_rect.right() - 12.0, f32::min);
    let drawer_w = (right_limit - left_x).clamp(280.0, 440.0);
    let max_h = (canvas_rect.bottom() - top_y - 60.0).clamp(180.0, 460.0);

    let area = Area::new(Id::new("quick_sim_drawer"))
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(left_x, top_y))
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(drawer_w);
                ui.set_max_height(max_h);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Simulation Setup & Log").strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, IconId::Close, "Close", theme.text_muted, true).clicked()
                        {
                            ui_state.sim_ui.drawer_open = false;
                        }
                        layout.register("sim.drawer.close");
                    });
                });
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("sim_drawer_scroll")
                    .max_height(max_h - 44.0)
                    .show(ui, |ui| {
                        // Analysis mode selector
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Mode:").small().color(theme.text_muted));
                            for mode in ALL_ANALYSIS_MODES {
                                let selected = ui_state.sim_ui.mode == mode;
                                if ui
                                    .selectable_label(selected, analysis_mode_label(mode))
                                    .clicked()
                                {
                                    ui_state.sim_ui.mode = mode;
                                    let _ = ui_state.apply_sim_config_drafts();
                                }
                                layout.register(format!(
                                    "sim.mode.{}",
                                    analysis_mode_label(mode).trim_start_matches('.')
                                ));
                            }
                        });

                        ui.add_space(4.0);
                        match ui_state.sim_ui.mode {
                            AnalysisMode::Auto => {
                                ui.label(
                                    RichText::new(
                                        "Auto-detects directives from schematic `code_shown` / `.control` blocks (falls back to `.op`).",
                                    )
                                    .small()
                                    .color(theme.text_muted),
                                );
                            }
                            AnalysisMode::Op => {
                                ui.label(
                                    RichText::new("Computes DC operating point (`.op`) node voltages.")
                                        .small()
                                        .color(theme.text_muted),
                                );
                            }
                            AnalysisMode::Dc => {
                                egui::Grid::new("sim_dc_grid").num_columns(2).show(ui, |ui| {
                                    ui.label("Source:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.dc_source);
                                    ui.end_row();
                                    ui.label("Start:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.dc_start);
                                    ui.end_row();
                                    ui.label("Stop:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.dc_stop);
                                    ui.end_row();
                                    ui.label("Step:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.dc_step);
                                    ui.end_row();
                                });
                            }
                            AnalysisMode::Ac => {
                                egui::Grid::new("sim_ac_grid").num_columns(2).show(ui, |ui| {
                                    ui.label("Sweep:");
                                    ui.horizontal(|ui| {
                                        ui.selectable_value(
                                            &mut ui_state.sim_ui.ac_sweep,
                                            AcSweepKind::Dec,
                                            "dec",
                                        );
                                        ui.selectable_value(
                                            &mut ui_state.sim_ui.ac_sweep,
                                            AcSweepKind::Oct,
                                            "oct",
                                        );
                                        ui.selectable_value(
                                            &mut ui_state.sim_ui.ac_sweep,
                                            AcSweepKind::Lin,
                                            "lin",
                                        );
                                    });
                                    ui.end_row();
                                    ui.label("Points:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.ac_points);
                                    ui.end_row();
                                    ui.label("f_start:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.ac_fstart);
                                    ui.end_row();
                                    ui.label("f_stop:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.ac_fstop);
                                    ui.end_row();
                                });
                            }
                            AnalysisMode::Tran => {
                                egui::Grid::new("sim_tran_grid").num_columns(2).show(ui, |ui| {
                                    ui.label("Step:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.tran_step);
                                    ui.end_row();
                                    ui.label("Stop:");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.tran_stop);
                                    ui.end_row();
                                    ui.label("Start (opt):");
                                    ui.text_edit_singleline(&mut ui_state.sim_ui.tran_start);
                                    ui.end_row();
                                    ui.label("UIC:");
                                    ui.checkbox(&mut ui_state.sim_ui.tran_uic, "Use initial conditions");
                                    ui.end_row();
                                });
                            }
                            AnalysisMode::Custom => {
                                ui.label(RichText::new("Custom SPICE directives:").small());
                                ui.add(
                                    egui::TextEdit::multiline(
                                        &mut ui_state.sim_ui.custom_directives,
                                    )
                                    .desired_rows(3)
                                    .desired_width(drawer_w - 28.0)
                                    .code_editor(),
                                );
                            }
                        }

                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Timeout (ms):").small());
                            ui.add(
                                egui::TextEdit::singleline(&mut ui_state.sim_ui.timeout_ms)
                                    .desired_width(72.0),
                            );
                            if ui.small_button("Apply").clicked()
                                && let Err(err) = ui_state.apply_sim_config_drafts()
                            {
                                ui_state.last_command_error = Some(err);
                            }
                            layout.register("sim.drawer.apply");
                        });

                        if ui
                            .checkbox(
                                &mut ui_state.sim_ui.save_currents,
                                "Save device currents (.option savecurrents)",
                            )
                            .changed()
                        {
                            let _ = ui_state.apply_sim_config_drafts();
                        }
                        layout.register("sim.save_currents");

                        ui.checkbox(
                            &mut ui_state.sim_ui.show_unnamed_op_badges,
                            "Show unnamed #netN OP badges",
                        );
                        layout.register("sim.show_unnamed_op");

                        ui.checkbox(
                            &mut ui_state.auto_fit_on_sim,
                            "Auto-fit schematic on Run [F5]",
                        );
                        layout.register("sim.auto_fit_on_sim");

                        crate::sim_corners::show_corners_section(ui_state, ui, theme, layout);

                        crate::web_sim_ui::show_web_sim_backend_controls(
                            ui_state,
                            ui,
                            theme,
                            layout,
                            "sim",
                        );

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            let is_running =
                                matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. });
                            if is_running {
                                if icon_label_button(
                                    ui,
                                    IconId::Stop,
                                    "Stop",
                                    true,
                                    theme.danger,
                                )
                                .clicked()
                                {
                                    ui_state.cancel_running_sim();
                                }
                                layout.register("sim.stop");
                            } else {
                                if icon_label_button(
                                    ui,
                                    IconId::Play,
                                    "Run [F5]",
                                    false,
                                    theme.accent,
                                )
                                .clicked()
                                {
                                    ui_state.trigger_run_sim();
                                }
                                layout.register("sim.run");
                            }

                            if icon_label_button(
                                ui,
                                IconId::Upload,
                                "Import .raw",
                                false,
                                theme.text_primary,
                            )
                            .clicked()
                            {
                                ui_state.request_import_raw();
                            }
                            layout.register("sim.import_raw");

                            if ui_state.session.sim_last_raw_bytes().is_some() {
                                if icon_label_button(
                                    ui,
                                    IconId::Download,
                                    "Export .raw",
                                    false,
                                    theme.text_primary,
                                )
                                .clicked()
                                {
                                    ui_state.request_export_raw();
                                }
                                layout.register("sim.export_raw");
                            }

                            if ui_state.session.sim_dataset().is_some()
                                && ui.small_button("Clear").clicked()
                            {
                                let _ = ui_state.session.execute("sim.clear", &Value::Null);
                                ui_state.sim_ui.status = SimRunStatus::Idle;
                                ui_state.sim_ui.cached_op_rev = None;
                                ui_state.waveform_ui.panes.clear();
                            }
                            layout.register("sim.clear");
                        });

                        ui.separator();
                        match &ui_state.sim_ui.status {
                            SimRunStatus::Idle => {
                                ui.label(
                                    RichText::new("Status: Idle").small().color(theme.text_muted),
                                );
                            }
                            SimRunStatus::Running { summary, .. } => {
                                ui.label(
                                    RichText::new(format!("Status: Running ({summary})..."))
                                        .small()
                                        .color(theme.accent),
                                );
                            }
                            SimRunStatus::Completed {
                                summary,
                                duration_ms,
                            } => {
                                let dur = duration_ms
                                    .map_or_else(String::new, |ms| format!(" in {ms} ms"));
                                ui.label(
                                    RichText::new(format!("Status: {summary}{dur}"))
                                        .small()
                                        .color(theme.text_primary),
                                );
                            }
                            SimRunStatus::Failed { message } => {
                                ui.label(
                                    RichText::new(format!("Error: {message}"))
                                        .small()
                                        .color(theme.danger),
                                );
                            }
                        }

                        if !ui_state.sim_ui.last_diagnostics.is_empty() {
                            for diag in &ui_state.sim_ui.last_diagnostics {
                                ui.label(
                                    RichText::new(format!("[{}] {}", diag.severity, diag.message))
                                        .small()
                                        .color(theme.text_muted),
                                );
                            }
                        }

                        ui.horizontal(|ui| {
                            let log_resp = ui
                                .selectable_label(ui_state.sim_ui.show_log_preview, "ngspice Log");
                            if log_resp.clicked() {
                                let next = !ui_state.sim_ui.show_log_preview;
                                ui_state.sim_ui.show_log_preview = next;
                                if next {
                                    ui_state.sim_ui.show_deck_preview = false;
                                }
                            }
                            layout.register_rect("sim.drawer.tab.log", log_resp.rect);

                            let deck_resp = ui.selectable_label(
                                ui_state.sim_ui.show_deck_preview,
                                "Prepared Deck",
                            );
                            if deck_resp.clicked() {
                                let next = !ui_state.sim_ui.show_deck_preview;
                                ui_state.sim_ui.show_deck_preview = next;
                                if next {
                                    ui_state.sim_ui.show_log_preview = false;
                                }
                            }
                            layout.register_rect("sim.drawer.tab.deck", deck_resp.rect);
                        });

                        if ui_state.sim_ui.show_log_preview {
                            if let Some(log) = ui_state.session.sim_last_log() {
                                let mut log_str = log.to_owned();
                                egui::ScrollArea::vertical()
                                    .id_salt("sim_drawer_log_scroll")
                                    .max_height(130.0)
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::multiline(&mut log_str)
                                                .id_salt("sim_drawer_log_text")
                                                .desired_rows(5)
                                                .desired_width(drawer_w - 36.0)
                                                .font(egui::TextStyle::Monospace),
                                        );
                                    });
                            } else {
                                ui.label(
                                    RichText::new("No ngspice log yet — run simulation [F5].")
                                        .small()
                                        .color(theme.text_muted),
                                );
                            }
                        } else if ui_state.sim_ui.show_deck_preview {
                            if let Some(deck) = ui_state
                                .sim_ui
                                .last_prepared_deck
                                .as_deref()
                                .or_else(|| ui_state.session.sim_last_deck())
                            {
                                let mut deck_str = deck.to_owned();
                                egui::ScrollArea::vertical()
                                    .id_salt("sim_drawer_deck_scroll")
                                    .max_height(130.0)
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::multiline(&mut deck_str)
                                                .id_salt("sim_drawer_deck_text")
                                                .desired_rows(5)
                                                .desired_width(drawer_w - 36.0)
                                                .font(egui::TextStyle::Monospace),
                                        );
                                    });
                            } else {
                                ui.label(
                                    RichText::new("No prepared SPICE deck yet — run simulation [F5].")
                                        .small()
                                        .color(theme.text_muted),
                                );
                            }
                        }
                    });
            });
        });
    layout.sim_drawer_rect = Some(area.response.rect);
}
