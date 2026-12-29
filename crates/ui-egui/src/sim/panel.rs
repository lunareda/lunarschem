// SPDX-License-Identifier: GPL-3.0-or-later
//! Quick-Sim configuration & log drawer, async simulation request/delivery
//! helpers, click-net probing, and DC operating-point canvas badge synthesis.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use egui::{RichText, Ui};
use lunarschem_core::Point;
use lunarschem_engine::{Circuit, SheetSignals, SimulatedAt};
use lunarschem_sim::{AcSweepKind, AnalysisMode, CornerSpec, IntegrationMethod, PrepareDiagnostic};
use lunarwave::format_si;
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::host_keys::with_keys;
use crate::app::tabs::{PlatformRequest, suggested_netlist_name};
use crate::app::types::{
    CosimPlan, NetlistExportFormat, OpBadge, ShellLayoutSnapshot, SimRunStatus,
};
use crate::canvas::probe::ProbeRequest;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::code_view::CodeView;
use crate::components::form::Form;
use crate::components::panel::PanelPlacement;
use crate::components::panel::{PanelFrame, PanelId, PanelView};
use crate::components::segmented::Segmented;
use crate::components::text_access::AcceptSetValue;
use crate::components::toast::Severity;
use crate::sim::circuit::{Extracting, FoundLayouts};
use crate::sim::corners::{ActiveCornerRun, PendingCornerRun};
use crate::sim::failure::ADD_CORNER;
use crate::style::icons::{IconId, icon_label_button};
use crate::style::theme::UiTheme;
use crate::style::typography::code_font_id;
use crate::waveform::state::WaveformUiState;
use crate::workspace::normalize_path;

/// Part of a running simulation's results.
#[derive(Debug, Clone)]
pub struct LiveResults {
    pub dataset: std::sync::Arc<lunarwave::WaveformDataset>,
    /// Points computed so far, and one in how many of them is drawn.
    pub points: usize,
    pub every: usize,
}

/// The run whose results stayed when it ended early.
#[derive(Debug, Clone)]
pub(crate) struct StoppedRun {
    run_id: u64,
    /// Its results, to tell whether they are still the ones on show.
    results: std::sync::Weak<lunarwave::WaveformDataset>,
    points: usize,
    every: usize,
    /// Its time limit ended it, not the user.
    at_limit: bool,
}

impl StoppedRun {
    /// How far the run got. `x_end` is the last time or frequency it reached.
    fn summary(&self, x_end: Option<&str>) -> String {
        let points = self.points;
        let at = x_end.map_or_else(String::new, |x| format!(" at {x}"));
        let drawn = if self.every > 1 {
            format!(" One in {} is drawn.", self.every)
        } else {
            String::new()
        };
        let by = if self.at_limit {
            " by the time limit"
        } else {
            ""
        };
        format!("Stopped early{by}{at}, after {points} points.{drawn}")
    }
}

/// The last X value of the results, such as `188.6us`.
fn x_end(dataset: &lunarwave::WaveformDataset) -> Option<String> {
    let plot = dataset.plots.last()?;
    let last = *plot.x_values()?.last()?;
    let signal = plot.signals.get(plot.x_index)?;
    let unit = match signal.unit.as_str() {
        "" => signal.kind.default_unit(),
        unit => unit,
    };
    Some(format_si(last, unit, 4))
}

/// Per-tab Quick-Sim UI state, parameter draft buffers, and cached DC operating point.
#[derive(Debug, Clone)]
pub struct SimUiState {
    pub status: SimRunStatus,
    /// The [`Session::document_generation`](lunarschem_engine::Session) this
    /// state belongs to.
    pub document_generation: u64,
    pub active_run_id: Option<u64>,
    /// What the running simulation has computed so far. Only the waveform window shows it; the
    /// session keeps the last finished results until this run ends.
    pub preview: Option<LiveResults>,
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
    pub tran_max_step: String,
    pub tran_uic: bool,
    pub custom_directives: String,
    pub show_override_controls: bool,
    pub save_currents: bool,
    /// Run without co-simulation: Verilog and VHDL block outputs are replayed from the last
    /// testbench run as voltage sources.
    pub one_way: bool,
    pub timeout_ms: String,
    pub trtol: String,
    /// What the `trtol` field was last filled with. Only another text is one that was typed in.
    pub(crate) trtol_shown: String,
    pub synced_config_rev: Option<u64>,
    pub last_diagnostics: Vec<PrepareDiagnostic>,
    /// Probes for the next results, each with the sheet it was asked on.
    pub pending_probes: Vec<(String, ProbeRequest)>,
    /// The design that the run under way is of.
    pub(crate) run_of: Option<SimulatedAt>,
    /// How the results name what is on the sheet last asked about.
    pub(crate) sheet_signals: Option<SheetSignals>,
    pub cached_op_rev: Option<u64>,
    pub cached_op_voltages: BTreeMap<String, f64>,
    pub last_prepared_deck: Option<String>,
    /// The part whose absence made the last run fail ([`Session::missing_corner_part`]).
    pub(crate) corner_part: Option<String>,
    pub show_deck_preview: bool,
    pub show_log_preview: bool,
    pub corners: Vec<CornerSpec>,
    pub show_corners_section: bool,
    pub(crate) corner_queue: VecDeque<PendingCornerRun>,
    /// Why ngspice broke off one of the runs whose results are shown.
    pub(crate) broken_off: Option<String>,
    pub(crate) stopped: Option<StoppedRun>,
    /// Everything that the run under way had computed at its time limit, until its answer arrives.
    pub(crate) at_limit: Option<LiveResults>,
    pub(crate) active_corner: Option<ActiveCornerRun>,
    /// The extractions the run under way waits for.
    pub(crate) extracting: Option<Extracting>,
    pub(crate) found_layouts: FoundLayouts,
    /// PDKs to choose from, when more than one suits a layout.
    pub(crate) which_pdk: Vec<String>,
}

