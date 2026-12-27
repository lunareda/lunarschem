// SPDX-License-Identifier: GPL-3.0-or-later
//! `verify.pex.extract` and `verify.pex.simulate`: the wires of the layout, and what they change.

use std::collections::BTreeMap;

use lunarlayout_verify::{
    LayoutSource, Pdk, PexOptions, PexReport, ToolHost, VerifyError, has_subckt, lvs::subckt_names,
    run_pex,
};
use lunarschem_sim::{CornerSpec, corner_decks};
use serde_json::{Value, json};

use crate::check_run::{CheckKind, Checked, VerifyRun};
use crate::layout::optional_str;
use crate::long_run::LongRun;
use crate::registry::CommandMeta;
use crate::sim::summarize_dataset;
use crate::simulation::sim_run::{NO_BOTH_CORNERS, overlaid};
use crate::simulation::with_layouts::{
    AFTER, BEFORE, Circuit, Extractor, SimulatedCircuit, UsedLayout, names_param, no_testbench,
    splice, with_parameters,
};
use crate::verify::{Job, invalid, schema, tail};
use crate::{EngineError, Session, parse_bool_param};

pub(crate) fn check_connections_schema() -> Value {
    json!({
        "type": "boolean",
        "description": "Read a GDSII layout a second time to check its connections (default true)"
    })
}

