// SPDX-License-Identifier: GPL-3.0-or-later
//! `verify.pex.extract` and `verify.pex.simulate`: the wires of the layout, and what they change.

use std::collections::BTreeMap;

use ferroschem_sim::{RawLoadOptions, SimError, SimRequest, parse_raw_bytes_with_options};
use ferroschem_verify::{
    PexOptions, PexReport, has_subckt, lvs::subckt_names, run_pex, splice_extracted,
};
use ferrowave::WaveformDataset;
use serde_json::{Value, json};

use crate::check_run::{CheckKind, Checked, VerifyRun};
use crate::layout::optional_str;
use crate::registry::CommandMeta;
use crate::sim::summarize_dataset;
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

impl Session {
    pub(crate) fn prepare_pex(&mut self, params: &Value) -> Result<VerifyRun, EngineError> {
        let resistance = parse_bool_param(params, "resistance", false)?;
        let job = self.verify_job(params, None)?;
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

    fn extract_wires(&mut self, job: &Job, resistance: bool) -> Result<PexReport, EngineError> {
        let report = run_pex(
            job.host.as_ref(),
            &job.source,
            &job.pdk,
            &job.cell,
            PexOptions {
                timeout_ms: job.timeout_ms,
                resistance,
            },
        )?;
        self.verify_log = Some(report.log.clone());
        self.layout_netlist = Some(report.netlist.clone());
        self.last_pex = Some(report.clone());
        Ok(report)
    }

    fn pex_result(&self, report: &PexReport, checked: &Checked) -> Result<Value, EngineError> {
        let mut out = serde_json::to_value(report).map_err(|e| invalid(e.to_string()))?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("pdk".to_owned(), json!(checked.pdk));
            obj.insert("layout".to_owned(), json!(checked.layout));
            obj.insert(
                "layout_warnings".to_owned(),
                json!(self.loaded_layout().map(|l| &l.layout.warnings)),
            );
            obj.insert("log_tail".to_owned(), json!(tail(&report.log)));
        }
        Ok(out)
    }

    /// Run the testbench twice, with the schematic's subcircuit and with the layout's, and keep both
    /// results as one overlay.
    pub(crate) fn cmd_verify_pex_simulate(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.sim_backend.is_none() {
            return Err(SimError::BackendUnavailable(
                "no simulator is attached to this session".to_owned(),
            )
            .into());
        }
        let resistance = parse_bool_param(params, "resistance", false)?;
        let port_map = port_map(params)?;
        let working_dir = optional_str(params, "working_dir")?.map(str::to_owned);
        let (prepared, cfg, spiceinit) = self.prepare_sim_deck(params)?;
        let used = subckt_names(&prepared.deck);
        let job = self.verify_job(params, None)?;
        let job = if optional_str(params, "cell")?.is_none()
            && !has_subckt(&prepared.deck, &job.cell)
        {
            // The top of the layout is not in the testbench; take a cell that is.
            let layout = &self
                .loaded_layout()
                .ok_or_else(|| invalid("no layout"))?
                .layout;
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
        let pex = self.extract_wires(&job, resistance)?;
        let mut out = self.pex_result(&pex, &Checked::of(&job))?;
        if !pex.complete {
            return Ok(out);
        }
        let after = splice_extracted(&prepared.deck, &pex, &port_map)?;

        let spiceinit = spiceinit.map(|s| s.text).filter(|s| !s.trim().is_empty());
        let mut merged = WaveformDataset::new();
        let mut log = String::new();
        let mut runs = Vec::new();
        for (label, deck) in [(BEFORE, &prepared.deck), (AFTER, &after)] {
            let backend = self.sim_backend.as_deref().ok_or_else(|| {
                SimError::BackendUnavailable("simulation backend missing".to_owned())
            })?;
            let run = backend.run(&SimRequest {
                deck: deck.clone(),
                timeout_ms: cfg.effective_timeout_ms(),
                working_dir: working_dir.clone(),
                extra_files: Vec::new(),
                cosim: Default::default(),
                spiceinit: spiceinit.clone(),
            })?;
            let options = RawLoadOptions {
                corner_label: Some(label.to_owned()),
                ..RawLoadOptions::in_memory()
            };
            for plot in parse_raw_bytes_with_options(&run.raw_bytes, &options)?.plots {
                merged.push_plot(plot)?;
            }
            log.push_str(&format!("=== {label} ===\n{}\n", run.log));
            runs.push(json!({ "run": label, "duration_ms": run.duration_ms }));
        }
        let summary = summarize_dataset(&merged, false);
        self.sim_dataset = Some(merged);
        self.sim_last_deck = Some(after);
        self.sim_last_log = Some(log);
        self.sim_last_raw_bytes = None;
        self.mark_sim_fresh();
        self.bump_revision();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("runs".to_owned(), json!(runs));
            obj.insert(
                "plots".to_owned(),
                summary.get("plots").cloned().unwrap_or_default(),
            );
            obj.insert("diagnostics".to_owned(), json!(prepared.diagnostics));
        }
        Ok(out)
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
