// SPDX-License-Identifier: GPL-3.0-or-later
//! Which circuit Run simulates: the schematic, the cells as they are in their layouts, or both
//! (ADR 0044).
//!
//! The choice is kept for each testbench. A run with layouts first asks the host to extract what is
//! missing, one cell after the other, with the same requests as the Layout Checks panel. Then the decks of
//! `verify.pex.decks` run one after the other, the way corners do.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use lunarlayout_verify::VerifyError;
use lunarschem_engine::{Circuit, EngineError, LayoutCell, VerifyDone};
use lunarschem_script::RunChoice;
use lunarschem_sim::PrepareDiagnostic;
use serde_json::{Map, Value, json};

use crate::app::LunarSchemUi;
use crate::app::tabs::{PlatformRequest, file_name_from_path};
use crate::app::types::{CosimPlan, SimRunStatus};
use crate::canvas::probe::is_hierarchical_block;
use crate::layout_checks::actions::{CHECKS_NEED_BRIDGE, PreparedCheck};
use crate::layout_checks::state::Verdict;
use crate::sim::corners::{PendingCornerRun, RunKind};
use crate::sim::delivery::{RunStep, SimTab};
use crate::sim::panel::SimUiState;

/// Extractions for a run count from here, so that their ids are never those of a check of the panel.
const FIRST_EXTRACTION_ID: u64 = 1 << 48;
/// Seconds without an edit before the cells with a layout are looked for again.
const SETTLE_SECONDS: f64 = 0.4;
/// Seconds between two looks at the files of the layouts that the results were made with.
const WATCH_SECONDS: f64 = 2.0;

/// The extractions a run waits for.
#[derive(Debug, Clone)]
pub(crate) struct Extracting {
    pub(crate) run_id: u64,
    queue: VecDeque<(String, PreparedCheck)>,
    params: Value,
    working_dir: Option<String>,
}

/// The cells of the testbench that have a layout, as last looked for.
#[derive(Debug, Clone, Default)]
pub(crate) struct FoundLayouts {
    pub(crate) cells: Vec<LayoutCell>,
    /// Cells of the loaded results whose layout is another one by now.
    pub(crate) changed: Vec<String>,
    looked_at: Option<u64>,
    /// What there is to look at, and since when.
    due: Option<(u64, f64)>,
    watched: f64,
}

impl SimUiState {
    /// Forget the runs still to come, and give the requests that end those already started.
    pub(crate) fn drop_queue(&mut self) -> Vec<PlatformRequest> {
        self.corner_queue
            .drain(..)
            .filter(|run| run.early.is_none())
            .filter_map(|run| run.run_id)
            .map(|run_id| PlatformRequest::CancelSimulation {
                run_id,
                keep: false,
            })
            .collect()
    }

    /// Forget the run under way and those queued behind it, and give the requests that end them.
    pub(crate) fn take_running(&mut self) -> Vec<PlatformRequest> {
        let mut ends = self.drop_queue();
        let extraction = self.extracting.take();
        let run_id = self.active_run_id.take();
        self.preview = None;
        self.at_limit = None;
        if let Some(Extracting { run_id, .. }) = extraction {
            ends.push(PlatformRequest::CancelLayoutCheck { run_id });
        } else if let Some(run_id) = run_id {
            ends.push(PlatformRequest::CancelSimulation {
                run_id,
                keep: false,
            });
        }
        ends
    }
}

/// Whether `cell` stays as its schematic.
pub(crate) fn is_left_out(choice: &RunChoice, cell: &str) -> bool {
    choice.without.iter().any(|c| c.eq_ignore_ascii_case(cell))
}

/// The ticked cell whose layout has `cell` inside.
pub(crate) fn holder<'a>(
    choice: &RunChoice,
    cells: &'a [LayoutCell],
    cell: &LayoutCell,
) -> Option<&'a str> {
    cells
        .iter()
        .filter(|c| !is_left_out(choice, &c.cell))
        .find(|c| cell.within.iter().any(|w| w.eq_ignore_ascii_case(&c.cell)))
        .map(|c| c.cell.as_str())
}

