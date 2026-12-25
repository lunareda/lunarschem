// SPDX-License-Identifier: GPL-3.0-or-later
//! `verify.pex.extract` and `verify.pex.simulate`: the wires of the layout, and what they change.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use ferrolayout_verify::{
    PexOptions, PexReport, has_subckt, lvs::subckt_names, run_pex, splice_extracted,
};
use ferroschem_sim::{RawLoadOptions, SimBackend, SimRequest, parse_raw_bytes_with_options};
use ferrowave::WaveformDataset;
use serde_json::{Value, json};

use crate::check_run::{CheckKind, Checked, VerifyRun};
use crate::layout::optional_str;
use crate::long_run::LongRun;
use crate::registry::CommandMeta;
use crate::sim::summarize_dataset;
use crate::simulation::sim_run::{Simulated, SimulatedAt};
use crate::verify::{Job, invalid, schema, tail};
use crate::{EngineError, Session, parse_bool_param};

/// Labels of the two runs in an overlay.
const BEFORE: &str = "schematic";
const AFTER: &str = "layout";

pub(crate) fn catalog() -> Vec<CommandMeta> {
    let resistance =
        json!({ "type": "boolean", "description": "Wire resistance as well as capacitance" });
    vec![
        CommandMeta {
            id: "verify.pex.extract",
            label: "Extract Parasitics with Magic",
            category: "verify",
            mutates_document: false,
            params_schema: schema(json!({ "resistance": resistance })),
        },
        CommandMeta {
            id: "verify.pex.simulate",
            label: "Simulate With and Without the Layout's Wires",
            category: "verify",
            mutates_document: false,
            params_schema: schema(json!({
                "resistance": resistance,
                "port_map": { "type": "object", "description": "Schematic pin for layout pins with another name" },
                "deck": { "type": "string", "description": "A SPICE testbench instead of the open schematic" },
                "config": { "type": "object", "description": "Analyses, as in sim.run" },
                "working_dir": { "type": "string" }
            })),
        },
        CommandMeta {
            id: "verify.pex.decks",
            label: "Testbench With and Without the Extracted Wires",
            category: "verify",
            mutates_document: false,
            params_schema: schema(json!({
                "port_map": { "type": "object", "description": "Schematic pin for layout pins with another name" },
                "deck": { "type": "string", "description": "A SPICE testbench instead of the open schematic" },
                "config": { "type": "object", "description": "Analyses, as in sim.run" }
            })),
        },
    ]
}

/// Simulate `decks` one after the other, and overlay their results.
fn both_runs(
    backend: &dyn SimBackend,
    request: &SimRequest,
    decks: [(&str, String); 2],
    at: SimulatedAt,
    stop: &AtomicBool,
) -> Result<(Simulated, Vec<Value>), EngineError> {
    let mut dataset = WaveformDataset::new();
    let mut log = String::new();
    let mut runs = Vec::new();
    let mut last = String::new();
    for (label, deck) in decks {
        last.clone_from(&deck);
        let request = SimRequest {
            deck,
            ..request.clone()
        };
        let run = backend.run_until(&request, stop)?;
        let options = RawLoadOptions {
            corner_label: Some(label.to_owned()),
            ..RawLoadOptions::in_memory()
        };
        for plot in parse_raw_bytes_with_options(&run.raw_bytes, &options)?.plots {
            dataset.push_plot(plot)?;
        }
        log.push_str(&format!("=== {label} ===\n{}\n", run.log));
        runs.push(json!({ "run": label, "duration_ms": run.duration_ms }));
    }
    let done = Simulated {
        at,
        dataset,
        deck: last,
        log: Some(log),
        raw: None,
    };
    Ok((done, runs))
}

impl Session {
    pub(crate) fn prepare_pex(&mut self, params: &Value) -> Result<VerifyRun, EngineError> {
        let resistance = parse_bool_param(params, "resistance", false)?;
        let job = self.verify_job(params)?;
        Ok(VerifyRun {
            command: "verify.pex.extract",
            job,
            kind: CheckKind::Pex { resistance },
        })
    }

