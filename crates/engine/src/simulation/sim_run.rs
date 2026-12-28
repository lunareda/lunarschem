// SPDX-License-Identifier: GPL-3.0-or-later
//! `sim.run` and `sim.corners.run`: prepare the deck, run the simulator, keep the results.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use lunarschem_hdl::{CosimJob, CosimLibrary, HdlBackend};
use lunarschem_sim::{
    CornerSpec, CosimRun, PrepareDiagnostic, PreparedDeck, RawLoadOptions, SimBackend, SimError,
    SimRequest, broken_off, corner_decks, parse_raw_bytes_with_options,
};
use lunarwave::WaveformDataset;
use serde_json::{Value, json};

use lunarschem_netlist::cosim_placeholder_modules;

use super::corner_part::place_corner_part;
use super::cosim::merge_digital_waveform;
use super::with_layouts::{
    AFTER, BEFORE, Circuit, Extractor, Layouts, SimulatedCircuit, WithLayouts,
};
use crate::long_run::LongRun;
use crate::sheet::SimMark;
use crate::sim::{LEFT_OUT, summarize_dataset};
use crate::{EngineError, Session};

/// Results for the session, and the state of the design that they are of: it can be edited while the
/// simulator runs.
pub(crate) struct Simulated {
    pub at: SimulatedAt,
    pub dataset: WaveformDataset,
    pub deck: String,
    pub log: Option<String>,
    pub raw: Option<Vec<u8>>,
    pub circuit: SimulatedCircuit,
}

/// The state of the design that a run is of ([`Session::simulated_now`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulatedAt {
    pub(crate) revision: u64,
    pub(crate) mark: SimMark,
}

/// Everything a run needs of the session.
pub(crate) struct Ready {
    at: SimulatedAt,
    pub prepared: PreparedDeck,
    request: SimRequest,
    backend: Arc<dyn SimBackend>,
    hdl_backends: Vec<Arc<dyn HdlBackend>>,
    jobs: Vec<CosimJob>,
    digital_nodes: Vec<String>,
    node_nets: BTreeMap<String, String>,
}

impl Ready {
    /// The request for `deck`, with the digital blocks in it built.
    fn request_for(
        &self,
        deck: &str,
        stop: &AtomicBool,
    ) -> Result<(SimRequest, Vec<CosimLibrary>), EngineError> {
        // A block inside a cell that is taken from its layout is not in every deck.
        let modules = cosim_placeholder_modules(deck);
        let jobs = self.jobs.iter().filter(|job| modules.contains(&job.module));
        let jobs: Vec<CosimJob> = jobs.cloned().collect();
        let (deck, cosim, libraries) = if jobs.is_empty() {
            (deck.to_owned(), CosimRun::default(), Vec::new())
        } else {
            let (backends, nodes) = (&self.hdl_backends, &self.digital_nodes);
            super::cosim::build_blocks(backends, deck, &jobs, nodes, stop)?
        };
        let request = SimRequest {
            deck,
            cosim,
            ..self.request.clone()
        };
        Ok((request, libraries))
    }
}

/// The error for a run that ngspice broke off: its results load like those of a whole one. `run` names
/// it among several.
fn broken_off_note(run: Option<&str>, why: &str) -> PrepareDiagnostic {
    PrepareDiagnostic {
        severity: "error".to_owned(),
        line: None,
        message: run.map_or_else(|| why.to_owned(), |run| format!("{run}: {why}")),
    }
}

/// Run `request` and read its results, with the digital traces in them and their count.
fn simulate(
    ready: &Ready,
    request: &SimRequest,
    options: &RawLoadOptions,
    stop: &AtomicBool,
) -> Result<(WaveformDataset, usize, lunarschem_sim::SimOutput), EngineError> {
    let output = ready.backend.run_until(request, stop)?;
    let mut dataset = parse_raw_bytes_with_options(&output.raw_bytes, options)?;
    let digital = match &output.digital_vcd {
        Some(vcd) => merge_digital_waveform(&mut dataset, vcd, &ready.node_nets)?,
        None => 0,
    };
    Ok((dataset, digital, output))
}

