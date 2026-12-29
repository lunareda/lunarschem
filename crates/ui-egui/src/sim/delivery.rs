// SPDX-License-Identifier: GPL-3.0-or-later
//! What a run's results, imported waveform files and probes do to one document
//! tab, shown or not.
//!
//! Everything here works on a [`SimTab`], so a run that finishes in a
//! background tab goes the same way as one in front of the user. Anything on
//! screen (panels, the canvas view, the error toast) is left to the caller.

use super::panel::LiveResults;
use std::io::BufRead;

use lunarschem_engine::{LongDone, Session, base64, place_corner_part};
use lunarschem_sim::{RawLoadOptions, broken_off};
use lunarwave::resolve_trace_signal;
use serde_json::{Value, json};

use crate::app::host_keys::with_keys;
use crate::app::notices::{PROBE_SLOT, RESULTS_READY};
use crate::app::tabs::{PlatformRequest, TabSlot};
use crate::app::types::{ActiveTool, SimDelivery, SimRunStatus};
use crate::app::{AppView, LunarSchemUi};
use crate::canvas::probe::ProbeRequest;
use crate::components::toast::{Severity, ToastStack};
use crate::sim::corners::{ActiveCornerRun, PendingCornerRun, RunKind, corner_stem_from_filename};
use crate::sim::failure::ADD_CORNER;
use crate::sim::panel::{SimUiState, format_dataset_status};
use crate::sim::sheet_names::in_results;
use crate::waveform::state::WaveformUiState;

/// Why nothing of a sheet above the simulated one can be plotted.
fn other_sheet() -> String {
    let run = with_keys("Run the simulation here", "F5");
    format!("The results are of a sheet inside this one. {run} to plot this sheet.")
}

/// The parts of one tab that simulating it changes.
///
/// A struct of `&mut` borrows: it points either at the live fields of
/// [`LunarSchemUi`] or at a parked tab, and the methods cannot tell which.
pub(crate) struct SimTab<'a> {
    pub(super) id: u64,
    pub(super) session: &'a mut Session,
    pub(crate) sim_ui: &'a mut SimUiState,
    pub(crate) waveform_ui: &'a mut WaveformUiState,
    selected_net: &'a mut Option<String>,
    pub(super) next_run_id: &'a mut u64,
    pub(super) requests: &'a mut Vec<PlatformRequest>,
    toasts: &'a mut ToastStack,
    parallel_runs: usize,
}

/// How far a delivered result took its run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunStep {
    /// Not the run this tab is waiting for.
    Stale,
    /// The run is over; its corner queue is dropped.
    Failed(String),
    /// A corner was loaded and the next one started.
    NextCorner,
    /// The last result is loaded.
    Finished,
    /// The last result is loaded, and ngspice broke off a run before its end, for this reason.
    BrokenOff(String),
}