    pub(crate) fn finish_pex(
        &mut self,
        checked: &Checked,
        report: &PexReport,
    ) -> Result<Value, EngineError> {
        self.verify_log = Some(report.log.clone());
        self.layout_netlist = Some(report.netlist.clone());
        self.last_pex = Some(report.clone());
        let mut out = self.pex_result(report, checked)?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("netlist".to_owned(), json!(report.netlist));
        }
        Ok(out)
    }

    fn pex_result(&self, report: &PexReport, checked: &Checked) -> Result<Value, EngineError> {
        let mut out = serde_json::to_value(report).map_err(|e| invalid(e.to_string()))?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("pdk".to_owned(), json!(checked.pdk));
            obj.insert("layout".to_owned(), json!(checked.layout));
            obj.insert(
                "layout_warnings".to_owned(),
                json!(self.loaded_layout().map(|l| &l.layout().warnings)),
            );
            obj.insert("log_tail".to_owned(), json!(tail(&report.log)));
        }
        Ok(out)
    }

    /// Run the testbench twice, with the schematic's subcircuit and with the layout's, and keep both
    /// results as one overlay.
    pub(crate) fn prepare_pex_simulate(&mut self, params: &Value) -> Result<LongRun, EngineError> {
        let backend = self.attached_simulator("verify.pex.decks")?;
        let resistance = parse_bool_param(params, "resistance", false)?;
        let port_map = port_map(params)?;
        let working_dir = optional_str(params, "working_dir")?.map(str::to_owned);
        let (prepared, cfg, spiceinit) = self.prepare_sim_deck(params)?;
        let used = subckt_names(&prepared.deck);
        let job = self.verify_job(params)?;
        let job = if optional_str(params, "cell")?.is_none()
            && !has_subckt(&prepared.deck, &job.cell)
        {
            // The top of the layout is not in the testbench; take a cell that is.
            let layout = &self
                .loaded_layout()
                .ok_or_else(|| invalid("no layout"))?
                .layout();
            let cell = used
                .iter()
                .find_map(|u| layout.cells.iter().find(|c| c.name.eq_ignore_ascii_case(u)))
                .map(|c| c.name.clone())
                .ok_or_else(|| {
                    invalid("no subcircuit of the testbench is a cell of the layout; pass `cell`")
                })?;
            Job { cell, ..job }
        } else {
            job
        };
        if !has_subckt(&prepared.deck, &job.cell) {
            return Err(invalid(no_testbench(&job.cell)));
        }
        let at = self.simulated_now();
        let request = SimRequest {
            deck: String::new(),
            timeout_ms: cfg.effective_timeout_ms(),
            working_dir,
            extra_files: Vec::new(),
            cosim: Default::default(),
            spiceinit: spiceinit.map(|s| s.text).filter(|s| !s.trim().is_empty()),
        };
        let diagnostics = json!(prepared.diagnostics);
        Ok(LongRun::new(
            move |stop| {
                let options = PexOptions {
                    timeout_ms: job.timeout_ms,
                    resistance,
                };
                let host = job.host.as_ref();
                let pex = run_pex(host, &job.source, &job.pdk, &job.cell, options)?;
                let runs = if pex.complete {
                    let after = splice_extracted(&prepared.deck, &pex, &port_map)?;
                    let decks = [(BEFORE, prepared.deck), (AFTER, after)];
                    Some(both_runs(backend.as_ref(), &request, decks, at, stop)?)
                } else {
                    None
                };
                Ok((Checked::of(&job), pex, runs))
            },
            move |session, (checked, pex, runs)| {
                session.verify_log = Some(pex.log.clone());
                session.layout_netlist = Some(pex.netlist.clone());
                let mut out = session.pex_result(&pex, &checked)?;
                session.last_pex = Some(pex);
                if let (Some((done, runs)), Some(obj)) = (runs, out.as_object_mut()) {
                    let summary = summarize_dataset(&done.dataset, false);
                    session.keep_simulated(done);
                    obj.insert("runs".to_owned(), json!(runs));
                    let plots = summary.get("plots").cloned().unwrap_or_default();
                    obj.insert("plots".to_owned(), plots);
                    obj.insert("diagnostics".to_owned(), diagnostics);
                }
                Ok(out)
            },
        ))
    }
}

impl Session {
    /// The last extraction run here, or handed over.
    #[must_use]
    pub const fn last_extraction(&self) -> Option<&PexReport> {
        self.last_pex.as_ref()
    }

    /// Use an extraction that ran in another session, for a testbench in a tab of its own.
    pub fn use_extraction(&mut self, report: PexReport) {
        self.last_pex = Some(report);
    }

    /// The open testbench twice, as it is and with the last extraction in place of its cell, for an
    /// app that runs the two simulations itself and overlays them as the runs `schematic` and
    /// `layout`.
    pub(crate) fn cmd_verify_pex_decks(&mut self, params: &Value) -> Result<Value, EngineError> {
        let pex = self
            .last_pex
            .clone()
            .ok_or_else(|| invalid("extract the layout's wires first (verify.pex.extract)"))?;
        if !pex.complete {
            return Err(invalid(format!(
                "the last extraction of `{}` did not finish: {}",
                pex.cell,
                pex.problems.join("; ")
            )));
        }
        let port_map = port_map(params)?;
        let (prepared, cfg, spiceinit) = self.prepare_sim_deck(params)?;
        if !has_subckt(&prepared.deck, &pex.cell) {
            return Err(invalid(no_testbench(&pex.cell)));
        }
        let after = splice_extracted(&prepared.deck, &pex, &port_map)?;
        let text = |wasm: bool| {
            spiceinit
                .as_ref()
                .map(|s| {
                    if wasm {
                        s.wasm_text.clone()
                    } else {
                        s.text.clone()
                    }
                })
                .filter(|s| !s.trim().is_empty())
        };
        let runs = [(BEFORE, prepared.deck.clone()), (AFTER, after)].map(|(run, deck)| {
            json!({
                "run": run,
                "deck": deck,
                "timeout_ms": cfg.effective_timeout_ms(),
                "spiceinit": text(false),
                "spiceinit_wasm": text(true),
            })
        });
        Ok(json!({
            "cell": pex.cell,
            "runs": runs,
            "diagnostics": prepared.diagnostics,
        }))
    }
}

fn port_map(params: &Value) -> Result<BTreeMap<String, String>, EngineError> {
    let Some(raw) = params.get("port_map").filter(|v| !v.is_null()) else {
        return Ok(BTreeMap::new());
    };
    raw.as_object()
        .and_then(|m| {
            m.iter()
                .map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .ok_or_else(|| invalid("`port_map` must be an object of names"))
}

/// Why the sheet shown cannot compare a cell before and after its layout.
fn no_testbench(cell: &str) -> String {
    format!(
        "this sheet does not use `{cell}` as a block; open a test sheet that holds the symbol of \
         `{cell}` with its supplies and signals"
    )
}