impl Session {
    pub(crate) fn keep_simulated(&mut self, done: Simulated) {
        self.sim_dataset = Some(std::sync::Arc::new(done.dataset));
        self.sim_live = false;
        self.sim_last_deck = Some(done.deck);
        self.sim_last_log = done.log;
        self.sim_last_raw_bytes = done.raw;
        self.sim_document_revision = Some(done.at.revision);
        self.sim_mark = Some(done.at.mark);
        self.sim_circuit = done.circuit;
        self.bump_revision();
    }

    /// The simulator that the host attached. `instead` are the commands for a host without one.
    pub(crate) fn attached_simulator(
        &self,
        instead: &str,
    ) -> Result<Arc<dyn SimBackend>, EngineError> {
        self.sim_backend.clone().ok_or_else(|| {
            SimError::BackendUnavailable(format!(
                "no synchronous simulation backend attached to Session (use {instead} + sim.load_raw in async hosts)"
            ))
            .into()
        })
    }

    pub(crate) fn sim_ready(
        &mut self,
        params: &Value,
        instead: &str,
    ) -> Result<(Ready, Layouts), EngineError> {
        let (prepared, cfg, spiceinit) = self.prepare_sim_deck(params)?;
        let working_dir = match params.get("working_dir") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`working_dir` must be a string".into())
                    })?
                    .to_owned(),
            ),
        };
        let backend = self.attached_simulator(instead)?;
        let layouts = self.choose_layouts(params, &prepared.deck, Extractor::Here)?;
        let jobs = self.cosim_jobs(params, &layouts.schematics_of(&prepared.deck))?;
        let ready = Ready {
            at: self.simulated_now(),
            request: SimRequest {
                deck: String::new(),
                timeout_ms: cfg.effective_timeout_ms(),
                working_dir,
                extra_files: Vec::new(),
                cosim: CosimRun::default(),
                spiceinit: spiceinit.map(|s| s.text).filter(|s| !s.trim().is_empty()),
            },
            prepared,
            backend,
            hdl_backends: self.hdl_backends.clone(),
            jobs,
            digital_nodes: self.digital_node_names(),
            node_nets: self.digital_node_nets(),
        };
        Ok((ready, layouts))
    }

    pub(crate) fn prepare_sim_run(&mut self, params: &Value) -> Result<LongRun, EngineError> {
        let (ready, layouts) = self.sim_ready(params, "sim.prepare")?;
        whole_circuit(&ready.prepared.diagnostics)?;
        let corner = self.missing_corner_part(&ready.prepared.deck);
        Ok(LongRun::new(
            move |stop| sim_run(ready, layouts, stop).map_err(|e| without_models(e, corner)),
            keep,
        ))
    }

    pub(crate) fn prepare_sim_corners_run(
        &mut self,
        params: &Value,
    ) -> Result<LongRun, EngineError> {
        let enabled: Vec<CornerSpec> = self
            .sim_corners
            .iter()
            .filter(|c| c.enabled)
            .cloned()
            .collect();
        if enabled.is_empty() {
            return Err(EngineError::InvalidParams(
                "no enabled corners configured (call `sim.corners.set` first)".into(),
            ));
        }
        let (ready, layouts) = self.sim_ready(params, "sim.corners.prepare")?;
        whole_circuit(&ready.prepared.diagnostics)?;
        let corner = self.missing_corner_part(&ready.prepared.deck);
        if layouts.circuit == Circuit::Both {
            return Err(EngineError::InvalidParams(NO_BOTH_CORNERS.into()));
        }
        Ok(LongRun::new(
            move |stop| {
                corners_run(ready, layouts, &enabled, stop).map_err(|e| without_models(e, corner))
            },
            keep,
        ))
    }
}

/// An error when parts of the design are not in its deck. Whoever runs a simulation through a command, an
/// agent above all, does not see the drawing and takes the results for those of the design.
fn whole_circuit(diagnostics: &[PrepareDiagnostic]) -> Result<(), EngineError> {
    let mut messages = diagnostics.iter().map(|d| &d.message);
    match messages.find(|m| m.contains(LEFT_OUT)) {
        Some(message) => Err(SimError::InvalidConfig(message.clone()).into()),
        None => Ok(()),
    }
}