impl Default for SimUiState {
    fn default() -> Self {
        Self {
            status: SimRunStatus::Idle,
            document_generation: 0,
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
            tran_max_step: String::new(),
            tran_uic: false,
            custom_directives: String::new(),
            show_override_controls: false,
            save_currents: true,
            one_way: false,
            timeout_ms: lunarschem_sim::DEFAULT_TIMEOUT_MS.to_string(),
            trtol: lunarschem_sim::DEFAULT_TRTOL.to_owned(),
            trtol_shown: lunarschem_sim::DEFAULT_TRTOL.to_owned(),
            synced_config_rev: None,
            last_diagnostics: Vec::new(),
            pending_probes: Vec::new(),
            run_of: None,
            sheet_signals: None,
            preview: None,
            cached_op_rev: None,
            cached_op_voltages: BTreeMap::new(),
            last_prepared_deck: None,
            corner_part: None,
            show_deck_preview: false,
            show_log_preview: true,
            corners: Vec::new(),
            show_corners_section: false,
            corner_queue: VecDeque::new(),
            broken_off: None,
            stopped: None,
            at_limit: None,
            active_corner: None,
            extracting: None,
            found_layouts: FoundLayouts::default(),
            which_pdk: Vec::new(),
        }
    }
}

impl SimUiState {
    /// The stopped run that the results of `session` are of.
    fn stopped_run(&self, session: &lunarschem_engine::Session) -> Option<&StoppedRun> {
        let results = session.sim_dataset_shared()?;
        self.stopped
            .as_ref()
            .filter(|run| std::ptr::eq(run.results.as_ptr(), std::sync::Arc::as_ptr(&results)))
    }

    pub(crate) fn stopped_note(&self, session: &lunarschem_engine::Session) -> Option<String> {
        let run = self.stopped_run(session)?;
        Some(run.summary(session.sim_dataset().and_then(x_end).as_deref()))
    }

    /// Make `part`, what run `run_id` had computed when it ended early, the results. False when nothing
    /// was kept.
    pub(crate) fn keep_part(
        &mut self,
        session: &mut lunarschem_engine::Session,
        run_id: u64,
        part: LiveResults,
        with_layouts: bool,
        at_limit: bool,
    ) -> bool {
        // The run was of a document that has been replaced.
        if self.document_generation != session.document_generation() {
            return false;
        }
        let dataset = std::sync::Arc::unwrap_or_clone(part.dataset);
        if dataset.plots.is_empty()
            || session
                .keep_stopped_results(dataset, self.run_of.clone(), with_layouts)
                .is_err()
        {
            return false;
        }
        self.cached_op_rev = None;
        self.broken_off = None;
        self.stopped = session.sim_dataset_shared().map(|results| StoppedRun {
            run_id,
            results: std::sync::Arc::downgrade(&results),
            points: part.points,
            every: part.every,
            at_limit,
        });
        true
    }

    /// Put `all`, everything that run `run_id` had computed, in place of the part that stayed when it
    /// was stopped. False when other results are on show by now.
    pub(crate) fn complete_stopped(
        &mut self,
        session: &mut lunarschem_engine::Session,
        run_id: u64,
        all: LiveResults,
    ) -> bool {
        if self
            .stopped_run(session)
            .is_none_or(|run| run.run_id != run_id)
        {
            return false;
        }
        let dataset = std::sync::Arc::unwrap_or_clone(all.dataset);
        if session.complete_stopped_results(dataset).is_err() {
            return false;
        }
        self.stopped = session.sim_dataset_shared().map(|results| StoppedRun {
            run_id,
            results: std::sync::Arc::downgrade(&results),
            points: all.points,
            every: all.every,
            at_limit: false,
        });
        self.cached_op_rev = None;
        if matches!(self.status, SimRunStatus::Stopped { .. }) {
            let summary = self.stopped_note(session).unwrap_or_default();
            self.status = SimRunStatus::Stopped { summary };
        }
        true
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

impl LunarSchemUi {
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
            self.sim_ui.tran_max_step = tran.max_step.unwrap_or_default();
            self.sim_ui.tran_uic = tran.uic;
        }
        if let Some(custom) = cfg.custom_directives {
            self.sim_ui.custom_directives = custom;
        }
        self.sim_ui.save_currents = cfg.save_currents;
        if let Some(t) = cfg.timeout_ms {
            self.sim_ui.timeout_ms = t.to_string();
        }
        self.show_trtol(self.session.solver_in_effect().1);
        if !self.session.sim_corners().is_empty() {
            self.sim_ui.corners = self.session.sim_corners().to_vec();
        }
        self.sim_ui.synced_config_rev = Some(self.session.revision());
    }

    /// Whether a solver setting goes into the workspace file: one is open, and it can be written.
    fn solver_saved_in_workspace(&self) -> bool {
        self.web_sim.is_none() && self.session.workspace().is_some()
    }