/// `v` femtofarads, as `5.7 pF`.
fn capacitance(v: f64) -> String {
    if v >= 1000.0 {
        format!("{:.1} pF", v / 1000.0)
    } else {
        format!("{v:.1} fF")
    }
}

impl LunarSchemUi {
    /// The name the choice of the open document is kept under.
    fn run_choice_key(&self) -> String {
        self.source_path.as_ref().map_or_else(
            || format!("tab:{}", self.active_tab_id),
            |path| path.replace('\\', "/"),
        )
    }

    /// What Run simulates for the open document.
    #[must_use]
    pub fn run_choice(&self) -> RunChoice {
        let key = self.run_choice_key();
        if let Some(choice) = self.run_choices.get(&key) {
            return choice.clone();
        }
        let saved = self.session.workspace().and_then(|ws| {
            let root = ws.root.replace('\\', "/");
            let relative = key.strip_prefix(root.trim_end_matches('/'))?;
            ws.local
                .session
                .runs
                .get(relative.trim_start_matches('/'))
                .cloned()
        });
        saved.unwrap_or_default()
    }

    #[must_use]
    pub fn run_circuit(&self) -> Circuit {
        Circuit::from_name(&self.run_choice().circuit).unwrap_or_default()
    }

    /// Change what Run simulates for the open document.
    pub fn set_run_choice(&mut self, choice: RunChoice) {
        self.run_choices.insert(self.run_choice_key(), choice);
        self.sim_ui.which_pdk.clear();
    }

    /// The choices to keep in the workspace at `prefix`, by the path of the schematic in it.
    pub(crate) fn run_choices_in(&self, prefix: &str) -> Vec<(String, RunChoice)> {
        let saved = self.session.workspace().into_iter();
        let saved = saved.flat_map(|ws| ws.local.session.runs.clone());
        let own = self.run_choices.iter().filter_map(|(path, choice)| {
            Some((path.strip_prefix(prefix)?.to_owned(), choice.clone()))
        });
        // A later one of the same schematic goes before an earlier one.
        saved.chain(own).collect()
    }