/// `error` with the part to add when the models of the design's PDK were never loaded.
fn without_models(error: EngineError, corner: Option<String>) -> EngineError {
    match error {
        EngineError::Sim(SimError::ExecutionFailed(text)) => {
            let hint = place_corner_part(corner.as_deref(), &text);
            let text = hint.map_or(text.clone(), |hint| format!("{text}\n{hint}"));
            SimError::ExecutionFailed(text).into()
        }
        error => error,
    }
}

pub(crate) const NO_BOTH_CORNERS: &str = "not supported yet: both circuits in one corner run; run the corners with `schematic` or `layout`";

fn keep(
    session: &mut Session,
    (done, mut with, mut answer): (Simulated, WithLayouts, Value),
) -> Result<Value, EngineError> {
    session.keep_extractions(&mut with);
    if done.circuit.circuit != Circuit::Schematic
        && let Some(obj) = answer.as_object_mut()
    {
        obj.insert("circuit".to_owned(), json!(done.circuit.circuit.name()));
        obj.insert("layouts".to_owned(), json!(done.circuit.layouts));
    }
    session.keep_simulated(done);
    Ok(answer)
}

fn stopped(stop: &AtomicBool) -> Result<(), EngineError> {
    if stop.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(SimError::Stopped.into());
    }
    Ok(())
}

