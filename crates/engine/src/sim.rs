// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulation configuration, preparation, execution, and `.raw` loading commands
//! (`sim.config.*`, `sim.prepare`, `sim.run`, `sim.load_raw`, `sim.clear`).
//!
//! Simulation commands never mutate the schematic document or push entries onto
//! `History`. Instead, they update transient simulation state and track
//! `sim_document_revision` so `stale` flips to `true` as soon as the schematic changes.

use ferroschem_netlist::{SpiceOptions, generate_spice_with_evaluator};
use ferroschem_sim::{
    AcConfig, AnalysisConfig, AnalysisMode, DcConfig, MAX_RAW_BYTES, PrepareDiagnostic,
    PreparedDeck, SimError, SimRequest, TranConfig, expand_pdk_model_vars, parse_raw_bytes,
    prepare_deck,
};
use ferroschem_waveform::{Plot, WaveformDataset};
use serde_json::{Value, json};

use crate::library::{SessionResolver, builtin_fundamentals};
use crate::project::{SessionScriptHost, default_session_vfs};
use crate::{EngineError, Session, base64};

impl Session {
    pub(crate) fn cmd_sim_config_get(&self) -> Result<Value, EngineError> {
        let config = serde_json::to_value(&self.sim_config).map_err(|e| {
            EngineError::InvalidParams(format!("failed to serialize sim_config: {e}"))
        })?;
        Ok(json!({
            "config": config,
            "has_backend": self.sim_backend.is_some(),
            "backend_name": self.sim_backend.as_deref().map(ferroschem_sim::SimBackend::name),
            "has_results": self.sim_dataset.is_some(),
            "stale": self.is_sim_stale(),
            "plot_count": self.sim_dataset.as_ref().map_or(0, |d| d.plots.len()),
        }))
    }

    pub(crate) fn cmd_sim_config_set(&mut self, params: &Value) -> Result<Value, EngineError> {
        if params.is_null() {
            return self.cmd_sim_config_get();
        }
        let candidate = merge_analysis_config(&self.sim_config, params)?;
        candidate.validate()?;
        self.sim_config = candidate;
        self.bump_revision();
        self.cmd_sim_config_get()
    }

    pub(crate) fn cmd_sim_prepare(&mut self, params: &Value) -> Result<Value, EngineError> {
        let (prepared, cfg) = self.prepare_sim_deck(params)?;
        Ok(json!({
            "deck": prepared.deck,
            "analysis_summary": prepared.analysis_summary,
            "diagnostics": prepared.diagnostics,
            "timeout_ms": cfg.effective_timeout_ms(),
        }))
    }

    pub(crate) fn cmd_sim_run(&mut self, params: &Value) -> Result<Value, EngineError> {
        let (prepared, cfg) = self.prepare_sim_deck(params)?;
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
        let req = SimRequest {
            deck: prepared.deck.clone(),
            timeout_ms: cfg.effective_timeout_ms(),
            working_dir,
            extra_files: Vec::new(),
        };
        let backend = self.sim_backend.as_deref().ok_or_else(|| {
            SimError::BackendUnavailable(
                "no synchronous simulation backend attached to Session (use sim.prepare + sim.load_raw in async hosts)".to_owned(),
            )
        })?;
        let backend_name = backend.name().to_owned();
        let output = backend.run(&req)?;
        let dataset = parse_raw_bytes(&output.raw_bytes)?;

        let summary = summarize_dataset(&dataset, false);
        self.sim_dataset = Some(dataset);
        self.sim_last_deck = Some(prepared.deck);
        self.sim_last_log = Some(output.log.clone());
        self.sim_last_raw_bytes = Some(output.raw_bytes);
        self.sim_document_revision = Some(self.document_revision());
        self.bump_revision();

        Ok(json!({
            "backend": backend_name,
            "simulator_version": output.simulator_version,
            "exit_code": output.exit_code,
            "duration_ms": output.duration_ms,
            "analysis_summary": prepared.analysis_summary,
            "diagnostics": prepared.diagnostics,
            "log": output.log,
            "stale": false,
            "plots": summary["plots"],
        }))
    }

