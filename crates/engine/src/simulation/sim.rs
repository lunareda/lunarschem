// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulation configuration, preparation, execution, and `.raw` loading commands
//! (`sim.config.*`, `sim.prepare`, `sim.run`, `sim.load_raw`, `sim.clear`).
//!
//! Simulation commands never mutate the schematic document or push entries onto
//! `History`. Instead, they update transient simulation state and track
//! `sim_document_revision` so `stale` flips to `true` as soon as the schematic changes.

use std::io::BufRead;

use ferroschem_netlist::{ConnectivityDiagnostic, SpiceOptions, generate_spice_with_evaluator};
use ferroschem_sim::{
    AcConfig, AnalysisConfig, AnalysisMode, CornerSpec, DcConfig, MAX_RAW_BYTES, PrepareDiagnostic,
    PreparedDeck, RawLoadOptions, SanitizedSpiceInit, SimError, SimRequest, TranConfig,
    build_spiceinit_with_models, corner_decks, default_pvt_corners, expand_pdk_model_vars,
    parse_raw_bytes, parse_raw_bytes_with_options, parse_raw_reader, prepare_deck,
    validate_corners,
};
use ferroschem_sim::{DEFAULT_TRTOL, IntegrationMethod};
#[cfg(not(target_arch = "wasm32"))]
use ferroschem_sim::{MAX_SPICEINIT_BYTES, discover_pdk_spiceinit_checked, model_dirs_of_deck};
use ferrowave::{MAX_PLOTS_PER_DATASET, Plot, WaveformDataset};
use serde_json::{Value, json};

use crate::library::{SessionResolver, builtin_fundamentals};
use crate::project::{SessionScriptHost, default_session_vfs};
use crate::{EngineError, Session, base64, parse_bool_param};