    /// Set `key` (`method` or `trtol`) for the workspace, or for this schematic when no workspace can
    /// keep it.
    pub fn set_solver_option(&mut self, key: &str, value: &str) -> Result<(), String> {
        let value = value.trim();
        let set = |ui: &mut Self, value: Value| {
            ui.session
                .execute("sim.config.set", &json!({ key: value }))
                .map_err(|e| e.to_string())
        };
        // This also refuses a value that is not valid, before it reaches the file.
        set(self, json!(value))?;
        if self.solver_saved_in_workspace() {
            set(self, Value::Null)?;
            self.request_save_workspace_setting(&format!("sim.{key}"), Some(value), false);
        }
        Ok(())
    }

    fn show_trtol(&mut self, value: String) {
        self.sim_ui.trtol.clone_from(&value);
        self.sim_ui.trtol_shown = value;
    }

    /// Take over the `trtol` typed in, when it is another one. An empty field means ngspice's default.
    /// A field nobody typed in can still show the value of the sheet or workspace open before, which
    /// must not get into this one's file.
    fn apply_trtol_draft(&mut self) -> Result<(), String> {
        if self.sim_ui.trtol == self.sim_ui.trtol_shown {
            return Ok(());
        }
        let draft = match self.sim_ui.trtol.trim() {
            "" => lunarschem_sim::DEFAULT_TRTOL.to_owned(),
            text => text.to_owned(),
        };
        if draft == self.session.solver_in_effect().1 {
            return Ok(());
        }
        self.set_solver_option("trtol", &draft)?;
        self.show_trtol(draft);
        Ok(())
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
        let timeout_trim = self.sim_ui.timeout_ms.trim();
        let timeout_ms: Option<u64> = if timeout_trim.is_empty() {
            None
        } else {
            let parsed = timeout_trim.parse::<u64>().map_err(|_| {
                "Simulation timeout must be a whole number of milliseconds (e.g. 60000)".to_owned()
            })?;
            Some(parsed)
        };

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
                    let max_step = self.sim_ui.tran_max_step.trim();
                    obj.insert(
                        "tran".to_owned(),
                        json!({
                            "step": self.sim_ui.tran_step.trim(),
                            "stop": self.sim_ui.tran_stop.trim(),
                            "start": if start.is_empty() { Value::Null } else { Value::String(start.to_owned()) },
                            "max_step": if max_step.is_empty() { Value::Null } else { Value::String(max_step.to_owned()) },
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
        self.apply_trtol_draft()?;
        if !self.session.sim_corners().is_empty() {
            self.sim_ui.corners = self.session.sim_corners().to_vec();
        }
        self.sim_ui.synced_config_rev = Some(self.session.revision());
        Ok(())
    }

    /// Prepare the batch SPICE deck via `sim.prepare` and enqueue [`PlatformRequest::RunSimulation`].
    pub fn trigger_run_sim(&mut self) {
        self.trigger_run_sim_direct();
    }

    /// Interactive UI `Run`: uses smart suggestion dialog on blank-directive AC/transient circuits,
    /// runs immediately for schematics that already have a directive or are pure DC.
    pub fn trigger_run_sim_interactive(&mut self) {
        if self.session.document.as_schematic().is_some() && self.sim_ui.mode == AnalysisMode::Auto
        {
            let resolver = self.session.resolver();
            if crate::sim::analysis::detect_schematic_analysis(&self.session.document, &resolver)
                .is_none()
                && let Some(suggested) =
                    crate::sim::analysis::suggest_smart_analysis(&self.session.document, &resolver)
            {
                self.open_directive_dialog_with_suggestion(suggested);
                return;
            }
        }
        self.trigger_run_sim_direct();
    }

    /// Run batch simulation directly using the active schematic / session configuration.
    pub fn trigger_run_sim_direct(&mut self) {
        self.sync_document_generation();
        self.platform_requests.extend(self.sim_ui.drop_queue());
        self.sim_ui.active_corner = None;
        if self.session.document.as_schematic().is_none() {
            self.report_error("Simulation is only available on schematic documents.".to_owned());
            return;
        }
        if let Err(err) = self.apply_sim_config_drafts() {
            self.sim_ui.status = SimRunStatus::Failed {
                message: err.clone(),
            };
            self.report_error(err);
            return;
        }

        if self.run_circuit() != Circuit::Schematic {
            self.run_with_layouts(false);
            return;
        }
        // One run at a time: the one under way, if any, gives way.
        self.platform_requests.extend(self.sim_ui.take_running());

        let working_dir = self.run_folder();
        let mut params = serde_json::Map::new();
        if self.sim_ui.one_way {
            params.insert("one_way".into(), serde_json::json!({}));
        }
        // Lets the engine warn about includes outside the schematic's folder.
        if let Some(dir) = &working_dir {
            params.insert("working_dir".into(), Value::String(dir.clone()));
        }
        let params = Value::Object(params);
        let prepared = match self.session.execute("sim.prepare", &params) {
            Ok(v) => v,
            Err(_) if self.run_with_sources_of_host(false) => return,
            Err(err) => {
                let msg = err.to_string();
                self.sim_ui.status = SimRunStatus::Failed {
                    message: msg.clone(),
                };
                self.report_error(msg);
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
            .unwrap_or(lunarschem_sim::DEFAULT_TIMEOUT_MS);
        if let Some(diags_val) = prepared.get("diagnostics")
            && let Ok(diags) = serde_json::from_value::<Vec<PrepareDiagnostic>>(diags_val.clone())
        {
            self.sim_ui.last_diagnostics = diags;
        } else {
            self.sim_ui.last_diagnostics.clear();
        }

        let run_id = self.take_sim_run_id();
        self.sim_ui.active_run_id = Some(run_id);
        self.sim_ui.run_of = Some(self.session.simulated_now());
        self.sim_ui.last_prepared_deck = Some(deck.clone());
        self.clear_error();
        self.warn_of_shorts();
        self.warn_of_parts_left_out();
        self.warn_of_unsaved_parts();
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

        self.platform_requests.push(PlatformRequest::RunSimulation {
            run_id,
            tab_id: self.active_tab_id,
            deck,
            timeout_ms,
            working_dir,
            spiceinit,
            spiceinit_wasm,
            cosim: CosimPlan::from_prepared(&prepared),
        });
        if self.auto_fit_on_sim {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }

    /// Say at once that nets with names of their own are wired together: the circuit runs that way, and
    /// its results can look right all the same.
    pub(crate) fn warn_of_shorts(&mut self) {
        let shorts: Vec<&str> = self
            .sim_ui
            .last_diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .filter(|m| m.starts_with(lunarschem_engine::NET_SHORT))
            .collect();
        if let Some(first) = shorts.first() {
            let more = match shorts.len() {
                1 => String::new(),
                n => format!(", and {} more in Setup & Log", n.saturating_sub(1)),
            };
            let text = format!("The schematic has a {first}{more}.");
            self.toasts.push(Severity::Warning, text);
        }
    }

    /// Say at once that parts of the drawing are not in the circuit, or that a built-in part may be in the
    /// place of a cell: the run ends without an error.
    pub(crate) fn warn_of_parts_left_out(&mut self) {
        let mut messages = self.sim_ui.last_diagnostics.iter().map(|d| &d.message);
        if let Some(text) = messages.find(|m| {
            m.contains(lunarschem_engine::LEFT_OUT) || m.contains(lunarschem_engine::STAND_IN)
        }) {
            self.toasts.push(Severity::Warning, text.clone());
        }
    }

    /// Place the part that loads the PDK's models, and run again.
    pub(crate) fn add_corner_part(&mut self) {
        let Some(part) = self.sim_ui.corner_part.take() else {
            return;
        };
        let place = serde_json::json!({ "symbol": part, "name_in_use": "next" });
        match self.session.execute("sch.instance.place", &place) {
            Ok(_) => {
                self.sync_from_revision();
                self.trigger_run_sim_interactive();
            }
            Err(err) => self.report_error(err.to_string()),
        }
    }

    /// Say that a subcircuit of the design is open in another tab with changes that are not saved: the
    /// run has the sheet as its file is, which is not what the user sees there.
    pub(crate) fn warn_of_unsaved_parts(&mut self) {
        let sources = self.session.sheet_sources.values();
        let used: BTreeSet<String> = sources.map(|path| normalize_path(path)).collect();
        let names: Vec<String> = self
            .tab_summaries()
            .into_iter()
            .filter(|tab| tab.dirty && !tab.active)
            .filter(|tab| {
                let path = tab.source_path.as_deref();
                path.is_some_and(|path| used.contains(&normalize_path(path)))
            })
            .map(|tab| tab.file_title)
            .collect();
        if names.is_empty() {
            return;
        }
        let (has, its) = match names.len() {
            1 => ("has", "its saved file"),
            _ => ("have", "their saved files"),
        };
        let text = format!(
            "{} {has} changes that aren't saved. This run uses {its}: save, then run again.",
            names.join(", ")
        );
        self.toasts.push(Severity::Warning, text);
    }

    /// Run ids are never reused, so hosts can cancel and deliver by id alone.
    pub(crate) fn take_sim_run_id(&mut self) -> u64 {
        let id = self.next_sim_run_id;
        self.next_sim_run_id = id.saturating_add(1);
        id
    }

    /// Forget everything that belonged to a document which has been replaced,
    /// however that happened: the run in flight, its corners, status and plots.
    pub(crate) fn sync_document_generation(&mut self) {
        let generation = self.session.document_generation();
        if self.sim_ui.document_generation == generation {
            return;
        }
        self.cancel_running_sim();
        self.sim_ui = SimUiState {
            document_generation: generation,
            synced_config_rev: Some(self.session.revision()),
            ..SimUiState::default()
        };
        self.waveform_ui = WaveformUiState::default();
        self.toasts.clear_scope(self.active_tab_id);
        self.waveform_ui.apply_sidebar_default(self.waveform_mode());
    }

    /// Stop the simulation under way in the active tab. What it had computed stays, as its results.
    pub fn cancel_running_sim(&mut self) {
        let corner = self.sim_ui.active_corner.take();
        let so_far = self.sim_ui.preview.take();
        let stopped = self.sim_ui.active_run_id;
        let mut ends = self.sim_ui.take_running();
        if ends.is_empty() {
            return;
        }
        self.sim_ui.status = SimRunStatus::Idle;
        let with_layouts = corner.is_some_and(|c| c.with_layouts);
        let kept = stopped
            .zip(so_far)
            .and_then(|(run_id, results)| self.keep_stopped_run(run_id, results, with_layouts));
        for end in &mut ends {
            if let PlatformRequest::CancelSimulation { run_id, keep } = end {
                *keep = kept.is_some() && stopped == Some(*run_id);
            }
        }
        self.platform_requests.extend(ends);
        self.toasts.push(
            Severity::Info,
            kept.unwrap_or_else(|| "Simulation stopped. Nothing new was loaded.".to_owned()),
        );
    }

    /// Make what a stopped run had computed the results. Returns what to tell the user, or `None`
    /// when nothing was kept.
    fn keep_stopped_run(
        &mut self,
        run_id: u64,
        so_far: LiveResults,
        with_layouts: bool,
    ) -> Option<String> {
        if !self
            .sim_ui
            .keep_part(&mut self.session, run_id, so_far, with_layouts, false)
        {
            return None;
        }
        let summary = self.stopped_note().unwrap_or_default();
        self.sim_ui.status = SimRunStatus::Stopped { summary };
        self.finish_loaded_dataset();
        Some("Simulation stopped. What it had computed stays in the waveforms.".to_owned())
    }

    /// How far the run got whose results are on show, when it was stopped before its end.
    #[must_use]
    pub fn stopped_note(&self) -> Option<String> {
        self.sim_ui.stopped_note(&self.session)
    }

    pub(crate) fn finish_loaded_dataset(&mut self) {
        let Some(ds) = self.session.sim_dataset().cloned() else {
            return;
        };
        let rev = self.session.revision();
        self.waveform_ui.reconcile_dataset(&ds, rev);
        let pending = std::mem::take(&mut self.sim_ui.pending_probes);
        for (sheet, req) in pending {
            // Nothing could be seen when it was asked for.
            self.apply_probe(req, Some(&sheet));
        }
        if ds.plots.iter().any(|p| p.point_count() > 1) {
            self.open_waveforms_for_results();
        }
        if self.auto_fit_on_sim {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }

    /// Enqueue [`PlatformRequest::ImportRawFile`] to replace the current waveform dataset.
    pub fn request_import_raw(&mut self) {
        self.platform_requests.push(PlatformRequest::ImportRawFile {
            tab_id: self.active_tab_id,
            append: false,
        });
    }

    /// Enqueue [`PlatformRequest::ImportRawFile`] to overlay a `.raw` file onto existing plots.
    pub fn request_overlay_raw(&mut self) {
        self.platform_requests.push(PlatformRequest::ImportRawFile {
            tab_id: self.active_tab_id,
            append: true,
        });
    }

    /// Enqueue [`PlatformRequest::ExportRawFile`] with the current session's raw `.raw` bytes.
    pub fn request_export_raw(&mut self) {
        let Some(bytes) = self.session.sim_last_raw_bytes() else {
            self.report_error("No raw simulation bytes available to export.".to_owned());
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
        self.apply_probe(req, None);
    }

    /// A probe toggles its trace when the user can see the plot, and otherwise
    /// only adds: clicking a net to look at it must never remove it.
    ///
    /// `queued` is the sheet that a probe for the next results was asked on.
    fn apply_probe(&mut self, req: ProbeRequest, queued: Option<&str>) {
        let sheet = queued.map_or_else(|| self.session.hier_path(), str::to_owned);
        let queued = queued.is_some();
        let window = self.document_window(PanelId::Waveforms).is_some();
        let toggle =
            !queued && self.waveforms_shown() && (window || !self.panels.waveforms.collapsed);
        // It may be on another monitor, so the main window says what happened.
        let report = !queued && window;
        let before = self.waveform_ui.total_trace_count();
        let Some(mut tab) = self.sim_tab(self.active_tab_id) else {
            return;
        };
        match tab.probe(req, &sheet, toggle) {
            Ok(Some(name)) => {
                if report && self.waveforms_shown() {
                    let done = if self.waveform_ui.total_trace_count() < before {
                        format!("Removed {name} from the Waveforms window")
                    } else {
                        format!("Added {name} to the Waveforms window")
                    };
                    self.notify_probe(Severity::Info, done);
                }
                self.open_or_notify_probed_waveform(&name);
            }
            Ok(None) => {}
            Err(message) if message.starts_with("Queued probe ") => {
                self.notify_probe(Severity::Info, message);
            }
            Err(message) => self.report_error(message),
        }
    }

    fn open_or_notify_probed_waveform(&mut self, display_name: &str) {
        if self.waveforms_shown() {
            return;
        }
        if self.waveforms_minimized() {
            self.waveform_ui.unread_probes = self.waveform_ui.unread_probes.saturating_add(1);
            let notice = format!("Probed {display_name} in the Waveforms window");
            self.notify_probe(Severity::Info, notice);
            return;
        }
        let open = self.panel_open_here(PanelId::Waveforms);
        let tab = self.document_placement(PanelId::Waveforms) == Some(PanelPlacement::FullTab);
        // A probe asks for a plot: bring a covered dock or a window forward. A
        // tab not in view, or a user who last left one, only gets a notice.
        if tab || (!open && self.waveform_ui.prefer_tab_probing) {
            self.waveform_ui.unread_probes = self.waveform_ui.unread_probes.saturating_add(1);
            self.notify_probe(
                Severity::Info,
                format!("Probed {display_name} in Waveforms tab"),
            );
        } else {
            self.open_waveforms_for_results();
        }
    }

    /// Probe net `net_name` (`V(net)`) in the interactive Waveform Viewer.
    pub fn probe_net(&mut self, net_name: &str, new_pane: bool) {
        let net = net_name.to_owned();
        self.apply_probe(ProbeRequest::Voltage { net, new_pane }, None);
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

        let sheet = self.session.hier_path();
        let last = self.sim_ui.sheet_signals.take();
        let names = self.session.sheet_signals(&sheet, last);
        let names = &*self.sim_ui.sheet_signals.insert(names);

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
            let Some(lower) = names.net(&net.name).map(|n| n.to_ascii_lowercase()) else {
                continue;
            };
            let v_key = format!("v({lower})");
            let voltage = self
                .sim_ui
                .cached_op_voltages
                .get(&v_key)
                .or_else(|| self.sim_ui.cached_op_voltages.get(&lower))
                .copied();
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

pub(crate) fn format_dataset_status(dataset: &lunarwave::WaveformDataset) -> String {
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
    sch: &lunarschem_core::Schematic,
    conn: &crate::app::types::UiConnectivityCache,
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

pub(crate) const VIEW: PanelView<LunarSchemUi> = PanelView {
    document: LunarSchemUi::active_document_title,
    caption: |ui_state| status_word(&ui_state.sim_ui.status).to_owned(),
    header_lead,
    header_actions: |_, _, _| {},
    body,
};

fn status_word(status: &SimRunStatus) -> &'static str {
    match status {
        SimRunStatus::Idle => "Idle",
        SimRunStatus::Running { .. } => "Running",
        SimRunStatus::Completed { .. } => "Done",
        SimRunStatus::Failed { .. } => "Failed",
        SimRunStatus::Stopped { .. } => "Stopped",
    }
}

fn header_lead(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let font_size = egui::TextStyle::Button.resolve(ui.style()).size;
    if frame.width >= font_size * 20.0 + 60.0 {
        let color = match ui_state.sim_ui.status {
            SimRunStatus::Failed { .. } => frame.theme.danger,
            SimRunStatus::Running { .. } => frame.theme.accent,
            SimRunStatus::Stopped { .. } => frame.theme.warning,
            _ => frame.theme.text_muted,
        };
        ui.label(
            RichText::new(status_word(&ui_state.sim_ui.status))
                .small()
                .color(color),
        );
    }
}

/// Analysis settings, run controls, status and the log or deck, in one scroll.
fn body(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    ui_state.sync_sim_drafts_from_session();
    if ui_state.sim_ui.trtol == ui_state.sim_ui.trtol_shown {
        ui_state.show_trtol(ui_state.session.solver_in_effect().1);
    }
    egui::ScrollArea::vertical()
        .id_salt("sim_drawer_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            show_settings_and_status(ui_state, ui, frame.theme, frame.layout);
            show_log_or_deck(ui_state, ui, frame.theme, frame.layout);
        });
}

/// The integration method of a transient analysis.
fn show_method_row(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let kept = if ui_state.solver_saved_in_workspace() {
        "It is saved in the workspace file, for everyone who opens it."
    } else {
        "It is kept for this schematic until it is closed; in the desktop app, open a workspace to save it."
    };
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.label("Integration method:").on_hover_text(format!(
            "How ngspice steps a transient analysis. Trapezoidal is its default: accurate, and it keeps \
             real ringing. Gear suits switching circuits such as converters, where Trapezoidal may ring \
             or stop, but it damps real ringing too. {kept}",
        ));
        let methods = Segmented::new(Some(ui_state.session.solver_in_effect().0))
            .single_line()
            .options([
                (IntegrationMethod::Trapezoidal, "Trapezoidal"),
                (IntegrationMethod::Gear, "Gear"),
            ])
            .show(ui, theme);
        picked = methods.picked;
        for (method, button) in &methods.options {
            layout.register_rect(format!("sim.method.{}", method.id()), button.rect);
        }
    });
    if let Some(method) = picked
        && let Err(err) = ui_state.set_solver_option("method", method.id())
    {
        ui_state.report_error(err);
    }
}

fn show_settings_and_status(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let resolver = ui_state.session.resolver();
    let detected =
        crate::sim::analysis::detect_schematic_analysis(&ui_state.session.document, &resolver);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Schematic Analysis:").color(theme.text_muted));
        if let Some(dir) = &detected {
            ui.label(RichText::new(&dir.primary_line).monospace());
        } else {
            ui.label(RichText::new(".op (Auto default)").color(theme.text_muted));
        }
        let edit_btn = ui.small_button("Edit Simulation Command... [S]");
        layout.register_rect("sim.edit_directive", edit_btn.rect);
        if edit_btn.clicked() {
            ui_state.open_directive_dialog(None);
        }
    });

    if ui_state.sim_ui.mode != AnalysisMode::Auto {
        ui_state.sim_ui.show_override_controls = true;
    }
    let mut override_on =
        ui_state.sim_ui.show_override_controls || ui_state.sim_ui.mode != AnalysisMode::Auto;
    ui.horizontal(|ui| {
        if ui
            .checkbox(
                &mut override_on,
                "Temporary Override (ignore schematic directive)",
            )
            .changed()
        {
            ui_state.sim_ui.show_override_controls = override_on;
            if !override_on && ui_state.sim_ui.mode != AnalysisMode::Auto {
                ui_state.sim_ui.mode = AnalysisMode::Auto;
                let _ = ui_state.apply_sim_config_drafts();
            }
        }
    });

    if override_on {
        if ui_state.sim_ui.mode != AnalysisMode::Auto && detected.is_some() {
            ui.label(
                RichText::new("Override active: schematic directive is currently ignored.")
                    .small()
                    .color(theme.warning),
            );
        }
        // Analysis mode selector
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Mode:").color(theme.text_muted));
            let modes = Segmented::new(Some(ui_state.sim_ui.mode))
                .options(ALL_ANALYSIS_MODES.map(|mode| (mode, analysis_mode_label(mode))))
                .show(ui, theme);
            if let Some(mode) = modes.picked {
                ui_state.sim_ui.mode = mode;
                if mode == AnalysisMode::Auto {
                    ui_state.sim_ui.show_override_controls = false;
                }
                let _ = ui_state.apply_sim_config_drafts();
            }
            for (mode, _) in &modes.options {
                layout.register(format!(
                    "sim.mode.{}",
                    analysis_mode_label(*mode).trim_start_matches('.')
                ));
            }
        });
    }

    ui.add_space(4.0);
    match ui_state.sim_ui.mode {
        AnalysisMode::Auto => {}
        AnalysisMode::Op => {
            ui.label(
                RichText::new("Computes DC operating point (`.op`) node voltages.")
                    .small()
                    .color(theme.text_muted),
            );
        }
        AnalysisMode::Dc => {
            Form::new("sim_dc_grid").show(ui, |form| {
                form.text("Source:", &mut ui_state.sim_ui.dc_source);
                form.text("Start:", &mut ui_state.sim_ui.dc_start);
                form.text("Stop:", &mut ui_state.sim_ui.dc_stop);
                form.text("Step:", &mut ui_state.sim_ui.dc_step);
            });
        }
        AnalysisMode::Ac => {
            Form::new("sim_ac_grid").show(ui, |form| {
                form.row("Sweep:", |ui| {
                    let sweep = Segmented::new(Some(ui_state.sim_ui.ac_sweep))
                        .single_line()
                        .options([
                            (AcSweepKind::Dec, "dec"),
                            (AcSweepKind::Oct, "oct"),
                            (AcSweepKind::Lin, "lin"),
                        ])
                        .show(ui, theme);
                    if let Some(kind) = sweep.picked {
                        ui_state.sim_ui.ac_sweep = kind;
                    }
                });
                form.text("Points:", &mut ui_state.sim_ui.ac_points);
                form.text("f_start:", &mut ui_state.sim_ui.ac_fstart);
                form.text("f_stop:", &mut ui_state.sim_ui.ac_fstop);
            });
        }
        AnalysisMode::Tran => {
            Form::new("sim_tran_grid").show(ui, |form| {
                form.text("Step:", &mut ui_state.sim_ui.tran_step);
                form.text("Stop:", &mut ui_state.sim_ui.tran_stop);
                form.text("Start (opt):", &mut ui_state.sim_ui.tran_start);
                form.text("Max Step (opt):", &mut ui_state.sim_ui.tran_max_step);
                form.row("UIC:", |ui| {
                    ui.checkbox(&mut ui_state.sim_ui.tran_uic, "Use initial conditions")
                });
            });
        }
        AnalysisMode::Custom => {
            ui.label("Custom SPICE directives:");
            ui.add(
                egui::TextEdit::multiline(&mut ui_state.sim_ui.custom_directives)
                    .margin(crate::style::INPUT_MARGIN)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .code_editor(),
            )
            .accept_set_value(ui, &mut ui_state.sim_ui.custom_directives);
        }
    }

    ui.horizontal(|ui| {
        ui.label("Timeout (ms):");
        ui.add(
            egui::TextEdit::singleline(&mut ui_state.sim_ui.timeout_ms)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(72.0),
        )
        .accept_set_value(ui, &mut ui_state.sim_ui.timeout_ms);
        ui.label("trtol:").on_hover_text(
            "Advanced, and saved like the integration method. 7 is ngspice's default; 1 takes smaller \
             time steps, which is slower and may get a difficult start-up through.",
        );
        ui.add(
            egui::TextEdit::singleline(&mut ui_state.sim_ui.trtol)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(32.0),
        )
        .accept_set_value(ui, &mut ui_state.sim_ui.trtol);
        if ui.button("Apply").clicked()
            && let Err(err) = ui_state
                .apply_trtol_draft()
                .and_then(|()| ui_state.apply_sim_config_drafts())
        {
            ui_state.report_error(err);
        }
        layout.register("sim.drawer.apply");
    });

    show_method_row(ui_state, ui, theme, layout);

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
        &mut ui_state.sim_ui.one_way,
        "Replay Verilog and VHDL blocks from the last testbench run (one-way)",
    )
    .on_hover_text(
        "For setups that cannot step the blocks with the analog circuit: run the block's \
         testbench first, and its recorded outputs drive the analog nets as voltage sources",
    );
    layout.register("sim.one_way");

    ui.checkbox(
        &mut ui_state.sim_ui.show_unnamed_op_badges,
        "Show unnamed #netN OP badges",
    );
    layout.register("sim.show_unnamed_op");

    ui.checkbox(
        &mut ui_state.auto_fit_on_sim,
        with_keys("Auto-fit schematic on Run", "F5"),
    );
    layout.register("sim.auto_fit_on_sim");

    crate::sim::corners::show_corners_section(ui_state, ui, theme, layout);

    crate::sim::web::show_web_sim_backend_controls(ui_state, ui, theme, layout, "sim");

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let is_running = matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. });
        if is_running {
            if UiButton::new()
                .icon(IconId::Stop)
                .label("Stop")
                .variant(ButtonVariant::Danger)
                .selected(true)
                .show(ui, theme)
                .clicked()
            {
                ui_state.cancel_running_sim();
            }
            layout.register("sim.stop");
        } else {
            let run = icon_label_button(
                ui,
                IconId::Play,
                &with_keys("Run", "F5"),
                false,
                theme.accent,
            );
            if run.clicked() {
                ui_state.trigger_run_sim();
            }
            layout.register_rect("sim.run", run.rect);
        }