pub(crate) fn catalog() -> Vec<CommandMeta> {
    let resistance =
        json!({ "type": "boolean", "description": "Wire resistance as well as capacitance" });
    let check = check_connections_schema();
    vec![
        CommandMeta {
            id: "verify.pex.extract",
            label: "Extract Parasitics with Magic",
            category: "verify",
            mutates_document: false,
            params_schema: schema(json!({ "resistance": resistance, "check_connections": check })),
        },
        CommandMeta {
            id: "verify.pex.simulate",
            label: "Simulate With and Without the Layout's Wires",
            category: "verify",
            mutates_document: false,
            params_schema: schema(json!({
                "resistance": resistance,
                "check_connections": check,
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
            params_schema: with_parameters(schema(json!({
                "corners": { "type": "boolean", "description": "A deck for each corner of sim.corners.set" },
                "working_dir": { "type": "string" },
                "deck": { "type": "string", "description": "A SPICE testbench instead of the open schematic" },
                "config": { "type": "object", "description": "Analyses, as in sim.run" }
            }))),
        },
    ]
}

/// Extract the wires of `cell` ([`run_pex`]). A netlist with lost connections is no complete one.
pub(crate) fn extract(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    options: PexOptions,
) -> Result<PexReport, VerifyError> {
    let resistance = options.resistance;
    let mut report = run_pex(host, source, pdk, cell, options)?;
    if resistance && loses_nets(&report.netlist) {
        report.problems.push(format!(
            "Magic lost connections of `{cell}` while it worked out the resistance of its wires, which \
             happens when the ground of a cell is not one of its pins. Extract it without wire resistance"
        ));
        report.complete = false;
    }
    Ok(report)
}

/// Whether a device in `netlist` hangs on `error`, which Magic writes for a terminal whose net it
/// cannot find once the nets are split into resistors.
fn loses_nets(netlist: &str) -> bool {
    netlist
        .lines()
        .filter(|line| !line.starts_with(['*', '.']))
        .any(|line| line.split_whitespace().skip(1).any(|word| word == "error"))
}

/// Refuse a pin in `port_map` that the layout does not have: it would do nothing, unseen.
fn check_ports(pex: &PexReport, port_map: &BTreeMap<String, String>) -> Result<(), EngineError> {
    let known = |pin: &&String| pex.ports.iter().any(|port| port.eq_ignore_ascii_case(pin));
    match port_map.keys().find(|pin| !known(pin)) {
        Some(pin) => Err(invalid(format!(
            "the layout of `{}` has no pin `{pin}`; its pins are {}",
            pex.cell,
            pex.ports.join(", ")
        ))),
        None => Ok(()),
    }
}

impl Session {
    pub(crate) fn prepare_pex(&mut self, params: &Value) -> Result<VerifyRun, EngineError> {
        let resistance = parse_bool_param(params, "resistance", false)?;
        let single_reading = !parse_bool_param(params, "check_connections", true)?;
        let mut job = self.verify_job(params)?;
        job.extraction = self.extraction_key(params, &job.cell, resistance)?;
        Ok(VerifyRun {
            command: "verify.pex.extract",
            job,
            kind: CheckKind::Pex {
                resistance,
                single_reading,
            },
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
        self.keep_report(checked.extraction.clone(), report);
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
        let resistance = parse_bool_param(params, "resistance", false)?;
        let single_reading = !parse_bool_param(params, "check_connections", true)?;
        let port_map = names_param(params, "port_map")?;
        let mut sim_params = params.clone();
        if let Some(obj) = sim_params.as_object_mut() {
            obj.remove("circuit");
        }
        let (ready, _) = self.sim_ready(&sim_params, "verify.pex.decks")?;
        let deck = ready.prepared.deck.clone();
        let off_chip = self.sim_off_chip.clone();
        let used = subckt_names(&deck);
        let job = self.verify_job(params)?;
        let job = if optional_str(params, "cell")?.is_none() && !has_subckt(&deck, &job.cell) {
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
        if !has_subckt(&deck, &job.cell) {
            return Err(invalid(no_testbench(&job.cell)));
        }
        let key = self.extraction_key(params, &job.cell, resistance)?;
        let diagnostics = json!(ready.prepared.diagnostics);
        Ok(LongRun::new(
            move |stop| {
                let options = PexOptions {
                    timeout_ms: job.timeout_ms,
                    resistance,
                    single_reading,
                };
                let host = job.host.as_ref();
                let pex = extract(host, &job.source, &job.pdk, &job.cell, options)?;
                let runs = if pex.complete {
                    check_ports(&pex, &port_map)?;
                    let after = splice(&deck, &pex, &port_map, &off_chip)?;
                    let decks = vec![(BEFORE, deck), (AFTER, after.deck)];
                    let circuit = SimulatedCircuit {
                        circuit: Circuit::Both,
                        layouts: vec![UsedLayout::of(
                            &pex,
                            &job.source.path,
                            key.as_ref(),
                            after.lost,
                        )],
                    };
                    Some(overlaid(ready, decks, circuit, stop)?)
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

    /// The decks of a run, for an app that runs the simulator itself. `circuit` says which, as in
    /// `sim.run`; the extractions have to be made before ([`Self::prepare_extractions`]). Without it, the
    /// testbench twice: as it is, and with the last extraction in place of its cell.
    pub(crate) fn cmd_verify_pex_decks(&mut self, params: &Value) -> Result<Value, EngineError> {
        let (prepared, cfg, spiceinit) = self.prepare_sim_deck(params)?;
        let schematic = &prepared.deck;
        let (decks, circuit, cell) = if optional_str(params, "circuit")?.is_some() {
            let layouts = self.choose_layouts(params, schematic, Extractor::Done)?;
            let circuit = layouts.circuit;
            let with = layouts.into_deck(schematic)?;
            let decks = with.decks(circuit, schematic);
            let layouts = with.used;
            (decks, SimulatedCircuit { circuit, layouts }, Value::Null)
        } else {
            let pex = self
                .last_pex
                .clone()
                .ok_or_else(|| invalid("extract the layout's wires first (verify.pex.extract)"))?;
            if !has_subckt(schematic, &pex.cell) {
                return Err(invalid(no_testbench(&pex.cell)));
            }
            let port_map = names_param(params, "port_map")?;
            check_ports(&pex, &port_map)?;
            let after = splice(schematic, &pex, &port_map, &self.sim_off_chip)?;
            let circuit = SimulatedCircuit {
                circuit: Circuit::Both,
                layouts: vec![UsedLayout::of(&pex, &pex.cell, None, after.lost)],
            };
            let decks = vec![(Some(BEFORE), schematic.clone()), (Some(AFTER), after.deck)];
            (decks, circuit, json!(pex.cell))
        };
        let corners: Vec<CornerSpec> = if parse_bool_param(params, "corners", false)? {
            let enabled = self.sim_corners.iter().filter(|c| c.enabled);
            enabled.cloned().collect()
        } else {
            Vec::new()
        };
        if !corners.is_empty() && decks.len() > 1 {
            return Err(invalid(NO_BOTH_CORNERS));
        }
        let text = |wasm: bool| {
            spiceinit
                .as_ref()
                .map(|s| if wasm { &s.wasm_text } else { &s.text })
                .filter(|s| !s.trim().is_empty())
        };
        let mut runs = Vec::new();
        for (label, deck) in decks {
            // Each deck has its own digital blocks: one inside a cell can be in one of them only.
            let cosim = self.cosim_prepare_json(params, &deck)?;
            let labelled: Vec<(Option<&str>, String)> = if corners.is_empty() {
                vec![(label, deck)]
            } else {
                let names = corners.iter().map(|c| Some(c.name.as_str()));
                names.zip(corner_decks(&deck, &corners)?).collect()
            };
            for (run, deck) in labelled {
                runs.push(json!({
                    "run": run,
                    "deck": deck,
                    "timeout_ms": cfg.effective_timeout_ms(),
                    "spiceinit": text(false),
                    "spiceinit_wasm": text(true),
                    "cosim": cosim,
                }));
            }
        }
        let layouts = json!(circuit.layouts);
        let name = circuit.circuit.name();
        self.prepared_circuit = circuit;
        Ok(json!({
            "cell": cell,
            "circuit": name,
            "layouts": layouts,
            "runs": runs,
            "analysis_summary": prepared.analysis_summary,
            "diagnostics": prepared.diagnostics,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::loses_nets;

    #[test]
    fn a_device_on_the_error_net_means_lost_connections() {
        let lost = "* made\n.subckt bias vbias\nX0 vbias vbias 0.t0 error nfet l=1 w=8\n.ends\n";
        assert!(loses_nets(lost));
        let whole = "* error\n.subckt amp in error_out\nX0 error_out in 0 0 nfet l=1 w=8\n.ends\n";
        assert!(!loses_nets(whole));
    }
}