impl Session {
    /// The integration method and `trtol` a run uses, from this session, the project, or ngspice.
    #[must_use]
    pub fn solver_in_effect(&self) -> (IntegrationMethod, String) {
        let project = &self.project_config().sim;
        let method = self
            .sim_config
            .method
            .or_else(|| IntegrationMethod::from_id(project.method.as_deref()?));
        let trtol = self.sim_config.trtol.as_ref().or(project.trtol.as_ref());
        (
            method.unwrap_or_default(),
            trtol.map_or_else(|| DEFAULT_TRTOL.to_owned(), Clone::clone),
        )
    }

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
        let (prepared, cfg, spiceinit_opt) = self.prepare_sim_deck(params)?;
        let cosim = self.cosim_prepare_json(params, &prepared.deck)?;
        Ok(json!({
            "cosim": cosim,
            "deck": prepared.deck,
            "analysis_summary": prepared.analysis_summary,
            "diagnostics": prepared.diagnostics,
            "timeout_ms": cfg.effective_timeout_ms(),
            "spiceinit": spiceinit_opt.as_ref().map(|s| s.text.as_str()).filter(|s| !s.trim().is_empty()),
            "spiceinit_wasm": spiceinit_opt.as_ref().map(|s| s.wasm_text.as_str()).filter(|s| !s.trim().is_empty()),
            "osdi_libs": spiceinit_opt.as_ref().map(|s| &s.osdi_libs),
            "codemodels": spiceinit_opt.as_ref().map(|s| &s.codemodels),
        }))
    }

    pub(crate) fn cmd_sim_run(&mut self, params: &Value) -> Result<Value, EngineError> {
        let (prepared, cfg, spiceinit_opt) = self.prepare_sim_deck(params)?;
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
        let (deck, cosim, libraries) = if jobs.is_empty() {
            (
                prepared.deck.clone(),
                ferroschem_sim::CosimRun::default(),
                Vec::new(),
            )
        } else {
            self.build_cosim(&prepared.deck, &jobs)?
        };
        let req = SimRequest {
            deck,
            timeout_ms: cfg.effective_timeout_ms(),
            working_dir,
            extra_files: Vec::new(),
            cosim,
            spiceinit: spiceinit_opt
                .map(|s| s.text)
                .filter(|s| !s.trim().is_empty()),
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
        self.sim_live = false;
        self.sim_last_deck = Some(prepared.deck);
        self.sim_last_log = Some(output.log.clone());
        self.sim_last_raw_bytes = Some(output.raw_bytes);
        let digital_traces = match &output.digital_vcd {
            Some(vcd) => self.merge_digital_into_results(vcd)?,
            None => 0,
        };
        let summary = if digital_traces > 0 {
            summarize_dataset(self.require_sim_dataset()?, false)
        } else {
            summary
        };
        self.mark_sim_fresh();
        self.bump_revision();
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
            "digital_blocks": blocks,
            "digital_traces": digital_traces,
        }))
    }

    pub(crate) fn cmd_sim_load_raw(&mut self, params: &Value) -> Result<Value, EngineError> {
        let append = parse_bool_param(params, "append", false)?;
        let corner_label = match params.get("corner") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`corner` must be a non-empty string".into())
                    })?,
            ),
        };
        let max_points_per_signal = match params.get("max_points") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let n = v
                    .as_u64()
                    .and_then(|u| usize::try_from(u).ok())
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`max_points` must be a positive integer".into())
                    })?;
                if n < 2 {
                    return Err(EngineError::InvalidParams(
                        "`max_points` must be >= 2".into(),
                    ));
                }
                Some(n)
            }
        };
        let signal_filter: Option<Vec<String>> = match params.get("signals") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let arr = v.as_array().ok_or_else(|| {
                    EngineError::InvalidParams("`signals` must be an array of strings".into())
                })?;
                let list = arr
                    .iter()
                    .map(|item| {
                        item.as_str().map(ToOwned::to_owned).ok_or_else(|| {
                            EngineError::InvalidParams("`signals` entries must be strings".into())
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Some(list)
            }
        };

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

        let opts = RawLoadOptions {
            max_points_per_signal,
            signal_filter,
            corner_label,
            max_bytes: MAX_RAW_BYTES as u64,
        };
        let dataset = parse_raw_bytes_with_options(&bytes, &opts)?;
        let log = params
            .get("log")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let vcd = match params.get("vcd_base64") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let b64 = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`vcd_base64` must be a string".into())
                })?;
                if b64.len() > ferroschem_sim::cosim::MAX_DIGITAL_VCD_BYTES.saturating_mul(2) {
                    return Err(SimError::LimitExceeded("digital waveform exceeds its cap").into());
                }
                Some(base64::decode(b64).map_err(|e| {
                    EngineError::InvalidParams(format!("invalid `vcd_base64`: {e}"))
                })?)
            }
        };
        let mut summary = self.install_loaded_dataset(
            dataset,
            append,
            if !append { Some(bytes) } else { None },
            log,
        )?;
        if let Some(vcd) = vcd
            && self.merge_digital_into_results(&vcd)? > 0
        {
            summary = summarize_dataset(self.require_sim_dataset()?, false);
        }
        Ok(summary)
    }

    /// Stream and load `.raw` waveform data directly from a [`BufRead`] source
    /// (supporting multi-GiB files with online downsampling and optional corner append).
    pub fn load_raw_reader<R: BufRead>(
        &mut self,
        reader: R,
        opts: &RawLoadOptions,
        append: bool,
        log: Option<String>,
    ) -> Result<Value, EngineError> {
        let dataset = parse_raw_reader(reader, opts)?;
        self.install_loaded_dataset(dataset, append, None, log)
    }

    pub(crate) fn install_loaded_dataset(
        &mut self,
        dataset: WaveformDataset,
        append: bool,
        raw_bytes: Option<Vec<u8>>,
        log: Option<String>,
    ) -> Result<Value, EngineError> {
        if append {
            let mut merged = self.sim_dataset.take().unwrap_or_default();
            for plot in dataset.plots {
                if merged.plots.len() >= MAX_PLOTS_PER_DATASET {
                    self.sim_dataset = Some(merged);
                    return Err(SimError::LimitExceeded(
                        "merged plot count exceeds MAX_PLOTS_PER_DATASET",
                    )
                    .into());
                }
                merged.push_plot(plot)?;
            }
            self.sim_dataset = Some(merged);
            self.sim_last_raw_bytes = None;
        } else {
            self.sim_dataset = Some(dataset);
            self.sim_live = false;
            self.sim_last_raw_bytes = raw_bytes;
        }
        if let Some(log_text) = log {
            self.sim_last_log = Some(log_text);
        }
        self.mark_sim_fresh();
        self.bump_revision();
        let ds = self.require_sim_dataset()?;
        Ok(summarize_dataset(ds, false))
    }

    pub(crate) fn cmd_sim_corners_list(&self) -> Result<Value, EngineError> {
        Ok(json!({ "corners": self.sim_corners }))
    }

    pub(crate) fn cmd_sim_corners_set(&mut self, params: &Value) -> Result<Value, EngineError> {
        let next: Vec<CornerSpec> =
            if let Some(preset) = params.get("preset").and_then(Value::as_str) {
                if preset.eq_ignore_ascii_case("pvt") {
                    default_pvt_corners()
                } else {
                    return Err(EngineError::InvalidParams(format!(
                        "unknown corner preset `{preset}` (expected \"pvt\")"
                    )));
                }
            } else if let Some(arr_val) = params.get("corners") {
                serde_json::from_value(arr_val.clone())
                    .map_err(|e| EngineError::InvalidParams(format!("invalid `corners`: {e}")))?
            } else {
                return Err(EngineError::InvalidParams(
                    "expected `corners` array or `preset: \"pvt\"`".into(),
                ));
            };
        validate_corners(&next)?;
        self.sim_corners = next;
        self.bump_revision();
        self.cmd_sim_corners_list()
    }

    pub(crate) fn cmd_sim_corners_prepare(&mut self, params: &Value) -> Result<Value, EngineError> {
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
        let (prepared, cfg, spiceinit_opt) = self.prepare_sim_deck(params)?;
        let cosim = self.cosim_prepare_json(params, &prepared.deck)?;
        let decks = corner_decks(&prepared.deck, &enabled)?;
        let mut items = Vec::with_capacity(enabled.len());
        for (corner, corner_deck) in enabled.iter().zip(decks) {
            items.push(json!({
                "corner": corner.name,
                "temp_c": corner.temp_c,
                "lib_section": corner.lib_section,
                "deck": corner_deck,
                "timeout_ms": cfg.effective_timeout_ms(),
                "spiceinit": spiceinit_opt.as_ref().map(|s| s.text.as_str()).filter(|s| !s.trim().is_empty()),
                "spiceinit_wasm": spiceinit_opt.as_ref().map(|s| s.wasm_text.as_str()).filter(|s| !s.trim().is_empty()),
            }));
        }
        Ok(json!({
            "cosim": cosim,
            "corners": items,
            "analysis_summary": prepared.analysis_summary,
            "diagnostics": prepared.diagnostics,
        }))
    }

    pub(crate) fn cmd_sim_corners_run(&mut self, params: &Value) -> Result<Value, EngineError> {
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
        if self.sim_backend.is_none() {
            return Err(SimError::BackendUnavailable(
                "no synchronous simulation backend attached to Session (use sim.corners.prepare + sim.load_raw in async hosts)".to_owned(),
            )
            .into());
        }
        let (prepared, cfg, spiceinit_opt) = self.prepare_sim_deck(params)?;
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
        let spiceinit_text = spiceinit_opt
            .map(|s| s.text)
            .filter(|s| !s.trim().is_empty());
        let jobs = self.cosim_jobs(params, &prepared.deck)?;
        let (base_deck, cosim) = if jobs.is_empty() {
            (prepared.deck.clone(), ferroschem_sim::CosimRun::default())
        } else {
            let (deck, run, _) = self.build_cosim(&prepared.deck, &jobs)?;
            (deck, run)
        };

        let mut merged = WaveformDataset::new();
        let mut corner_reports = Vec::with_capacity(enabled.len());
        let mut combined_log = String::new();
        let mut single_raw: Option<Vec<u8>> = None;

        let backend = self
            .sim_backend
            .as_deref()
            .ok_or_else(|| SimError::BackendUnavailable("simulation backend missing".to_owned()))?;
        let backend_name = backend.name().to_owned();

        let decks = corner_decks(&base_deck, &enabled)?;
        for (idx, (corner, corner_deck)) in enabled.iter().zip(decks).enumerate() {
            let req = SimRequest {
                deck: corner_deck,
                timeout_ms: cfg.effective_timeout_ms(),
                working_dir: working_dir.clone(),
                extra_files: Vec::new(),
                cosim: cosim.clone(),
                spiceinit: spiceinit_text.clone(),
            };
            let output = backend.run(&req)?;
            let opts = RawLoadOptions {
                corner_label: Some(corner.name.clone()),
                ..RawLoadOptions::in_memory()
            };
            let mut corner_ds = parse_raw_bytes_with_options(&output.raw_bytes, &opts)?;
            if let Some(vcd) = &output.digital_vcd {
                super::cosim::merge_digital_waveform(
                    &mut corner_ds,
                    vcd,
                    &self.digital_node_nets(),
                )?;
            }
            let plot_count = corner_ds.plots.len();
            for plot in corner_ds.plots {
                merged.push_plot(plot)?;
            }
            if enabled.len() == 1 && idx == 0 {
                single_raw = Some(output.raw_bytes);
            }
            if !output.log.trim().is_empty() {
                if !combined_log.is_empty() {
                    combined_log.push('\n');
                }
                combined_log.push_str(&format!("=== Corner: {} ===\n{}", corner.name, output.log));
            }
            corner_reports.push(json!({
                "corner": corner.name,
                "duration_ms": output.duration_ms,
                "plots": plot_count,
                "simulator_version": output.simulator_version,
            }));
        }

        let summary = summarize_dataset(&merged, false);
        self.sim_dataset = Some(merged);
        self.sim_last_deck = Some(prepared.deck);
        self.sim_last_log = (!combined_log.is_empty()).then_some(combined_log);
        self.sim_last_raw_bytes = single_raw;
        self.mark_sim_fresh();
        self.bump_revision();

        Ok(json!({
            "backend": backend_name,
            "analysis_summary": prepared.analysis_summary,
            "diagnostics": prepared.diagnostics,
            "corners": corner_reports,
            "stale": false,
            "plots": summary["plots"],
        }))
    }

    /// Forget the results, log, deck and raw bytes of the last simulation.
    pub(crate) fn drop_sim_results(&mut self) {
        self.sim_dataset = None;
        self.sim_last_deck = None;
        self.sim_last_log = None;
        self.sim_last_raw_bytes = None;
        self.sim_document_revision = None;
        self.sim_mark = None;
    }

    pub(crate) fn cmd_sim_clear(&mut self) -> Value {
        self.drop_sim_results();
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

    /// Resolve and sanitize PDK `.spiceinit` / `spinit`, OSDI libs, and init options
    /// from the active [`SessionResolver`] / [`ProjectConfig`] (or `explicit_override`), for the
    /// PDK whose models `deck` reads.
    pub fn resolve_spiceinit(
        &self,
        deck: &str,
        explicit_override: Option<&str>,
    ) -> Result<Option<SanitizedSpiceInit>, EngineError> {
        let mut pdk_vars = self.pdk_environment().vars;
        for (k, v) in &self.script_runtime.config.pdk.vars {
            pdk_vars.insert(k.clone(), v.clone());
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut model_dirs = self.pdk_environment().model_dirs;
            for key in [
                "SKYWATER_MODELS",
                "MODELS_NGSPICE",
                "180MCU_MODELS",
                "GF180MCU_MODELS",
                "IHP_MODELS",
                "SG13G2_MODELS",
            ] {
                if let Some(dir) = self.script_runtime.config.pdk.vars.get(key)
                    && !dir.trim().is_empty()
                    && !model_dirs.iter().any(|d| d == dir)
                {
                    model_dirs.push(dir.clone());
                }
            }
            if let Some(root) = self.script_runtime.config.pdk.root.as_deref()
                && let Some(name) = self.script_runtime.config.pdk.name.as_deref()
            {
                let candidate = format!(
                    "{}/{}/libs.tech/ngspice",
                    root.trim_end_matches(['/', '\\']),
                    name
                );
                // The project's own PDK comes before the others that are installed.
                model_dirs.retain(|d| d != &candidate);
                model_dirs.insert(0, candidate);
            }
            let active = self
                .script_runtime
                .config
                .pdk
                .name
                .clone()
                .or_else(|| pdk_vars.get("PDK").cloned())
                .or_else(|| std::env::var("PDK").ok())
                .filter(|name| !name.trim().is_empty());
            let model_dirs = model_dirs_of_deck(deck, &model_dirs, active.as_deref());
            let osdi_libs = self.osdi_libs_of_deck(deck)?;

            let explicit =
                explicit_override.or(self.script_runtime.config.sim.spiceinit.as_deref());
            if let Some((init_path, base_dir)) =
                discover_pdk_spiceinit_checked(&model_dirs, explicit)?
            {
                let raw = read_bounded_spiceinit(&init_path)?;
                let base_str = base_dir.to_string_lossy().into_owned();
                infer_pdk_root_and_name_from_ngspice_dir(&base_str, &mut pdk_vars);
                return Ok(build_spiceinit_with_models(
                    Some(&raw),
                    Some(&base_str),
                    &osdi_libs,
                    &self.script_runtime.config.sim.codemodels,
                    &self.script_runtime.config.sim.extra_options,
                    &pdk_vars,
                )?);
            }

            Ok(build_spiceinit_with_models(
                None,
                None,
                &osdi_libs,
                &self.script_runtime.config.sim.codemodels,
                &self.script_runtime.config.sim.extra_options,
                &pdk_vars,
            )?)
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = deck;
            let raw_init = explicit_override
                .or(self.script_runtime.config.sim.spiceinit.as_deref())
                .filter(|s| {
                    s.contains('\n')
                        || s.trim_start().starts_with("set")
                        || s.trim_start().starts_with("option")
                });
            Ok(build_spiceinit_with_models(
                raw_init,
                None,
                &self.script_runtime.config.sim.osdi_libs,
                &self.script_runtime.config.sim.codemodels,
                &self.script_runtime.config.sim.extra_options,
                &pdk_vars,
            )?)
        }
    }

    pub(crate) fn prepare_sim_deck(
        &mut self,
        params: &Value,
    ) -> Result<(PreparedDeck, AnalysisConfig, Option<SanitizedSpiceInit>), EngineError> {
        let mut cfg = match params.get("config") {
            None | Some(Value::Null) => self.sim_config.clone(),
            Some(patch) => merge_analysis_config(&self.sim_config, patch)?,
        };
        let project = &self.project_config().sim;
        if cfg.method.is_none()
            && let Some(id) = &project.method
        {
            cfg.method = Some(IntegrationMethod::from_id(id).ok_or_else(|| {
                EngineError::InvalidParams(format!(
                    "unknown `method` `{id}` under [sim] in the workspace file (expected trap or gear)"
                ))
            })?);
        }
        if cfg.trtol.is_none() {
            cfg.trtol.clone_from(&project.trtol);
        }
        let hier_path = self.hier_path();
        let families = self.logic_families();
        let connect_rules = self.connect_rules();
        let (raw_deck, netlist_diags, cosim) = match params.get("deck") {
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
                if self.document.as_schematic().is_none() {
                    return Err(EngineError::InvalidParams(
                        "active document is not a schematic (pass `deck` or load a schematic)"
                            .into(),
                    ));
                }
                self.ensure_all_sheet_symbols_loaded();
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
                let bus_replacement_char =
                    self.project_config().netlist.bus_replacement_char.clone();
                let mut evaluator = self.script_runtime.evaluator(&vfs, &mut host);
                let netlist = generate_spice_with_evaluator(
                    sch,
                    &resolver,
                    &SpiceOptions {
                        top_name,
                        logic_families: families,
                        connect_rules,
                        bus_replacement_char,
                        ..SpiceOptions::default()
                    },
                    Some(&mut evaluator),
                )?;
                (netlist.text, netlist.diagnostics, netlist.cosim)
            }
            Some(v) => (
                v.as_str()
                    .ok_or_else(|| EngineError::InvalidParams("`deck` must be a string".into()))?
                    .to_owned(),
                Vec::new(),
                ferroschem_netlist::CosimReport::default(),
            ),
        };
        let mut cosim_warnings = cosim.warnings.clone();
        let raw_deck = match params.get("one_way") {
            None | Some(Value::Null | Value::Bool(false)) => raw_deck,
            Some(opts) => {
                let scope = opts.get("scope").and_then(Value::as_str).map(str::trim);
                let wave = self
                    .hdl_last_wave
                    .as_ref()
                    .or(self.sim_dataset.as_ref())
                    .filter(|w| w.plots.iter().any(|p| !p.digital.is_empty()))
                    .ok_or_else(|| {
                        EngineError::InvalidParams(
                            "a one-way run replays the block's testbench run; run the \
                             testbench first, or load its VCD or FST file"
                                .into(),
                        )
                    })?;
                let (deck, report) =
                    super::one_way::one_way_deck(&raw_deck, wave, scope.filter(|s| !s.is_empty()))?;
                cosim_warnings.extend(report.warnings);
                deck
            }
        };
        self.sim_cosim = cosim;
        let mut pdk_vars = self.pdk_environment().vars;
        for (k, v) in &self.script_runtime.config.pdk.vars {
            pdk_vars.insert(k.clone(), v.clone());
        }
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut other_roots = self.pdk_environment().other_roots;
        // A project may name its own `$PDK_ROOT`; the PDKs in it are the ones meant.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(root) = pdk_vars.get("PDK_ROOT") {
            other_roots.retain(|name, _| !std::path::Path::new(root).join(name).is_dir());
        }
        let (expanded_deck, pdk_diags) = expand_pdk_model_vars(&raw_deck, &pdk_vars, &other_roots);
        let mut prepared = prepare_deck(&expanded_deck, &cfg)?;
        let explicit_spiceinit = params.get("spiceinit").and_then(Value::as_str);
        let spiceinit_opt = self.resolve_spiceinit(&prepared.deck, explicit_spiceinit)?;

        let mut extra_diags: Vec<PrepareDiagnostic> = netlist_diags
            .into_iter()
            .map(|diag| PrepareDiagnostic {
                severity: "warning".to_owned(),
                line: None,
                message: describe_connectivity(&diag),
            })
            .collect();
        for message in cosim_warnings {
            extra_diags.push(PrepareDiagnostic {
                severity: "warning".to_owned(),
                line: None,
                message,
            });
        }
        for message in pdk_diags {
            extra_diags.push(PrepareDiagnostic {
                severity: "warning".to_owned(),
                line: None,
                message,
            });
        }
        // The project folder, or else the schematic's own folder.
        let project_dir = params
            .get("project_dir")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| self.project_folder())
            .or_else(|| {
                params
                    .get("working_dir")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            });
        if let Some(dir) = project_dir.filter(|d| !d.is_empty()) {
            extra_diags.extend(
                outside_include_warnings(&raw_deck, &dir, pdk_vars.values())
                    .into_iter()
                    .map(|message| PrepareDiagnostic {
                        severity: "warning".to_owned(),
                        line: None,
                        message,
                    }),
            );
        }
        if let Some(init) = &spiceinit_opt {
            // They name what the simulator inside the browser leaves out.
            let severity = if cfg!(target_arch = "wasm32") {
                "warning"
            } else {
                "info"
            };
            for message in &init.diagnostics {
                extra_diags.push(PrepareDiagnostic {
                    severity: severity.to_owned(),
                    line: None,
                    message: message.clone(),
                });
            }
        }
        if !extra_diags.is_empty() {
            extra_diags.extend(prepared.diagnostics);
            prepared.diagnostics = extra_diags;
        }
        Ok((prepared, cfg, spiceinit_opt))
    }
}