        if icon_label_button(
            ui,
            IconId::Upload,
            "Import waveforms",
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

        if ui_state.session.sim_dataset().is_some() && ui.small_button("Clear").clicked() {
            let _ = ui_state.session.execute("sim.clear", &Value::Null);
            ui_state.sim_ui.status = SimRunStatus::Idle;
            ui_state.sim_ui.cached_op_rev = None;
            ui_state.waveform_ui.panes.clear();
        }
        layout.register("sim.clear");
    });

    ui.separator();
    let mut add_corner = false;
    match &ui_state.sim_ui.status {
        SimRunStatus::Idle => {
            ui.label(
                RichText::new("Status: Idle")
                    .small()
                    .color(theme.text_muted),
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
            let dur = duration_ms.map_or_else(String::new, |ms| format!(" in {ms} ms"));
            ui.label(
                RichText::new(format!("Status: {summary}{dur}"))
                    .small()
                    .color(theme.text_primary),
            );
        }
        SimRunStatus::Stopped { summary } => {
            ui.label(
                RichText::new(format!("Status: {summary}"))
                    .small()
                    .color(theme.warning),
            );
        }
        SimRunStatus::Failed { message } => {
            ui.label(
                RichText::new(format!("Error: {message}"))
                    .small()
                    .color(theme.danger),
            );
            if let Some(link) = ui_state.docs.link_for(message) {
                let link = link.show(ui, theme);
                layout.register_rect("sim.docs", link.rect);
            }
            if message.contains(lunarschem_engine::NO_MODELS)
                && ui_state.sim_ui.corner_part.is_some()
                // The part belongs in the top schematic.
                && ui_state.session.hier_path().is_empty()
            {
                let add = UiButton::new().label(ADD_CORNER);
                let add = add.variant(ButtonVariant::Secondary).show(ui, theme);
                layout.register_rect("sim.add_corner", add.rect);
                add_corner = add.clicked();
            }
        }
    }

    if add_corner {
        ui_state.add_corner_part();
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
        // Both off is allowed: pressing the shown preview again hides it.
        let shown = if ui_state.sim_ui.show_log_preview {
            Some(SimPreview::Log)
        } else if ui_state.sim_ui.show_deck_preview {
            Some(SimPreview::Deck)
        } else {
            None
        };
        let tabs = Segmented::new(shown)
            .single_line()
            .options([
                (SimPreview::Log, "ngspice Log"),
                (SimPreview::Deck, "Prepared Deck"),
            ])
            .show(ui, theme);
        if let Some(picked) = tabs.picked {
            let next = (shown != Some(picked)).then_some(picked);
            ui_state.sim_ui.show_log_preview = next == Some(SimPreview::Log);
            ui_state.sim_ui.show_deck_preview = next == Some(SimPreview::Deck);
        }
        for (tab, resp) in &tabs.options {
            let id = match tab {
                SimPreview::Log => "sim.drawer.tab.log",
                SimPreview::Deck => "sim.drawer.tab.deck",
            };
            layout.register_rect(id, resp.rect);
        }
    });
}

