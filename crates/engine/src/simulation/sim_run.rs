// SPDX-License-Identifier: GPL-3.0-or-later
//! `sim.run` and `sim.corners.run`: prepare the deck, run the simulator, keep the results.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ferroschem_hdl::{CosimJob, CosimLibrary, HdlBackend};
use ferroschem_sim::{
    CornerSpec, CosimRun, PreparedDeck, RawLoadOptions, SimBackend, SimError, SimRequest,
    corner_decks, parse_raw_bytes_with_options,
};
use ferrowave::WaveformDataset;
use serde_json::{Value, json};

use super::cosim::merge_digital_waveform;
use crate::long_run::LongRun;
use crate::sheet::SimMark;
use crate::sim::summarize_dataset;
use crate::{EngineError, Session};

/// Results for the session, and the state of the design that they are of: it can be edited while the
/// simulator runs.
pub(crate) struct Simulated {
    pub at: SimulatedAt,
    pub dataset: WaveformDataset,
    pub deck: String,
    pub log: Option<String>,
    pub raw: Option<Vec<u8>>,
}

pub(crate) struct SimulatedAt {
    revision: u64,
    mark: SimMark,
}

/// Everything a run needs of the session.
struct Ready {
    at: SimulatedAt,
    prepared: PreparedDeck,
    request: SimRequest,
    backend: Arc<dyn SimBackend>,
    hdl_backends: Vec<Arc<dyn HdlBackend>>,
    jobs: Vec<CosimJob>,
    digital_nodes: Vec<String>,
    node_nets: BTreeMap<String, String>,
}

impl Ready {
    /// Build the digital blocks, and put them into the deck.
    fn build_blocks(&mut self, stop: &AtomicBool) -> Result<Vec<CosimLibrary>, EngineError> {
        if self.jobs.is_empty() {
            return Ok(Vec::new());
        }
        let deck = &self.prepared.deck;
        let (deck, cosim, libraries) = super::cosim::build_blocks(
            &self.hdl_backends,
            deck,
            &self.jobs,
            &self.digital_nodes,
            stop,
        )?;
        self.request.deck = deck;
        self.request.cosim = cosim;
        Ok(libraries)
    }
}

/// Run `request` and read its results, with the digital traces in them and their count.
fn simulate(
    ready: &Ready,
    request: &SimRequest,
    options: &RawLoadOptions,
    stop: &AtomicBool,
) -> Result<(WaveformDataset, usize, ferroschem_sim::SimOutput), EngineError> {
    let output = ready.backend.run_until(request, stop)?;
    let mut dataset = parse_raw_bytes_with_options(&output.raw_bytes, options)?;
    let digital = match &output.digital_vcd {
        Some(vcd) => merge_digital_waveform(&mut dataset, vcd, &ready.node_nets)?,
        None => 0,
    };
    Ok((dataset, digital, output))
}

impl Session {
    pub(crate) fn simulated_now(&self) -> SimulatedAt {
        SimulatedAt {
            revision: self.document_revision(),
            mark: self.current_sim_mark(),
        }
    }

    pub(crate) fn keep_simulated(&mut self, done: Simulated) {
        self.sim_dataset = Some(done.dataset);
        self.sim_live = false;
        self.sim_last_deck = Some(done.deck);
        self.sim_last_log = done.log;
        self.sim_last_raw_bytes = done.raw;
        self.sim_document_revision = Some(done.at.revision);
        self.sim_mark = Some(done.at.mark);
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

    fn sim_ready(&mut self, params: &Value, instead: &str) -> Result<Ready, EngineError> {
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
        let jobs = self.cosim_jobs(params, &prepared.deck)?;
        Ok(Ready {
            at: self.simulated_now(),
            request: SimRequest {
                deck: prepared.deck.clone(),
                timeout_ms: cfg.effective_timeout_ms(),
                working_dir,
                extra_files: Vec::new(),
                cosim: CosimRun::default(),
                spiceinit: spiceinit.map(|s| s.text).filter(|s| !s.trim().is_empty()),
            },
            prepared,
            backend: self.attached_simulator(instead)?,
            hdl_backends: self.hdl_backends.clone(),
            jobs,
            digital_nodes: self.digital_node_names(),
            node_nets: self.digital_node_nets(),
        })
    }

    pub(crate) fn prepare_sim_run(&mut self, params: &Value) -> Result<LongRun, EngineError> {
        let ready = self.sim_ready(params, "sim.prepare")?;
        Ok(LongRun::new(
            move |stop| sim_run(ready, stop),
            |session, (done, answer)| {
                session.keep_simulated(done);
                Ok(answer)
            },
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
        let ready = self.sim_ready(params, "sim.corners.prepare")?;
        Ok(LongRun::new(
            move |stop| corners_run(ready, &enabled, stop),
            |session, (done, answer)| {
                session.keep_simulated(done);
                Ok(answer)
            },
        ))
    }
}

fn sim_run(mut ready: Ready, stop: &AtomicBool) -> Result<(Simulated, Value), EngineError> {
    let libraries = ready.build_blocks(stop)?;
    let options = RawLoadOptions::default();
    let (dataset, digital_traces, output) = simulate(&ready, &ready.request, &options, stop)?;
    let blocks: Vec<Value> = libraries
        .iter()
        .map(|l| {
            json!({
                "module": l.module,
                "simulator": l.simulator.id(),
                "cache_hit": l.cache_hit,
            })
        })
        .collect();
    let answer = json!({
        "backend": ready.backend.name(),
        "simulator_version": output.simulator_version,
        "exit_code": output.exit_code,
        "duration_ms": output.duration_ms,
        "analysis_summary": ready.prepared.analysis_summary,
        "diagnostics": ready.prepared.diagnostics,
        "log": output.log,
        "stale": false,
        "plots": summarize_dataset(&dataset, false)["plots"],
        "digital_blocks": blocks,
        "digital_traces": digital_traces,
    });
    let done = Simulated {
        at: ready.at,
        dataset,
        deck: ready.prepared.deck,
        log: Some(output.log),
        raw: Some(output.raw_bytes),
    };
    Ok((done, answer))
}

fn corners_run(
    mut ready: Ready,
    corners: &[CornerSpec],
    stop: &AtomicBool,
) -> Result<(Simulated, Value), EngineError> {
    ready.build_blocks(stop)?;
    let mut merged = WaveformDataset::new();
    let mut reports = Vec::with_capacity(corners.len());
    let mut log = String::new();
    let mut raw = None;
    let decks = corner_decks(&ready.request.deck, corners)?;
    for (corner, deck) in corners.iter().zip(decks) {
        let request = SimRequest {
            deck,
            ..ready.request.clone()
        };
        let options = RawLoadOptions {
            corner_label: Some(corner.name.clone()),
            ..RawLoadOptions::in_memory()
        };
        let (dataset, _, output) = simulate(&ready, &request, &options, stop)?;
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
        "diagnostics": ready.prepared.diagnostics,
        "corners": reports,
        "stale": false,
        "plots": summarize_dataset(&merged, false)["plots"],
    });
    let done = Simulated {
        at: ready.at,
        dataset: merged,
        deck: ready.prepared.deck,
        log: (!log.is_empty()).then_some(log),
        raw,
    };
    Ok((done, answer))
}