    pub(crate) fn cmd_sim_load_raw(&mut self, params: &Value) -> Result<Value, EngineError> {
        let bytes = if let Some(b64) = params.get("raw_base64").and_then(Value::as_str) {
            if b64.len() > MAX_RAW_BYTES.saturating_mul(2) {
                return Err(SimError::LimitExceeded(".raw base64 input exceeds cap").into());
            }
            base64::decode(b64)
                .map_err(|e| EngineError::InvalidParams(format!("invalid `raw_base64`: {e}")))?
        } else if let Some(asc) = params.get("raw_ascii").and_then(Value::as_str) {
            asc.as_bytes().to_vec()
        } else {
            return Err(EngineError::InvalidParams(
                "expected `raw_base64` or `raw_ascii` string".into(),
            ));
        };

        let dataset = parse_raw_bytes(&bytes)?;
        let summary = summarize_dataset(&dataset, false);
        let log = params
            .get("log")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        self.sim_dataset = Some(dataset);
        self.sim_last_raw_bytes = Some(bytes);
        if log.is_some() {
            self.sim_last_log = log;
        }
        self.sim_document_revision = Some(self.document_revision());
        self.bump_revision();
        Ok(summary)
    }

    pub(crate) fn cmd_sim_clear(&mut self) -> Value {
        self.sim_dataset = None;
        self.sim_last_deck = None;
        self.sim_last_log = None;
        self.sim_last_raw_bytes = None;
        self.sim_document_revision = None;
        self.bump_revision();
        json!({ "cleared": true })
    }

    pub(crate) fn require_sim_dataset(&self) -> Result<&WaveformDataset, EngineError> {
        self.sim_dataset.as_ref().ok_or_else(|| {
            EngineError::InvalidParams(
                "no simulation results loaded (run `sim.run` or `sim.load_raw` first)".into(),
            )
        })
    }

    fn prepare_sim_deck(
        &mut self,
        params: &Value,
    ) -> Result<(PreparedDeck, AnalysisConfig), EngineError> {
        let cfg = match params.get("config") {
            None | Some(Value::Null) => self.sim_config.clone(),
            Some(patch) => merge_analysis_config(&self.sim_config, patch)?,
        };
        let hier_path = self.hier_path();
        let raw_deck = match params.get("deck") {
            None | Some(Value::Null) => {
                let top_name = match params.get("top_name") {
                    None | Some(Value::Null) => {
                        self.document_name.as_deref().unwrap_or("top").to_owned()
                    }
                    Some(v) => v
                        .as_str()
                        .ok_or_else(|| {
                            EngineError::InvalidParams("`top_name` must be a string".into())
                        })?
                        .to_owned(),
                };
                let sch = self.document.as_schematic().ok_or_else(|| {
                    EngineError::InvalidParams(
                        "active document is not a schematic (pass `deck` or load a schematic)"
                            .into(),
                    )
                })?;
                let resolver = SessionResolver {
                    project: &self.library,
                    external: &self.external_symbols,
                    builtins: &builtin_fundamentals().memory,
                };
                let vfs = default_session_vfs();
                let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_ref());
                let mut evaluator = self.script_runtime.evaluator(&vfs, &mut host);
                let netlist = generate_spice_with_evaluator(
                    sch,
                    &resolver,
                    &SpiceOptions {
                        top_name,
                        ..SpiceOptions::default()
                    },
                    Some(&mut evaluator),
                )?;
                netlist.text
            }
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`deck` must be a string".into()))?
                .to_owned(),
        };
        let mut pdk_vars = self.pdk_environment().vars;
        for (k, v) in &self.script_runtime.config.pdk.vars {
            pdk_vars.insert(k.clone(), v.clone());
        }
        let (expanded_deck, pdk_diags) = expand_pdk_model_vars(&raw_deck, &pdk_vars);
        let mut prepared = prepare_deck(&expanded_deck, &cfg)?;
        if !pdk_diags.is_empty() {
            let mut combined: Vec<PrepareDiagnostic> = pdk_diags
                .into_iter()
                .map(|message| PrepareDiagnostic {
                    severity: "warning".to_owned(),
                    line: None,
                    message,
                })
                .collect();
            combined.extend(prepared.diagnostics);
            prepared.diagnostics = combined;
        }
        Ok((prepared, cfg))
    }
}