/// Shortest the log or deck preview gets.
const LOG_MIN_HEIGHT: f32 = 170.0;

/// The text preview takes the height left in view and grows with its content.
fn show_log_or_deck(
    ui_state: &LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let (text, id, missing) = if ui_state.sim_ui.show_log_preview {
        (
            ui_state.session.sim_last_log(),
            "sim_drawer_log_text",
            with_keys("No ngspice log yet — run simulation", "F5") + ".",
        )
    } else if ui_state.sim_ui.show_deck_preview {
        (
            ui_state
                .sim_ui
                .last_prepared_deck
                .as_deref()
                .or_else(|| ui_state.session.sim_last_deck()),
            "sim_drawer_deck_text",
            with_keys("No prepared SPICE deck yet — run simulation", "F5") + ".",
        )
    } else {
        return;
    };
    let Some(text) = text else {
        let empty = ui.label(RichText::new(missing).small().color(theme.text_muted));
        layout.register_rect("sim.preview", empty.rect);
        return;
    };
    let visible = ui.clip_rect().bottom() - ui.cursor().top() - 20.0;
    // At least about ten lines: the card scrolls to show them in a low window.
    let height = visible.clamp(LOG_MIN_HEIGHT, 2400.0);
    let preview = CodeView::new(id, code_font_id(ui))
        .height(height)
        .show_read_only(ui, theme, text, None);
    layout.register_rect("sim.preview", preview.response.rect);
}

/// Which text the simulation panel previews under its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SimPreview {
    Log,
    Deck,
}