/// Simulate `decks` one after the other, and overlay their results.
pub(crate) fn overlaid(
    ready: Ready,
    decks: Vec<(&'static str, String)>,
    circuit: SimulatedCircuit,
    stop: &AtomicBool,
) -> Result<(Simulated, Vec<Value>), EngineError> {
    let mut merged = WaveformDataset::new();
    let mut log = String::new();
    let mut runs = Vec::new();
    let mut last = String::new();
    for (label, deck) in decks {
        let (request, _) = ready.request_for(&deck, stop)?;
        let options = RawLoadOptions {
            corner_label: Some(label.to_owned()),
            ..RawLoadOptions::in_memory()
        };
        let (dataset, digital, output) = simulate(&ready, &request, &options, stop)?;
        for plot in dataset.plots {
            merged.push_plot(plot)?;
        }
        log.push_str(&format!("=== {label} ===\n{}\n", output.log));
        let mut run = json!({
            "run": label,
            "duration_ms": output.duration_ms,
            "digital_traces": digital,
        });
        if let Some(why) = broken_off(&output.log)
            && let Some(run) = run.as_object_mut()
        {
            run.insert("broken_off".to_owned(), json!(why));
        }
        runs.push(run);
        last = deck;
    }
    let done = Simulated {
        at: ready.at,
        dataset: merged,
        deck: last,
        log: Some(log),
        raw: None,
        circuit,
    };
    Ok((done, runs))
}

fn sim_run(
    ready: Ready,
    layouts: Layouts,
    stop: &AtomicBool,
) -> Result<(Simulated, WithLayouts, Value), EngineError> {
    let chosen = layouts.circuit;
    let with = layouts.into_deck(&ready.prepared.deck)?;
    if !with.used.is_empty() {
        // The layout programs do not look at the flag.
        stopped(stop)?;
    }
    let circuit = SimulatedCircuit {
        circuit: chosen,
        layouts: with.used.clone(),
    };
    if chosen == Circuit::Both {
        let answer = json!({
            "backend": ready.backend.name(),
            "analysis_summary": ready.prepared.analysis_summary,
            "stale": false,
        });
        let decks = vec![
            (BEFORE, ready.prepared.deck.clone()),
            (AFTER, with.deck.clone()),
        ];
        let mut diagnostics = ready.prepared.diagnostics.clone();
        let (done, runs) = overlaid(ready, decks, circuit, stop)?;
        let mut answer = answer;
        if let Some(obj) = answer.as_object_mut() {
            let time = |run: &Value| run["duration_ms"].as_u64().unwrap_or(0);
            obj.insert(
                "duration_ms".to_owned(),
                json!(runs.iter().map(time).sum::<u64>()),
            );
            let broken = runs.iter().filter_map(|run| {
                let why = run["broken_off"].as_str()?;
                Some(broken_off_note(run["run"].as_str(), why))
            });
            diagnostics.extend(broken);
            obj.insert("diagnostics".to_owned(), json!(diagnostics));
            obj.insert("log".to_owned(), json!(done.log));
            obj.insert("runs".to_owned(), json!(runs));
            let mut summary = summarize_dataset(&done.dataset, false);
            obj.insert("plots".to_owned(), summary["plots"].take());
        }
        return Ok((done, with, answer));
    }
    let deck = &with.deck;
    let (request, libraries) = ready.request_for(deck, stop)?;
    let options = RawLoadOptions::default();
    let (dataset, digital_traces, output) = simulate(&ready, &request, &options, stop)?;
    let blocks: Vec<Value> = libraries
        .iter()
        .map(|l| {
            json!({
                "module": l.module,
                "simulator": l.simulator.id(),
                "cache_hit": l.cache_hit,
                "note": l.note,
            })
        })
        .collect();
    let mut diagnostics = ready.prepared.diagnostics.clone();
    if let Some(why) = broken_off(&output.log) {
        diagnostics.push(broken_off_note(None, &why));
    }
    let answer = json!({
        "backend": ready.backend.name(),
        "simulator_version": output.simulator_version,
        "exit_code": output.exit_code,
        "duration_ms": output.duration_ms,
        "analysis_summary": ready.prepared.analysis_summary,
        "diagnostics": diagnostics,
        "log": output.log,
        "stale": false,
        "plots": summarize_dataset(&dataset, false)["plots"],
        "digital_blocks": blocks,
        "digital_traces": digital_traces,
    });
    let done = Simulated {
        at: ready.at,
        dataset,
        deck: with.deck.clone(),
        log: Some(output.log),
        raw: Some(output.raw_bytes),
        circuit,
    };
    Ok((done, with, answer))
}

fn corners_run(
    ready: Ready,
    layouts: Layouts,
    corners: &[CornerSpec],
    stop: &AtomicBool,
) -> Result<(Simulated, WithLayouts, Value), EngineError> {
    let chosen = layouts.circuit;
    let with = layouts.into_deck(&ready.prepared.deck)?;
    if !with.used.is_empty() {
        stopped(stop)?;
    }
    let (all, _) = ready.request_for(&with.deck, stop)?;
    let mut merged = WaveformDataset::new();
    let mut reports = Vec::with_capacity(corners.len());
    let mut log = String::new();
    let mut diagnostics = ready.prepared.diagnostics.clone();
    let mut raw = None;
    let decks = corner_decks(&all.deck, corners)?;
    let runs: Vec<_> = corners.iter().zip(decks).collect();
    let ran = lunarschem_sim::run_each(&runs, |(corner, deck)| {
        let request = SimRequest {
            deck: deck.clone(),
            ..all.clone()
        };
        let options = RawLoadOptions {
            corner_label: Some(corner.name.clone()),
            ..RawLoadOptions::in_memory()
        };
        simulate(&ready, &request, &options, stop)
    });
    for ((corner, _), ran) in runs.iter().zip(ran) {
        let (dataset, _, output) = ran?;
        if let Some(why) = broken_off(&output.log) {
            diagnostics.push(broken_off_note(Some(&corner.name), &why));
        }
        let plot_count = dataset.plots.len();
        for plot in dataset.plots {
            merged.push_plot(plot)?;
        }
        if corners.len() == 1 {
            raw = Some(output.raw_bytes);
        }
        if !output.log.trim().is_empty() {
            if !log.is_empty() {
                log.push('\n');
            }
            log.push_str(&format!("=== Corner: {} ===\n{}", corner.name, output.log));
        }
        reports.push(json!({
            "corner": corner.name,
            "duration_ms": output.duration_ms,
            "plots": plot_count,
            "simulator_version": output.simulator_version,
        }));
    }
    let answer = json!({
        "backend": ready.backend.name(),
        "analysis_summary": ready.prepared.analysis_summary,
        "diagnostics": diagnostics,
        "corners": reports,
        "stale": false,
        "plots": summarize_dataset(&merged, false)["plots"],
    });
    let done = Simulated {
        at: ready.at,
        dataset: merged,
        deck: with.deck.clone(),
        log: (!log.is_empty()).then_some(log),
        raw,
        circuit: SimulatedCircuit {
            circuit: chosen,
            layouts: with.used.clone(),
        },
    };
    Ok((done, with, answer))
}