    /// Look for the cells with a layout when the design or the open layouts changed. Called every frame;
    /// the look itself waits until the edits pause. `now` is in seconds.
    pub(crate) fn follow_layout_cells(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let mut hasher = DefaultHasher::new();
        self.session.document_revision().hash(&mut hasher);
        self.session.document_generation().hash(&mut hasher);
        self.source_path.hash(&mut hasher);
        self.workspace_ui.files.len().hash(&mut hasher);
        for tab in &self.file_tabs {
            if let Some(l) = tab.layout() {
                (l.editor.id(), l.editor.step(), l.is_modified()).hash(&mut hasher);
            }
        }
        let state = hasher.finish();
        let found = &mut self.sim_ui.found_layouts;
        if found.looked_at == Some(state) {
            if now - found.watched > WATCH_SECONDS {
                found.watched = now;
                let changed = self.session.layouts_changed_since_run();
                self.sim_ui.found_layouts.changed = changed;
            }
            if !self.session.simulated_circuit().layouts.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(WATCH_SECONDS));
            }
            return;
        }
        let since = match found.due {
            Some((due, since)) if due == state => since,
            _ => {
                found.due = Some((state, now));
                now
            }
        };
        // The first look need not wait.
        if found.looked_at.is_some() && now - since < SETTLE_SECONDS {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(SETTLE_SECONDS));
            return;
        }
        found.looked_at = Some(state);
        found.due = None;
        found.watched = 0.0;
        self.look_for_layouts();
    }

    /// Look for the cells of the open testbench that have a layout.
    pub fn look_for_layouts(&mut self) {
        self.lend_open_layouts();
        let has_blocks = self.session.document.as_schematic().is_some_and(|sheet| {
            let resolver = self.session.resolver();
            let mut parts = sheet.instances.iter();
            parts.any(|part| is_hierarchical_block(part, &resolver))
        });
        let mut params = Map::new();
        if let Some(dir) = self.run_folder() {
            params.insert("working_dir".to_owned(), json!(dir));
        }
        // A sheet that cannot be netlisted says so when it is run.
        self.sim_ui.found_layouts.cells = if has_blocks {
            self.session
                .find_layout_cells(&Value::Object(params))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
    }

    fn lend_open_layouts(&mut self) {
        self.lend_layout_tool_host();
        let open = self
            .file_tabs
            .iter()
            .filter_map(|tab| tab.layout().cloned());
        let open: Vec<_> = open.collect();
        self.session.lend_layouts(open);
    }

    /// The folder that a run starts in.
    pub(crate) fn run_folder(&self) -> Option<String> {
        let folder = Path::new(self.source_path.as_deref()?).parent()?;
        let folder = folder.to_string_lossy().into_owned();
        (!folder.is_empty()).then_some(folder)
    }

    /// How LVS stands for the layout of `cell`: match (`true`), mismatch, or not run on it as it is.
    pub(crate) fn lvs_of(&self, cell: &str, layout: &str) -> Option<bool> {
        let results = self.lvs_results();
        let mut of_cell = results.filter(|(_, lvs)| {
            Path::new(&lvs.layout) == Path::new(layout)
                && lvs.layout_cell.eq_ignore_ascii_case(cell)
        });
        let (tab, lvs) = of_cell.next()?;
        let now = tab.map(|l| (l.editor.id(), l.editor.step()));
        if lvs.checked != now {
            return None;
        }
        match lvs.verdict {
            Verdict::Pass => Some(true),
            Verdict::Fail => Some(false),
            Verdict::Incomplete => None,
        }
    }

    /// `ldo: layout, 5.7 pF, LVS not run` for each layout that the loaded results were made with.
    #[must_use]
    pub fn simulated_layouts(&self) -> Vec<String> {
        let simulated = self.session.simulated_circuit();
        // Of two runs, the one with the layouts comes second, and may have failed.
        let is_there = simulated.circuit != Circuit::Both
            || self.session.sim_dataset().is_some_and(|data| {
                let layout = Some(Circuit::Layout.name());
                data.plots.iter().any(|p| p.corner.as_deref() == layout)
            });
        if !is_there {
            return Vec::new();
        }
        simulated
            .layouts
            .iter()
            .map(|used| {
                let lvs = match self.lvs_of(&used.cell, &used.layout) {
                    Some(true) => "LVS match",
                    Some(false) => "LVS mismatch",
                    None => "LVS not run",
                };
                let wires = capacitance(used.capacitance_ff);
                let resistance = if used.resistors > 0 {
                    ", with resistance"
                } else {
                    ""
                };
                format!("{}: layout, {wires}{resistance}, {lvs}", used.cell)
            })
            .collect()
    }

    /// The parameters of a run with the choice of the open document.
    fn run_params(&self, choice: &RunChoice, corners: bool) -> Map<String, Value> {
        let checks = &self.layout_checks;
        let cells = self.sim_ui.found_layouts.cells.iter();
        let cells: Vec<&str> = cells
            .map(|c| c.cell.as_str())
            .filter(|c| !is_left_out(choice, c))
            .collect();
        let mut params = Map::new();
        let mut put = |key: &str, value: Value| params.insert(key.to_owned(), value);
        put("circuit", json!(choice.circuit));
        put("cells", json!(cells));
        put("layouts", json!(choice.layouts));
        put("resistance", json!(checks.resistance));
        put("corners", json!(corners));
        put(
            "timeout_s",
            json!(f64::from(checks.timeout_min.clamp(1, 360)) * 60.0),
        );
        for (key, text) in [("pdk", &checks.pdk), ("pdk_root", &checks.pdk_root)] {
            if !text.trim().is_empty() {
                put(key, json!(text.trim()));
            }
        }
        params
    }

    /// Run the open testbench with the layouts of its cells. The caller took in the drafts of the setup.
    pub(crate) fn run_with_layouts(&mut self, corners: bool) {
        self.look_for_layouts();
        let choice = self.run_choice();
        let cells = &self.sim_ui.found_layouts.cells;
        if !cells.is_empty() && cells.iter().all(|c| is_left_out(&choice, &c.cell)) {
            self.fail_run("Tick a layout to simulate with, or choose Schematic.".to_owned());
            return;
        }
        let params = self.run_params(&choice, corners);
        self.start_with_layouts(params);
    }

    /// Extract what `params` need, then simulate.
    pub(crate) fn start_with_layouts(&mut self, mut params: Map<String, Value>) {
        // One run at a time: the one under way, if any, gives way.
        self.platform_requests.extend(self.sim_ui.take_running());
        self.lend_open_layouts();
        self.sim_ui.which_pdk.clear();
        let working_dir = self.run_folder();
        if self.sim_ui.one_way {
            params.insert("one_way".to_owned(), json!({}));
        }
        if let Some(dir) = &working_dir {
            params.insert("working_dir".to_owned(), json!(dir));
        }
        let params = Value::Object(params);
        let on_bridge = self.layout_checks.on_bridge;
        let checks = if on_bridge {
            let runs = self.session.prepare_remote_extractions(&params);
            runs.map(|runs| {
                let named = runs
                    .into_iter()
                    .map(|run| (run.cell().to_owned(), PreparedCheck::remote(run)));
                named.collect::<VecDeque<_>>()
            })
        } else {
            let runs = self.session.prepare_extractions(&params);
            runs.map(|runs| {
                let named = runs
                    .into_iter()
                    .map(|run| (run.cell().to_owned(), PreparedCheck::new(run)));
                named.collect()
            })
        };
        let queue = match checks {
            Ok(queue) => queue,
            Err(e) => {
                let message = extraction_failure(&mut self.sim_ui, &e);
                self.fail_run(message);
                return;
            }
        };
        if !queue.is_empty() && !self.layout_checks.runs_available {
            self.fail_run(CHECKS_NEED_BRIDGE.to_owned());
            return;
        }
        if !queue.is_empty() && on_bridge && self.layout_checks.is_running() {
            self.fail_run("Wait for the layout check to end, or stop it, then run again.".into());
            return;
        }
        self.clear_error();
        self.sim_ui.extracting = Some(Extracting {
            run_id: 0,
            queue,
            params,
            working_dir,
        });
        let Some(mut tab) = self.sim_tab(self.active_tab_id) else {
            return;
        };
        if let RunStep::Failed(message) = tab.next_extraction() {
            self.report_error(message);
            return;
        }
        if self.auto_fit_on_sim {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
        }
    }

    fn fail_run(&mut self, message: String) {
        self.sim_ui.status = SimRunStatus::Failed {
            message: message.clone(),
        };
        self.report_error(message);
    }

    /// Take in extraction `run_id` when a run waits for it. `Err` gives it back: it is a check of the
    /// Layout Checks panel.
    pub(crate) fn deliver_extraction(
        &mut self,
        run_id: u64,
        tab_id: u64,
        done: Box<VerifyDone>,
    ) -> Result<(), Box<VerifyDone>> {
        if run_id < FIRST_EXTRACTION_ID {
            return Err(done);
        }
        let active = self.active_tab_id == tab_id;
        if active {
            self.sync_document_generation();
        }
        if let Some(mut tab) = self.sim_tab(tab_id) {
            let step = tab.extracted(run_id, *done);
            if !active {
                tab.finish_in_background(&step);
            } else if let RunStep::Failed(message) = step {
                self.report_error(message);
            }
        }
        Ok(())
    }
}

