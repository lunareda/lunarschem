// SPDX-License-Identifier: GPL-3.0-or-later
//! `hdl.lint`, `hdl.sim.run` and `hdl.sim.status`: the commands that start a simulator.
//!
//! The engine runs one command at a time, so a run blocks its caller. A host stops one from
//! another thread through [`Session::hdl_cancel_flag`], taken before the run starts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferroschem_hdl::{
    DumpFormat, HdlBackend, HdlOutput, HdlRequest, Severity, Simulator, backend_for,
};
use ferroschem_sim::RawLoadOptions;
use serde_json::{Value, json};

use super::hdl::{invalid, python_tests, string_list};
use crate::simulation::wave_load::{WaveFormat, read_wave_bytes};
use crate::{EngineError, Session, parse_bool_param};

/// Diagnostics listed in a result; the counts are always complete.
const MAX_LISTED_DIAGNOSTICS: usize = 200;
/// The end of the log returned with a result; the whole log stays in the session.
const LOG_TAIL_BYTES: usize = 8 * 1024;

/// The last `max` bytes of `log`, starting on a character boundary.
fn tail(log: &str, max: usize) -> &str {
    let mut start = log.len().saturating_sub(max);
    while !log.is_char_boundary(start) {
        start = start.saturating_add(1);
    }
    log.get(start..).unwrap_or_default()
}

fn output_json(output: &HdlOutput, request: &HdlRequest) -> Value {
    let count = |severity| {
        output
            .diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    };
    let listed: Vec<&ferroschem_hdl::Diagnostic> = output
        .diagnostics
        .iter()
        .take(MAX_LISTED_DIAGNOSTICS)
        .collect();
    json!({
        "ok": output.ok,
        "simulator": request.simulator.id(),
        "version": output.simulator_version,
        "top": request.top,
        "python_test": request.python_test,
        "tests": output.tests,
        "errors": count(Severity::Error),
        "warnings": count(Severity::Warning),
        "diagnostics": listed,
        "stop": output.stop,
        "exit_code": output.exit_code,
        "duration_ms": output.duration_ms,
        "cache_hit": output.cache_hit,
        "dump_format": output.dump_format.map(DumpFormat::id),
        "dump_bytes": output.dump_bytes.len(),
        "log_tail": tail(&output.log, LOG_TAIL_BYTES),
    })
}

impl Session {
    /// Attach the digital simulators `hdl.lint` and `hdl.sim.run` use, such as
    /// `ferroschem_hdl::native::native_backends()` on the desktop. None by default.
    pub fn set_hdl_backends(&mut self, backends: Vec<Arc<dyn HdlBackend>>) {
        self.hdl_backends = backends;
    }

    /// A session with the same sources, project settings and simulators and nothing else, so that a host can
    /// run `hdl.lint` and `hdl.test.run` on a thread of its own.
    #[must_use]
    pub fn for_digital_checks(&self) -> Self {
        let mut session = Self::new();
        session.script_runtime.config = self.script_runtime.config.clone();
        session.lent_sources = self.lent_sources.clone();
        session.hdl_backends = self.hdl_backends.clone();
        session
    }