pub(crate) fn merge_analysis_config(
    base: &AnalysisConfig,
    patch: &Value,
) -> Result<AnalysisConfig, EngineError> {
    let obj = patch.as_object().ok_or_else(|| {
        EngineError::InvalidParams("simulation config must be a JSON object".into())
    })?;
    let mut next = base.clone();

    if let Some(mode_val) = obj.get("mode") {
        let mode: AnalysisMode = serde_json::from_value(mode_val.clone())
            .map_err(|e| EngineError::InvalidParams(format!("invalid simulation `mode`: {e}")))?;
        next.mode = mode;
    }
    if let Some(tran_val) = obj.get("tran") {
        next.tran = if tran_val.is_null() {
            None
        } else {
            Some(
                serde_json::from_value::<TranConfig>(tran_val.clone()).map_err(|e| {
                    EngineError::InvalidParams(format!("invalid `tran` config: {e}"))
                })?,
            )
        };
    }
    if let Some(ac_val) = obj.get("ac") {
        next.ac = if ac_val.is_null() {
            None
        } else {
            Some(
                serde_json::from_value::<AcConfig>(ac_val.clone())
                    .map_err(|e| EngineError::InvalidParams(format!("invalid `ac` config: {e}")))?,
            )
        };
    }
    if let Some(dc_val) = obj.get("dc") {
        next.dc = if dc_val.is_null() {
            None
        } else {
            Some(
                serde_json::from_value::<DcConfig>(dc_val.clone())
                    .map_err(|e| EngineError::InvalidParams(format!("invalid `dc` config: {e}")))?,
            )
        };
    }
    if let Some(custom_val) = obj.get("custom_directives") {
        next.custom_directives = if custom_val.is_null() {
            None
        } else {
            Some(
                custom_val
                    .as_str()
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`custom_directives` must be a string".into())
                    })?
                    .to_owned(),
            )
        };
    }
    if let Some(save_val) = obj.get("save_signals") {
        next.save_signals = serde_json::from_value(save_val.clone())
            .map_err(|e| EngineError::InvalidParams(format!("invalid `save_signals`: {e}")))?;
    }
    if let Some(opt_val) = obj.get("extra_options") {
        next.extra_options = serde_json::from_value(opt_val.clone())
            .map_err(|e| EngineError::InvalidParams(format!("invalid `extra_options`: {e}")))?;
    }
    if let Some(sc_val) = obj.get("save_currents") {
        next.save_currents = sc_val.as_bool().ok_or_else(|| {
            EngineError::InvalidParams("`save_currents` must be a boolean".into())
        })?;
    }
    if let Some(timeout_val) = obj.get("timeout_ms") {
        next.timeout_ms = if timeout_val.is_null() {
            None
        } else {
            Some(timeout_val.as_u64().ok_or_else(|| {
                EngineError::InvalidParams("`timeout_ms` must be an integer".into())
            })?)
        };
    }

    next.validate()?;
    Ok(next)
}

pub(crate) fn resolve_plot<'a>(
    dataset: &'a WaveformDataset,
    selector: Option<&Value>,
) -> Result<(usize, &'a Plot), EngineError> {
    match selector {
        None | Some(Value::Null) => dataset
            .plots
            .first()
            .map(|p| (0, p))
            .ok_or_else(|| EngineError::InvalidParams("simulation dataset has no plots".into())),
        Some(v) if v.is_u64() => {
            let idx = usize::try_from(v.as_u64().unwrap_or(0))
                .map_err(|_| EngineError::InvalidParams("`plot` index out of range".into()))?;
            let plot = dataset.plots.get(idx).ok_or_else(|| {
                EngineError::InvalidParams(format!("plot index {idx} out of bounds"))
            })?;
            Ok((idx, plot))
        }
        Some(v) if v.is_string() => {
            let query = v.as_str().unwrap_or("").trim().to_ascii_lowercase();
            if query.is_empty() {
                return resolve_plot(dataset, None);
            }
            if let Some(found) = dataset
                .plots
                .iter()
                .enumerate()
                .find(|(_, p)| p.plot_name.to_ascii_lowercase() == query)
            {
                return Ok(found);
            }
            dataset
                .plots
                .iter()
                .enumerate()
                .find(|(_, p)| p.plot_name.to_ascii_lowercase().contains(&query))
                .ok_or_else(|| EngineError::InvalidParams(format!("no plot matching `{query}`")))
        }
        Some(_) => Err(EngineError::InvalidParams(
            "`plot` must be an integer index or plot-name string".into(),
        )),
    }
}

pub(crate) fn summarize_dataset(dataset: &WaveformDataset, stale: bool) -> Value {
    let plots: Vec<Value> = dataset
        .plots
        .iter()
        .enumerate()
        .map(|(index, plot)| {
            let signals: Vec<Value> = plot
                .signals
                .iter()
                .map(|sig| {
                    json!({
                        "name": sig.name,
                        "kind": sig.kind,
                        "unit": sig.unit,
                        "is_complex": sig.data.is_complex(),
                        "len": sig.data.len(),
                    })
                })
                .collect();
            json!({
                "index": index,
                "title": plot.title,
                "plot_name": plot.plot_name,
                "date": plot.date,
                "point_count": plot.point_count(),
                "default_x_scale": plot.default_x_scale,
                "x_signal": plot.x_signal().map(|s| s.name.as_str()),
                "signals": signals,
            })
        })
        .collect();
    json!({
        "stale": stale,
        "plots": plots,
    })
}