/// Warnings for the `.include` / `.lib` lines of the user's deck that read a file
/// outside the project folder: ngspice follows them here, but the files do not go
/// with the project. Files under `skip_roots` (an installed PDK) are left out.
#[must_use]
pub fn outside_include_warnings<'a>(
    deck: &str,
    project_dir: &str,
    skip_roots: impl IntoIterator<Item = &'a String> + Clone,
) -> Vec<String> {
    ferroschem_sim::extmodel::includes_outside_folder(deck, project_dir)
        .into_iter()
        .filter(|(_, path)| {
            let clean = ferroschem_sim::extmodel::clean_path(path);
            !skip_roots.clone().into_iter().any(|root| {
                let root = ferroschem_sim::extmodel::clean_path(root);
                !root.is_empty() && clean.starts_with(&root)
            })
        })
        .map(|(_, path)| {
            format!(
                "`{path}` is outside the project folder: it is read on this computer, but it \
                 will not be included when the project is shared or opened in the web app"
            )
        })
        .collect()
}

/// A netlist diagnostic in words.
#[must_use]
pub fn describe_connectivity(diag: &ConnectivityDiagnostic) -> String {
    match diag {
        ConnectivityDiagnostic::UnresolvedSymbol {
            instance_index,
            instance_name,
            symbol,
        } => {
            let label = instance_name.as_deref().unwrap_or("<unnamed>");
            format!("unresolved symbol `{symbol}` on instance #{instance_index} (`{label}`)")
        }
        ConnectivityDiagnostic::NetShort {
            canonical_net,
            shorted_labels,
        } => format!(
            "net short on `{canonical_net}` across labels [{}]",
            shorted_labels.join(", ")
        ),
        ConnectivityDiagnostic::NonFiniteGeometry { kind, index } => {
            format!("non-finite geometry on {kind} #{index}")
        }
        ConnectivityDiagnostic::InvalidBusLabel { net, message } => {
            format!("invalid bus label `{net}`: {message}")
        }
        ConnectivityDiagnostic::ScriptEvalError {
            instance_index,
            instance_name,
            message,
            ..
        } => {
            let label = instance_name.as_deref().unwrap_or("<unnamed>");
            format!("script evaluation error on instance #{instance_index} (`{label}`): {message}")
        }
        ConnectivityDiagnostic::UnsupportedFeature { feature, detail } => {
            format!("unsupported feature `{feature}`: {detail}")
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_bounded_spiceinit(path: &std::path::Path) -> Result<String, EngineError> {
    use std::fs::File;
    use std::io::Read as _;

    let file = File::open(path)
        .map_err(|e| SimError::InvalidConfig(format!("failed to open {}: {e}", path.display())))?;
    let mut buf = Vec::new();
    file.take(MAX_SPICEINIT_BYTES.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| SimError::InvalidConfig(format!("failed to read {}: {e}", path.display())))?;
    if buf.len() > MAX_SPICEINIT_BYTES {
        return Err(SimError::LimitExceeded("spiceinit exceeds MAX_SPICEINIT_BYTES").into());
    }
    String::from_utf8(buf).map_err(|_| {
        SimError::InvalidConfig(format!("{} is not valid UTF-8", path.display())).into()
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn infer_pdk_root_and_name_from_ngspice_dir(
    base_dir: &str,
    pdk_vars: &mut std::collections::BTreeMap<String, String>,
) {
    let norm = base_dir.replace('\\', "/");
    let trimmed = norm.trim_end_matches('/');
    if let Some(prefix) = trimmed.strip_suffix("/libs.tech/ngspice")
        && let Some((root, name)) = prefix.rsplit_once('/')
        && !root.is_empty()
        && !name.is_empty()
    {
        // The file means its own PDK, also while `$PDK` names another one.
        pdk_vars.insert("PDK_ROOT".to_owned(), root.to_owned());
        pdk_vars.insert("PDK".to_owned(), name.to_owned());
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
    if let Some(method) = obj.get("method") {
        next.method = serde_json::from_value(method.clone())
            .map_err(|e| EngineError::InvalidParams(format!("invalid `method`: {e}")))?;
    }
    if let Some(trtol) = obj.get("trtol") {
        next.trtol = match trtol {
            Value::Null => None,
            Value::String(s) => Some(s.trim().to_owned()),
            Value::Number(n) => Some(n.to_string()),
            _ => {
                return Err(EngineError::InvalidParams(
                    "`trtol` must be a number".into(),
                ));
            }
        };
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
            let digital: Vec<Value> = plot
                .digital
                .iter()
                .map(|group| {
                    json!({
                        "name": group.name,
                        "scope": group.scope,
                        "traces": group.traces.iter().map(|t| json!({
                            "name": t.name,
                            "width": t.width,
                            "changes": t.changes.len(),
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({
                "index": index,
                "title": plot.title,
                "plot_name": plot.plot_name,
                "corner": plot.corner,
                "date": plot.date,
                "point_count": plot.point_count(),
                "source_points": plot.source_points,
                "downsampled": plot.downsampled,
                "default_x_scale": plot.default_x_scale,
                "x_kind": plot.x_kind(),
                "x_signal": plot.x_signal().map(|s| s.name.as_str()),
                "signals": signals,
                "digital": digital,
            })
        })
        .collect();
    json!({
        "stale": stale,
        "plots": plots,
    })
}

#[cfg(test)]
pub(crate) mod test_fixtures;

#[cfg(test)]
mod tests;