impl LunarSchemUi {
    /// The tab `tab_id`, if it is still open.
    pub(crate) fn sim_tab(&mut self, tab_id: u64) -> Option<SimTab<'_>> {
        let next_run_id = &mut self.next_sim_run_id;
        let requests = &mut self.platform_requests;
        let toasts = &mut self.toasts;
        let parallel_runs = self.parallel_runs;
        if tab_id == self.active_tab_id {
            return Some(SimTab {
                id: tab_id,
                session: &mut self.session,
                sim_ui: &mut self.sim_ui,
                waveform_ui: &mut self.waveform_ui,
                selected_net: &mut self.selected_net,
                next_run_id,
                requests,
                toasts,
                parallel_runs,
            });
        }
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot
                && tab.id == tab_id
            {
                return Some(SimTab {
                    id: tab_id,
                    session: &mut tab.session,
                    sim_ui: &mut tab.sim_ui,
                    waveform_ui: &mut tab.waveform_ui,
                    selected_net: &mut tab.selected_net,
                    next_run_id,
                    requests,
                    toasts,
                    parallel_runs,
                });
            }
        }
        // A waveform file's tab only ever has files loaded into it.
        let wave = self
            .file_tabs
            .iter_mut()
            .find(|tab| tab.id == tab_id)?
            .wave_mut()?;
        Some(SimTab {
            id: tab_id,
            session: &mut wave.session,
            sim_ui: &mut wave.sim_ui,
            waveform_ui: &mut wave.waveform_ui,
            selected_net: &mut self.selected_net,
            next_run_id,
            requests,
            toasts,
            parallel_runs,
        })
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
        if self.is_model_test_run(run_id) {
            self.finish_model_test(outcome);
            return;
        }
        let active = self.active_tab_id == tab_id;
        if active {
            // A replaced document takes its run with it.
            self.sync_document_generation();
        }
        let Some(mut tab) = self.sim_tab(tab_id) else {
            return;
        };
        let step = tab.deliver(run_id, outcome);
        if !active {
            tab.finish_in_background(&step);
            return;
        }
        match step {
            RunStep::Stale => {}
            RunStep::Failed(message) => self.report_error(message),
            RunStep::BrokenOff(message) => {
                // What was computed until then often shows why.
                self.finish_loaded_dataset();
                self.report_error(message);
            }
            RunStep::NextCorner => {
                self.clear_error();
                let has_plot = self
                    .session
                    .sim_dataset()
                    .is_some_and(|ds| ds.plots.iter().any(|p| p.point_count() > 1));
                if has_plot {
                    self.open_waveforms_for_results();
                }
            }
            RunStep::Finished => {
                self.clear_error();
                self.finish_loaded_dataset();
                self.probe_after_run();
            }
        }
    }

    /// Show what run `run_id` has computed so far. Of several corners or circuits, whose results
    /// are laid over each other, only the first is drawn live: the later ones are added as they
    /// finish.
    pub fn deliver_sim_preview(&mut self, run_id: u64, tab_id: u64, results: LiveResults) {
        // A run in a tab that is not in front shows when it finishes.
        if self.active_tab_id != tab_id
            || self.sim_ui.active_run_id != Some(run_id)
            || self.sim_ui.active_corner.as_ref().is_some_and(|c| c.append)
            || self.sim_ui.document_generation != self.session.document_generation()
        {
            return;
        }
        let first = self.sim_ui.preview.is_none();
        self.sim_ui.preview = Some(results);
        if first {
            self.open_waveforms_for_results();
        }
    }

    /// Take everything that run `run_id` had computed when it ended early. After Stop it is shown at
    /// once, and the view stays as it is. At the time limit it waits for the run's answer.
    pub fn deliver_stopped_results(&mut self, run_id: u64, tab_id: u64, results: LiveResults) {
        let Some(tab) = self.sim_tab(tab_id) else {
            return;
        };
        if tab.sim_ui.active_run_id == Some(run_id) {
            tab.sim_ui.at_limit = Some(results);
            return;
        }
        if tab.sim_ui.complete_stopped(tab.session, run_id, results)
            && let Some(dataset) = tab.session.sim_dataset()
        {
            // As for results that still arrive, which leave the zoom and the cursors alone.
            let live = std::mem::replace(&mut tab.waveform_ui.extras.live, true);
            tab.waveform_ui
                .reconcile_dataset(dataset, tab.session.revision());
            tab.waveform_ui.extras.live = live;
        }
    }

    /// Show that another program, such as `lunarschem-cli connect`, started `command_id` in the document in
    /// front, when that is a simulation. Returns the run's id, by which Stop names it.
    pub fn begin_outside_run(&mut self, command_id: &str) -> u64 {
        let run_id = self.take_sim_run_id();
        let simulates = matches!(
            command_id,
            "sim.run" | "sim.corners.run" | "verify.pex.simulate"
        );
        // The user's own run keeps its place.
        if simulates && self.sim_ui.active_run_id.is_none() {
            self.sim_ui.active_run_id = Some(run_id);
            self.sim_ui.status = SimRunStatus::Running {
                run_id,
                summary: "for another program".to_owned(),
            };
        }
        run_id
    }

    /// Keep the results of run `run_id` in the document it was started for, and give the answer for the
    /// program that asked.
    ///
    /// # Errors
    /// The command failed, or its document was closed.
    pub fn finish_outside_run(
        &mut self,
        tab_id: u64,
        run_id: u64,
        done: LongDone,
    ) -> Result<Value, String> {
        let session = self
            .tab_session_mut(tab_id)
            .ok_or("the document that the command ran for was closed")?;
        let answer = done.finish(session).map_err(|e| e.to_string());
        if let Some(tab) = self.sim_tab(tab_id)
            && tab.sim_ui.active_run_id == Some(run_id)
        {
            tab.sim_ui.active_run_id = None;
            let log = answer.as_ref().ok().and_then(|value| value["log"].as_str());
            tab.sim_ui.status = match (&answer, log.and_then(broken_off)) {
                (Ok(_), Some(message)) => SimRunStatus::Failed { message },
                (Ok(value), None) => SimRunStatus::Completed {
                    summary: "Simulated for another program".to_owned(),
                    duration_ms: value.get("duration_ms").and_then(Value::as_u64),
                },
                (Err(message), _) => SimRunStatus::Failed {
                    message: super::failure::failure_summary(message),
                },
            };
        }
        answer
    }

    /// Ready to click nets once a run with waveforms ends (issue #21), unless the user is in
    /// the middle of another tool. Only the shown tab gets here, so a tab the user switched
    /// away from, or to, during a slow run is left alone.
    fn probe_after_run(&mut self) {
        let has_plot = self
            .session
            .sim_dataset()
            .is_some_and(|ds| ds.plots.iter().any(|p| p.point_count() > 1));
        if self.probe_after_sim && has_plot && self.active_tool == ActiveTool::Select {
            self.set_tool(ActiveTool::Probe);
        }
    }

    /// Load an external waveform file's bytes (`.raw`, `.vcd` or `.fst`, told apart by
    /// `file_name` or the bytes) into the active tab and open the Waveform Viewer.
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
        self.deliver_raw_import_to(self.active_tab_id, file_name, bytes, append, corner);
    }

    /// Stream an external `.raw` file into the active tab.
    pub fn deliver_raw_stream<R: BufRead>(
        &mut self,
        file_name: &str,
        reader: R,
        append: bool,
        corner: Option<String>,
    ) {
        self.deliver_raw_stream_to(self.active_tab_id, file_name, reader, append, corner);
    }

    /// Load waveform file bytes (`.raw`, `.vcd` or `.fst`) into the tab that asked for them,
    /// shown or not, through `wave.load`.
    /// Ignored if that tab has been closed.
    pub fn deliver_raw_import_to(
        &mut self,
        tab_id: u64,
        file_name: &str,
        bytes: &[u8],
        append: bool,
        corner: Option<String>,
    ) {
        self.import_raw(tab_id, |tab| {
            let corner = corner_label(file_name, append, corner);
            let mut params = json!({
                "bytes_base64": base64::encode(bytes),
                "name": file_name,
                "log": format!("Imported {file_name}"),
                "append": append,
            });
            if let Some(c) = corner
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("corner".to_owned(), json!(c));
            }
            match tab.session.execute("wave.load", &params) {
                Ok(_) => tab.imported(file_name, append, "Loaded"),
                Err(err) => RunStep::Failed(format!("Failed to import `{file_name}`: {err}")),
            }
        });
    }

    /// Load the VCD or FST file at `path` into the tab that asked for it, through `wave.load`.
    /// A desktop host uses this for files it does not stream (`.raw` files are streamed with
    /// [`Self::deliver_raw_stream_to`]). Ignored if that tab has been closed.
    pub fn deliver_wave_path_to(&mut self, tab_id: u64, path: &str, append: bool) {
        let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned();
        self.import_raw(tab_id, |tab| {
            let mut params = json!({
                "path": path,
                "name": file_name,
                "log": format!("Imported {file_name}"),
                "append": append,
            });
            if let Some(c) = corner_label(&file_name, append, None)
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("corner".to_owned(), json!(c));
            }
            match tab.session.execute("wave.load", &params) {
                Ok(_) => tab.imported(&file_name, append, "Loaded"),
                Err(err) => RunStep::Failed(format!("Failed to import `{file_name}`: {err}")),
            }
        });
    }

    /// Like [`Self::deliver_raw_import_to`] from any bounded [`BufRead`] source,
    /// using online min-max envelope decimation when the dataset is large.
    pub fn deliver_raw_stream_to<R: BufRead>(
        &mut self,
        tab_id: u64,
        file_name: &str,
        reader: R,
        append: bool,
        corner: Option<String>,
    ) {
        self.import_raw(tab_id, |tab| {
            let mut opts = RawLoadOptions::streaming_default();
            opts.corner_label = corner_label(file_name, append, corner);
            let log = Some(format!("Imported {file_name}"));
            match tab.session.load_raw_reader(reader, &opts, append, log) {
                Ok(_) => tab.imported(file_name, append, "Streamed"),
                Err(err) => RunStep::Failed(format!("Failed to stream `{file_name}`: {err}")),
            }
        });
    }

    fn import_raw(&mut self, tab_id: u64, load: impl FnOnce(&mut SimTab<'_>) -> RunStep) {
        let active = self.active_tab_id == tab_id;
        if active {
            self.sync_document_generation();
        }
        let Some(mut tab) = self.sim_tab(tab_id) else {
            return;
        };
        if !active {
            tab.sync_generation();
        }
        let step = load(&mut tab);
        if self.file_tab(tab_id).is_some() {
            // An error of another file opened with this one stays.
            if let RunStep::Failed(message) = step {
                self.report_error(message);
            }
            return;
        }
        if !active {
            let Some(mut tab) = self.sim_tab(tab_id) else {
                return;
            };
            tab.finish_in_background(&step);
            return;
        }
        match step {
            RunStep::Failed(message) => self.report_error(message),
            RunStep::Finished => {
                self.clear_error();
                self.finish_loaded_dataset();
                // Opened from the Start page: show it.
                self.view = AppView::Workspace;
                self.open_waveforms_for_results();
            }
            RunStep::Stale | RunStep::NextCorner | RunStep::BrokenOff(_) => {}
        }
    }
}