    /// A flag that stops the running `hdl.lint` or `hdl.sim.run` when set from another
    /// thread. Each run clears it as it starts.
    #[must_use]
    pub fn hdl_cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.hdl_cancel)
    }

    /// The whole log of the last lint or digital run.
    #[must_use]
    pub fn hdl_log(&self) -> Option<&str> {
        self.hdl_last_log.as_deref()
    }

    pub(crate) fn hdl_backend(
        &self,
        simulator: Simulator,
    ) -> Result<Arc<dyn HdlBackend>, EngineError> {
        backend_for(&self.hdl_backends, simulator).ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "{} is not available here; digital runs need the desktop app, the command line or the Local Bridge",
                simulator.id()
            ))
        })
    }

    /// The run `hdl.sim.run` (`run`) or `hdl.lint` would start with these parameters, for a
    /// host that starts it on a worker of its own. The editor's Digital panel uses this.
    pub fn hdl_prepare(&mut self, params: &Value, run: bool) -> Result<HdlRequest, EngineError> {
        let mut sources = self.hdl_sources(params)?;
        self.add_schematic_sources(params, &mut sources)?;
        if sources.sources.is_empty() {
            return Err(EngineError::InvalidParams(
                "no Verilog or VHDL source to compile".into(),
            ));
        }
        self.hdl_request(params, sources, run)
    }

    fn hdl_execute(
        &mut self,
        params: &Value,
        run: bool,
    ) -> Result<(HdlRequest, HdlOutput), EngineError> {
        let request = self.hdl_prepare(params, run)?;
        let backend = self.hdl_backend(request.simulator)?;
        self.hdl_cancel.store(false, Ordering::SeqCst);
        let output = if run {
            backend.run(&request, &self.hdl_cancel)?
        } else {
            backend.lint(&request, &self.hdl_cancel)?
        };
        Ok((request, output))
    }

    pub(crate) fn cmd_hdl_lint(&mut self, params: &Value) -> Result<Value, EngineError> {
        let (request, output) = self.hdl_execute(params, false)?;
        let result = output_json(&output, &request);
        self.hdl_last_log = Some(output.log);
        Ok(result)
    }

    /// Run the testbenches and Python tests one after another. One that cannot be started counts
    /// as failed, and the others still run.
    pub(crate) fn cmd_hdl_test_run(&mut self, params: &Value) -> Result<Value, EngineError> {
        let sources = self.hdl_sources(params)?;
        let defines = self.hdl_defines(params)?;
        let names = match string_list(params, "tests")?.filter(|names| !names.is_empty()) {
            Some(names) => names,
            None => {
                let modules = sources.modules(&defines);
                let modules = modules.into_iter().filter_map(|(_, read)| read.ok());
                let benches = modules.flatten().filter(|m| m.is_testbench_like);
                let mut names: Vec<String> = benches.map(|module| module.name).collect();
                names.extend(python_tests(&sources).into_iter().map(str::to_owned));
                names
            }
        };
        if names.is_empty() {
            return Err(invalid(
                "no testbench found: a module with no ports, or a Python file with cocotb tests",
            ));
        }
        self.hdl_cancel.store(false, Ordering::SeqCst);
        let mut results = Vec::new();
        let mut passed = 0_usize;
        for name in &names {
            let mut params = params.clone();
            params["top"] = json!(name);
            let ran = self.hdl_prepare(&params, true).and_then(|request| {
                let backend = self.hdl_backend(request.simulator)?;
                let output = backend.run(&request, &self.hdl_cancel)?;
                Ok((request, output))
            });
            let mut result = match ran {
                Ok((request, output)) => output_json(&output, &request),
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            result["name"] = json!(name);
            passed = passed.saturating_add(usize::from(result["ok"] == true));
            results.push(result);
            if self.hdl_cancel.load(Ordering::SeqCst) {
                break;
            }
        }
        Ok(json!({
            "ok": passed == names.len(),
            "passed": passed,
            "failed": results.len().saturating_sub(passed),
            "not_run": names.len().saturating_sub(results.len()),
            "results": results,
        }))
    }

    /// Run the testbench and load its waveform as the results, also when a check in it failed.
    pub(crate) fn cmd_hdl_sim_run(&mut self, params: &Value) -> Result<Value, EngineError> {
        let append = parse_bool_param(params, "append", false)?;
        let (request, output) = self.hdl_execute(params, true)?;
        let mut result = output_json(&output, &request);
        if output.stop.is_none() && !output.dump_bytes.is_empty() {
            let format = match output.dump_format {
                Some(DumpFormat::Fst) => Some(WaveFormat::Fst),
                Some(DumpFormat::Vcd) => Some(WaveFormat::Vcd),
                None => WaveFormat::sniff(&output.dump_bytes),
            }
            .ok_or_else(|| EngineError::WaveFile("the simulator wrote no VCD or FST".into()))?;
            let dataset =
                read_wave_bytes(&output.dump_bytes, format, &RawLoadOptions::default(), None)?;
            let log = format!(
                "{} run of {}",
                request.simulator.id(),
                request.top.as_deref().unwrap_or("the design")
            );
            self.hdl_last_wave = Some(dataset.clone());
            let loaded = self.install_loaded_dataset(dataset, append, None, Some(log))?;
            if let Some(obj) = result.as_object_mut() {
                obj.insert("loaded".to_owned(), loaded);
            }
        }
        let summary = result.as_object().map(|obj| {
            let keep = [
                "ok",
                "simulator",
                "version",
                "top",
                "errors",
                "warnings",
                "stop",
                "duration_ms",
                "dump_format",
            ];
            obj.iter()
                .filter(|(k, _)| keep.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<serde_json::Map<_, _>>()
        });
        self.hdl_last_run = summary.map(Value::Object);
        self.hdl_last_log = Some(output.log);
        Ok(result)
    }

    /// Each attached simulator with its version, or why it cannot be started, and the last run.
    pub(crate) fn cmd_hdl_sim_status(&self) -> Value {
        let simulators: Vec<Value> = self
            .hdl_backends
            .iter()
            .map(|b| match b.version() {
                Ok(version) => {
                    json!({ "id": b.simulator().id(), "found": true, "version": version })
                }
                Err(e) => {
                    json!({ "id": b.simulator().id(), "found": false, "error": e.to_string() })
                }
            })
            .collect();
        json!({ "simulators": simulators, "last_run": self.hdl_last_run })
    }
}