/// The words for a failed extraction. More than one PDK is a question, which the menu beside Run asks.
fn extraction_failure(sim_ui: &mut SimUiState, error: &EngineError) -> String {
    match error {
        EngineError::Verify(VerifyError::WhichPdk(names)) => {
            sim_ui.which_pdk.clone_from(names);
            format!(
                "More than one PDK suits the layout ({}). Choose one in the menu beside Run.",
                names.join(", ")
            )
        }
        EngineError::Verify(VerifyError::ToolMissing(m)) => {
            format!("{m}. Install it, or simulate the schematic.")
        }
        other => format!("The layout's wires could not be extracted: {other}"),
    }
}

impl SimTab<'_> {
    /// Start the next extraction that the run waits for, or its simulations when there is none left.
    pub(crate) fn next_extraction(&mut self) -> RunStep {
        let Some(waiting) = &mut self.sim_ui.extracting else {
            return RunStep::Stale;
        };
        let Some((cell, check)) = waiting.queue.pop_front() else {
            return self.run_decks();
        };
        let run_id = self.next_run_id.saturating_add(FIRST_EXTRACTION_ID);
        *self.next_run_id = self.next_run_id.saturating_add(1);
        waiting.run_id = run_id;
        self.sim_ui.active_run_id = Some(run_id);
        self.sim_ui.status = SimRunStatus::Running {
            run_id,
            summary: format!("Extracting {cell}"),
        };
        self.requests.push(PlatformRequest::RunLayoutCheck {
            run_id,
            tab_id: self.id,
            check,
        });
        RunStep::NextCorner
    }

    fn extracted(&mut self, run_id: u64, done: VerifyDone) -> RunStep {
        let waited_for = self.sim_ui.extracting.as_ref().map(|e| e.run_id);
        if waited_for != Some(run_id) {
            return RunStep::Stale;
        }
        self.sim_ui.active_run_id = None;
        if self.sim_ui.document_generation != self.session.document_generation() {
            self.sim_ui.extracting = None;
            self.sim_ui.status = SimRunStatus::Idle;
            return RunStep::Stale;
        }
        if let Err(e) = self.session.finish_extraction(done) {
            self.sim_ui.extracting = None;
            let message = extraction_failure(self.sim_ui, &e);
            return self.fail(message);
        }
        self.next_extraction()
    }

    /// Everything is extracted: simulate.
    fn run_decks(&mut self) -> RunStep {
        let Some(Extracting {
            params,
            working_dir,
            ..
        }) = self.sim_ui.extracting.take()
        else {
            return RunStep::Stale;
        };
        let decks = match self.session.execute("verify.pex.decks", &params) {
            Ok(decks) => decks,
            Err(e) => return self.fail(e.to_string()),
        };
        self.sim_ui.last_diagnostics = decks
            .get("diagnostics")
            .and_then(|d| serde_json::from_value::<Vec<PrepareDiagnostic>>(d.clone()).ok())
            .unwrap_or_default();
        let corners = params.get("corners") == Some(&Value::Bool(true));
        let mut queue = pending_runs(&decks, corners, working_dir.as_deref());
        let total = queue.len();
        let Some(first) = queue.pop_front() else {
            return self.fail("No runs were prepared.".to_owned());
        };
        self.sim_ui.corner_queue = queue;
        self.dispatch_corner(first, false, 1, total);
        RunStep::NextCorner
    }
}