#[cfg(test)]
pub(crate) mod test_fixtures {
    use super::*;
    use ferroschem_sim::{SimOutput, SimRequest};

    #[derive(Debug)]
    pub(crate) struct MockSimBackend {
        pub(crate) raw: Vec<u8>,
    }

    impl ferroschem_sim::SimBackend for MockSimBackend {
        fn name(&self) -> &'static str {
            "mock-spice"
        }

        fn run(&self, _request: &SimRequest) -> Result<SimOutput, SimError> {
            Ok(SimOutput {
                raw_bytes: self.raw.clone(),
                log: "Mock ngspice ok".to_owned(),
                exit_code: 0,
                duration_ms: 2,
                simulator_version: Some("mock-47".to_owned()),
            })
        }
    }

    pub(crate) fn sample_ascii_multiplot() -> String {
        "\
Title: * RC test
Plotname: Operating Point
Flags: real
No. Variables: 2
No. Points: 1
Variables:
\t0\tv(in)\tvoltage
\t1\ti(v1)\tcurrent
Values:
0\t1.0
\t-1.0e-3

Title: * RC test
Plotname: AC Analysis
Flags: complex
No. Variables: 2
No. Points: 3
Variables:
\t0\tfrequency\tfrequency\tgrid=3
\t1\tv(out)\tvoltage
Values:
0\t1.0e+02,0.0
\t1.0,0.0
1\t1.0e+05,0.0
\t0.5,-0.5
2\t1.0e+07,0.0
\t0.01,-0.1
"
        .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::test_fixtures::{MockSimBackend, sample_ascii_multiplot};
    use super::*;

    #[test]
    fn sim_run_tracks_stale_without_mutating_history_and_reports_config()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        let cfg_before = s.execute("sim.config.get", &Value::Null)?;
        assert_eq!(
            cfg_before.get("has_backend").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            cfg_before.get("has_results").and_then(Value::as_bool),
            Some(false)
        );

        s.set_sim_backend(Some(Box::new(MockSimBackend {
            raw: sample_ascii_multiplot().into_bytes(),
        })));

        let initial_hist_len = s.history().len();
        let initial_doc_rev = s.document_revision();

        let cfg_after = s.execute("sim.config.set", &json!({ "mode": "op" }))?;
        assert_eq!(
            cfg_after.get("backend_name").and_then(Value::as_str),
            Some("mock-spice")
        );

        let run_res = s.execute(
            "sim.run",
            &json!({ "deck": "* direct\nV1 in 0 1\n.op\n.end\n" }),
        )?;
        assert_eq!(run_res.get("stale").and_then(Value::as_bool), Some(false));
        assert_eq!(s.history().len(), initial_hist_len);
        assert_eq!(s.document_revision(), initial_doc_rev);
        assert!(!s.is_sim_stale());
        assert_eq!(
            s.sim_last_raw_bytes(),
            Some(sample_ascii_multiplot().as_bytes())
        );
        assert!(s.sim_last_deck().is_some_and(|d| d.contains("V1 in 0 1")));
        assert_eq!(s.sim_last_log(), Some("Mock ngspice ok"));

        // Editing the schematic flips `stale` to `true` without clearing the waveform.
        s.execute("sch.wire.add", &json!({ "a": [0, 0], "b": [100, 0] }))?;
        assert!(s.is_sim_stale());
        let sigs = s.execute("sim.signals", &Value::Null)?;
        assert_eq!(sigs.get("stale").and_then(Value::as_bool), Some(true));

        s.execute("sim.clear", &Value::Null)?;
        assert!(s.sim_dataset().is_none());
        assert!(s.sim_last_raw_bytes().is_none());
        assert!(s.sim_last_deck().is_none());
        assert!(s.sim_last_log().is_none());
        Ok(())
    }

    #[test]
    fn sim_load_raw_parses_base64_and_samples_waveform() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        let raw = sample_ascii_multiplot();
        let b64 = base64::encode(raw.as_bytes());
        s.execute(
            "sim.load_raw",
            &json!({ "raw_base64": b64, "log": "loaded raw" }),
        )?;
        assert_eq!(s.sim_last_raw_bytes(), Some(raw.as_bytes()));
        assert_eq!(s.sim_last_log(), Some("loaded raw"));
        let pt = s.execute(
            "sim.sample",
            &json!({ "plot": 1, "signal": "out", "x": 100000.0 }),
        )?;
        assert_eq!(pt.get("is_complex").and_then(Value::as_bool), Some(true));
        let re = pt.get("re").and_then(Value::as_f64).ok_or("missing re")?;
        assert!((re - 0.5).abs() < 1e-6);
        Ok(())
    }
}