impl SimTab<'_> {
    /// Forget what belonged to a replaced document, before loading into it.
    fn sync_generation(&mut self) {
        let generation = self.session.document_generation();
        if self.sim_ui.document_generation == generation {
            return;
        }
        self.requests.extend(self.sim_ui.take_running());
        *self.sim_ui = SimUiState {
            document_generation: generation,
            synced_config_rev: Some(self.session.revision()),
            ..SimUiState::default()
        };
        *self.waveform_ui = WaveformUiState::default();
        self.toasts.clear_scope(self.id);
    }

    /// Note a loaded `.raw` file.
    fn imported(&mut self, file_name: &str, append: bool, verb: &str) -> RunStep {
        let points = self
            .session
            .sim_dataset()
            .and_then(|d| d.plots.last())
            .map_or(0, |p| p.point_count());
        let verb = if append { "Overlaid" } else { verb };
        self.sim_ui.status = SimRunStatus::Completed {
            summary: format!("{verb} {file_name} ({points} pts)"),
            duration_ms: None,
        };
        self.sim_ui.cached_op_rev = None;
        if let Some(ds) = self.session.sim_dataset() {
            self.waveform_ui
                .reconcile_dataset(ds, self.session.revision());
        }
        RunStep::Finished
    }

    /// Start one corner of a sweep on this tab.
    pub(crate) fn dispatch_corner(
        &mut self,
        pending: PendingCornerRun,
        append: bool,
        index_1based: usize,
        total: usize,
    ) {
        let sent = pending.run_id;
        let run_id = sent.unwrap_or_else(|| self.take_run_id());
        self.sim_ui.active_run_id = Some(run_id);
        if index_1based == 1 {
            self.sim_ui.run_of = Some(self.session.simulated_now());
        }
        self.sim_ui.last_prepared_deck = Some(pending.deck.clone());
        self.sim_ui.status = SimRunStatus::Running {
            run_id,
            summary: match &pending.kind {
                RunKind::Corner => {
                    format!("Corner {index_1based}/{total} ({})", pending.corner)
                }
                RunKind::Circuit => format!("{index_1based}/{total} ({})", pending.corner),
                RunKind::Single => "with parasitics".to_owned(),
            },
        };
        self.sim_ui.active_corner = Some(ActiveCornerRun {
            corner: pending.corner,
            append,
            index_1based,
            total,
            kind: pending.kind,
            with_layouts: pending.with_layouts,
        });
        if sent.is_none() {
            self.requests.push(PlatformRequest::RunSimulation {
                run_id,
                tab_id: self.id,
                deck: pending.deck,
                timeout_ms: pending.timeout_ms,
                working_dir: pending.working_dir,
                spiceinit: pending.spiceinit,
                spiceinit_wasm: pending.spiceinit_wasm,
                cosim: pending.cosim,
            });
        }
        self.send_ahead();
    }

    fn take_run_id(&mut self) -> u64 {
        let run_id = *self.next_run_id;
        *self.next_run_id = run_id.saturating_add(1);
        run_id
    }

    /// Ask the host to run queued runs before their turn, as many as it takes side by side.
    /// Runs that build digital blocks share a cache, and stay one by one.
    fn send_ahead(&mut self) {
        for index in 0..self.parallel_runs.saturating_sub(1) {
            let run_id = *self.next_run_id;
            let Some(run) = self.sim_ui.corner_queue.get_mut(index) else {
                break;
            };
            if run.run_id.is_some() || run.cosim.is_some() {
                continue;
            }
            run.run_id = Some(run_id);
            self.requests.push(PlatformRequest::RunSimulation {
                run_id,
                tab_id: self.id,
                deck: run.deck.clone(),
                timeout_ms: run.timeout_ms,
                working_dir: run.working_dir.clone(),
                spiceinit: run.spiceinit.clone(),
                spiceinit_wasm: run.spiceinit_wasm.clone(),
                cosim: None,
            });
            self.take_run_id();
        }
    }

    fn deliver(&mut self, run_id: u64, outcome: Result<SimDelivery, String>) -> RunStep {
        if self.sim_ui.active_run_id != Some(run_id) {
            // A run sent ahead of its turn: kept until the ones before it are loaded.
            if let Some(run) = self
                .sim_ui
                .corner_queue
                .iter_mut()
                .find(|run| run.run_id == Some(run_id))
            {
                run.early = Some(Box::new(outcome));
            }
            return RunStep::Stale;
        }
        self.sim_ui.active_run_id = None;
        self.sim_ui.preview = None;
        let at_limit = self.sim_ui.at_limit.take();
        let corner = self.sim_ui.active_corner.take();
        if self.sim_ui.document_generation != self.session.document_generation() {
            // The rest is reset when the tab is next shown.
            self.requests.extend(self.sim_ui.drop_queue());
            self.sim_ui.pending_probes.clear();
            self.sim_ui.status = SimRunStatus::Idle;
            return RunStep::Stale;
        }
        let delivery = match outcome {
            Ok(delivery) => delivery,
            Err(msg) => {
                // The status gets the reason; Setup & Log keeps all of it.
                let mut summary = super::failure::failure_summary(&msg);
                let deck = self.sim_ui.last_prepared_deck.as_deref().unwrap_or("");
                let corner_part = self.session.missing_corner_part(deck);
                if let Some(hint) = place_corner_part(corner_part.as_deref(), &msg) {
                    summary = format!("{hint}, or press \"{ADD_CORNER}\" in Setup & Log.");
                }
                self.sim_ui.corner_part = corner_part;
                // A run laid over others does not take their place.
                let replaces = corner.as_ref().is_none_or(|c| !c.append);
                let with_layouts = corner.as_ref().is_some_and(|c| c.with_layouts);
                let kept = at_limit.filter(|_| replaces).is_some_and(|all| {
                    self.sim_ui
                        .keep_part(self.session, run_id, all, with_layouts, true)
                });
                self.session.record_failed_run_log(msg);
                let failed = self.fail(match corner {
                    Some(c) if c.kind == RunKind::Corner => {
                        format!("Corner `{}` failed: {summary}", c.corner)
                    }
                    Some(c) if c.kind == RunKind::Circuit => {
                        format!("The run of the {} failed: {summary}", c.corner)
                    }
                    _ => summary,
                });
                return match failed {
                    RunStep::Failed(message) if kept => RunStep::BrokenOff(message),
                    step => step,
                };
            }
        };
        let mut params = json!({
            "raw_base64": base64::encode(&delivery.raw_bytes),
            "log": delivery.log,
        });
        if let Some(vcd) = &delivery.digital_vcd
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("vcd_base64".to_owned(), json!(base64::encode(vcd)));
        }
        if let Some(c) = &corner
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("append".to_owned(), json!(c.append));
            obj.insert("prepared".to_owned(), json!(c.with_layouts));
            if !c.corner.is_empty() {
                obj.insert("corner".to_owned(), json!(c.corner));
            }
        }
        let prev_x_bounds = self.session.sim_dataset().and_then(|ds| {
            let plot = ds
                .plots
                .get(self.waveform_ui.active_plot_idx)
                .or_else(|| ds.plots.last())?;
            let xs = plot.x_values()?;
            Some((*xs.first()?, *xs.last()?))
        });
        if let Err(err) = self.session.execute("sim.load_raw", &params) {
            return self.fail(format!("failed to parse simulation output: {err}"));
        }
        let first = corner.as_ref().is_none_or(|c| !c.append);
        if first {
            self.sim_ui.broken_off = None;
        }
        if let Some(why) = broken_off(&delivery.log)
            && self.sim_ui.broken_off.is_none()
        {
            self.sim_ui.broken_off = Some(match &corner {
                Some(c) if !c.corner.is_empty() => format!("{}: {why}", c.corner),
                _ => why,
            });
        }
        // Another sheet can be open by now, or this one edited.
        if let Some(at) = self.sim_ui.run_of.clone() {
            self.session.results_are_of(at);
        }
        let new_x_bounds = self.session.sim_dataset().and_then(|ds| {
            let plot = ds
                .plots
                .get(self.waveform_ui.active_plot_idx)
                .or_else(|| ds.plots.last())?;
            let xs = plot.x_values()?;
            Some((*xs.first()?, *xs.last()?))
        });
        let sweep_changed = match (prev_x_bounds, new_x_bounds) {
            (Some((p0, p1)), Some((n0, n1))) => {
                let tol = (p1 - p0).abs().max((n1 - n0).abs()).max(1e-18) * 1e-2;
                (p0 - n0).abs() > tol || (p1 - n1).abs() > tol
            }
            _ => false,
        };
        if corner.as_ref().is_none_or(|c| !c.append) && sweep_changed {
            self.waveform_ui.x_range = None;
            self.waveform_ui.clear_history();
        }
        self.sim_ui.cached_op_rev = None;
        // A run laid over others is finished data: the view is not told to hold still for it,
        // which would leave it unticked after the first one was drawn live.
        if corner.as_ref().is_some_and(|c| c.append) {
            self.waveform_ui.extras.live = false;
        }
        if let Some(ds) = self.session.sim_dataset() {
            self.waveform_ui
                .reconcile_dataset(ds, self.session.revision());
        }
        if let Some(c) = &corner
            && let Some(mut next) = self.sim_ui.corner_queue.pop_front()
        {
            let early = next.early.take();
            let next_id = next.run_id;
            self.dispatch_corner(next, true, c.index_1based + 1, c.total);
            // It may have answered already.
            if let (Some(next_id), Some(outcome)) = (next_id, early) {
                return self.deliver(next_id, *outcome);
            }
            return RunStep::NextCorner;
        }
        if let Some(message) = self.sim_ui.broken_off.take() {
            self.sim_ui.status = SimRunStatus::Failed {
                message: message.clone(),
            };
            return RunStep::BrokenOff(message);
        }
        let summary = match corner {
            Some(c) if c.kind == RunKind::Corner => format!("Completed {} corners", c.total),
            _ => self
                .session
                .sim_dataset()
                .map_or_else(|| "completed".to_owned(), format_dataset_status),
        };
        self.sim_ui.status = SimRunStatus::Completed {
            summary,
            duration_ms: delivery.duration_ms,
        };
        RunStep::Finished
    }

    pub(super) fn fail(&mut self, message: String) -> RunStep {
        self.requests.extend(self.sim_ui.drop_queue());
        self.sim_ui.status = SimRunStatus::Failed {
            message: message.clone(),
        };
        RunStep::Failed(message)
    }

    fn notify(&mut self, severity: Severity, text: impl Into<String>) {
        self.toasts.push_in(self.id, PROBE_SLOT, severity, text);
    }

    /// Leave a notice and the queued traces for when the user gets to the tab.
    pub(super) fn finish_in_background(&mut self, step: &RunStep) {
        match step {
            RunStep::Stale | RunStep::NextCorner => {}
            RunStep::Failed(message) | RunStep::BrokenOff(message) => {
                self.notify(Severity::Warning, message.clone());
            }
            RunStep::Finished => {
                self.notify(Severity::Success, RESULTS_READY);
                for (sheet, req) in std::mem::take(&mut self.sim_ui.pending_probes) {
                    if let Err(message) = self.probe(req, &sheet, false) {
                        self.notify(Severity::Warning, message);
                    }
                }
            }
        }
    }

    /// Carry out a probe. `toggle` removes a trace already plotted; otherwise
    /// it is only added, so that clicking a net never removes it unseen.
    ///
    /// `sheet` is the path of the sheet it was asked on.
    ///
    /// Returns the name of the plotted signal, or why nothing was plotted.
    pub(crate) fn probe(
        &mut self,
        req: ProbeRequest,
        sheet: &str,
        toggle: bool,
    ) -> Result<Option<String>, String> {
        if let ProbeRequest::Voltage { net, .. } | ProbeRequest::Differential { net_a: net, .. } =
            &req
            && self.session.hier_path() == sheet
        {
            *self.selected_net = Some(net.clone());
        }
        if self.session.sim_dataset().is_none() {
            let label = match &req {
                ProbeRequest::Voltage { net, .. } => format!("V({net})"),
                ProbeRequest::Differential { net_a, net_b, .. } => format!("V({net_a}, {net_b})"),
                ProbeRequest::Current { label, .. } | ProbeRequest::Power { label, .. } => {
                    label.clone()
                }
            };
            self.queue(sheet, req);
            return Err(format!(
                "Queued probe {label} — {} to display waveform.",
                with_keys("run simulation", "F5")
            ));
        }
        let last = self.sim_ui.sheet_signals.take();
        let names = self.session.sheet_signals(sheet, last);
        let names = &*self.sim_ui.sheet_signals.insert(names);
        let named = |text: &str| in_results(text, names).ok_or(other_sheet());
        match &req {
            ProbeRequest::Voltage { net, new_pane } => {
                let net = names.net(net).ok_or(other_sheet())?;
                self.probe_voltage(&net, *new_pane, toggle)
            }
            ProbeRequest::Differential {
                net_a,
                net_b,
                new_pane,
            } => {
                let expr = named(&format!("v({net_a}) - v({net_b})"))?;
                let label = named(&format!("V({net_a}, {net_b})"))?;
                self.probe_expression(&expr, &label, *new_pane, false, toggle)
            }
            ProbeRequest::Current {
                expr,
                label,
                new_pane,
            }
            | ProbeRequest::Power {
                expr,
                label,
                new_pane,
            } => {
                let (expr, label) = (named(expr)?, named(label)?);
                self.probe_expression(&expr, &label, *new_pane, true, toggle)
            }
        }
    }

    fn plot(&mut self, expr: &str, label: Option<&str>, new_pane: bool, toggle: bool) {
        if toggle {
            self.waveform_ui
                .toggle_trace_with_label(expr, label, new_pane);
        } else {
            self.waveform_ui.add_trace_with_label(expr, label, new_pane);
        }
    }

    /// Keep a probe asked for on `sheet` for the next results, once.
    fn queue(&mut self, sheet: &str, req: ProbeRequest) {
        let probe = (sheet.to_owned(), req);
        if !self.sim_ui.pending_probes.contains(&probe) {
            self.sim_ui.pending_probes.push(probe);
        }
    }

    fn probe_expression(
        &mut self,
        expr: &str,
        label: &str,
        new_pane: bool,
        requires_currents: bool,
        toggle: bool,
    ) -> Result<Option<String>, String> {
        let Some(dataset) = self.session.sim_dataset() else {
            return Ok(None);
        };
        let plot_idx = self
            .waveform_ui
            .active_plot_idx
            .min(dataset.plots.len().saturating_sub(1));
        let Some(plot) = dataset.plots.get(plot_idx) else {
            return Ok(None);
        };
        // A PDK transistor is a subcircuit: its currents are saved under the device inside it.
        let mapped = if requires_currents {
            super::device_currents::map_device_currents(plot, expr)
        } else {
            expr.to_owned()
        };
        if let Err(err) = resolve_trace_signal(plot, &mapped) {
            return Err(
                if requires_currents && !super::device_currents::has_device_currents(plot) {
                    format!(
                        "Unable to plot {label} (`{expr}`): {err}. Enable \"Save device currents (.option savecurrents)\" in Setup & Log and {}.",
                        with_keys("re-run", "F5")
                    )
                } else {
                    format!("Unable to plot {label} (`{expr}`): {err}.")
                },
            );
        }
        self.plot(&mapped, Some(label), new_pane, toggle);
        Ok(Some(label.to_owned()))
    }

    fn probe_voltage(
        &mut self,
        net_name: &str,
        new_pane: bool,
        toggle: bool,
    ) -> Result<Option<String>, String> {
        let Some(dataset) = self.session.sim_dataset() else {
            return Ok(None);
        };
        let plot_idx = self
            .waveform_ui
            .active_plot_idx
            .min(dataset.plots.len().saturating_sub(1));
        let Some(plot) = dataset.plots.get(plot_idx) else {
            return Ok(None);
        };
        let v_target = format!("v({net_name})");
        let matched = plot
            .signals
            .iter()
            .find(|s| {
                s.name.eq_ignore_ascii_case(&v_target) || s.name.eq_ignore_ascii_case(net_name)
            })
            .map(|s| s.name.clone());
        let Some(signal) = matched else {
            if net_name == "0" || net_name.eq_ignore_ascii_case("gnd") {
                return Err("This is ground: always 0 V, so there is nothing to plot.".to_owned());
            }
            return Err(format!(
                "Signal V({net_name}) not found in plot `{}` (saved nodes: {}).",
                plot.plot_name,
                plot.signals.len().saturating_sub(1)
            ));
        };
        self.plot(&signal, None, new_pane, toggle);
        Ok(Some(signal))
    }
}

/// An overlay is labelled after its file unless told otherwise.
fn corner_label(file_name: &str, append: bool, corner: Option<String>) -> Option<String> {
    corner.or_else(|| append.then(|| corner_stem_from_filename(file_name)))
}