/// The runs of a `verify.pex.decks` result.
fn pending_runs(
    decks: &Value,
    corners: bool,
    working_dir: Option<&str>,
) -> VecDeque<PendingCornerRun> {
    let text = |run: &Value, key: &str| run.get(key).and_then(Value::as_str).map(str::to_owned);
    let runs = decks.get("runs").and_then(Value::as_array);
    runs.into_iter()
        .flatten()
        .filter_map(|run| {
            let label = text(run, "run");
            let kind = match (&label, corners) {
                (None, _) => RunKind::Single,
                (Some(_), true) => RunKind::Corner,
                (Some(_), false) => RunKind::Circuit,
            };
            Some(PendingCornerRun {
                corner: label.unwrap_or_default(),
                deck: text(run, "deck")?,
                timeout_ms: run
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(lunarschem_sim::DEFAULT_TIMEOUT_MS),
                working_dir: working_dir.map(str::to_owned),
                spiceinit: text(run, "spiceinit"),
                spiceinit_wasm: text(run, "spiceinit_wasm"),
                cosim: CosimPlan::from_prepared(run),
                kind,
                with_layouts: true,
                run_id: None,
                early: None,
            })
        })
        .collect()
}

/// The layout's file name, for lists.
pub(crate) fn layout_name(cell: &LayoutCell) -> String {
    let name = file_name_from_path(&cell.layout);
    if cell.unsaved {
        format!("{name}, unsaved changes")
    } else {
        name.to_owned()
    }
}
