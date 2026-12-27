// SPDX-License-Identifier: GPL-3.0-or-later
//! `hdl.lint`, `hdl.sim.run` and `hdl.sim.status`: the commands that start a simulator.
//!
//! Run with `execute` they block the caller; `long_run.rs` runs them aside, and lets a host stop them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lunarschem_hdl::{
    DumpFormat, HdlBackend, HdlOutput, HdlRequest, Severity, Simulator, backend_for,
};
use lunarschem_sim::RawLoadOptions;
use lunarwave::WaveformDataset;
use serde_json::{Value, json};

use super::hdl::{invalid, python_tests, string_list};
use crate::long_run::LongRun;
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
    let listed: Vec<&lunarschem_hdl::Diagnostic> = output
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

/// The waveform of a run that came to its end, or why there is none. The verdict of the run is in its
/// log, so a waveform that cannot be read does not make the run an error.
fn waves_of(output: &HdlOutput) -> (Option<WaveformDataset>, Option<String>) {
    if output.stop.is_some() || output.dump_bytes.is_empty() {
        return (None, None);
    }
    match read_waves(output) {
        Ok(dataset) => (Some(dataset), None),
        Err(error) if is_empty_dump(&output.dump_bytes, &error) => {
            (None, Some("the design has no signals to record".to_owned()))
        }
        Err(error) => (None, Some(error.to_string())),
    }
}

/// Whether the simulator recorded nothing: a testbench without a signal is a testbench all the same.
fn is_empty_dump(bytes: &[u8], error: &EngineError) -> bool {
    match WaveFormat::sniff(bytes) {
        Some(WaveFormat::Vcd) => !bytes.windows(4).any(|word| word == b"$var"),
        // An FST file without signals lacks the block that lists them.
        _ => error.to_string().contains("geometry block is missing"),
    }
}

fn read_waves(output: &HdlOutput) -> Result<WaveformDataset, EngineError> {
    let format = match output.dump_format {
        Some(DumpFormat::Fst) => Some(WaveFormat::Fst),
        Some(DumpFormat::Vcd) => Some(WaveFormat::Vcd),
        None => WaveFormat::sniff(&output.dump_bytes),
    }
    .ok_or_else(|| EngineError::WaveFile("the simulator wrote no VCD or FST".into()))?;
    read_wave_bytes(&output.dump_bytes, format, &RawLoadOptions::default(), None)
}

/// A run and the simulator for it.
type ReadyRun = Result<(HdlRequest, Arc<dyn HdlBackend>), EngineError>;

fn run_tests(tests: Vec<(String, ReadyRun)>, stop: &AtomicBool) -> Value {
    let count = tests.len();
    let mut results = Vec::new();
    let mut passed = 0_usize;
    for (name, ready) in tests {
        let ran = ready.and_then(|(request, backend)| {
            let output = backend.run(&request, stop)?;
            Ok(output_json(&output, &request))
        });
        let mut result = ran.unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
        result["name"] = json!(name);
        passed = passed.saturating_add(usize::from(result["ok"] == true));
        results.push(result);
        if stop.load(Ordering::SeqCst) {
            break;
        }
    }
    json!({
        "ok": passed == count,
        "passed": passed,
        "failed": results.len().saturating_sub(passed),
        "not_run": count.saturating_sub(results.len()),
        "results": results,
    })
}

impl Session {
    /// Attach the digital simulators `hdl.lint` and `hdl.sim.run` use, such as
    /// `lunarschem_hdl::native::native_backends()` on the desktop. None by default.
    pub fn set_hdl_backends(&mut self, backends: Vec<Arc<dyn HdlBackend>>) {
        self.hdl_backends = backends;
    }

    /// The whole log of the last lint or digital run.
    #[must_use]
    pub fn hdl_log(&self) -> Option<&str> {
        self.hdl_last_log.as_deref()
    }

    /// The waveform file of the last `hdl.sim.run` with `keep_dump`, as the simulator wrote it.
    pub fn take_hdl_dump(&mut self) -> Option<Vec<u8>> {
        self.hdl_last_dump.take()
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

    /// `request` with the simulator for it.
    fn hdl_ready(&self, request: HdlRequest) -> ReadyRun {
        let backend = self.hdl_backend(request.simulator)?;
        Ok((request, backend))
    }

    pub(crate) fn prepare_hdl_lint(&mut self, params: &Value) -> Result<LongRun, EngineError> {
        let request = self.hdl_prepare(params, false)?;
        let (request, backend) = self.hdl_ready(request)?;
        Ok(LongRun::new(
            move |stop| {
                let output = backend.lint(&request, stop)?;
                Ok((output_json(&output, &request), output.log))
            },
            |session, (answer, log)| {
                session.hdl_last_log = Some(log);
                Ok(answer)
            },
        ))
    }

    /// Run the testbenches and Python tests one after another. One that cannot be started counts
    /// as failed, and the others still run.
    pub(crate) fn prepare_hdl_test_run(&mut self, params: &Value) -> Result<LongRun, EngineError> {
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
        let mut tests = Vec::with_capacity(names.len());
        for name in names {
            let mut params = params.clone();
            params["top"] = json!(name);
            let ready = self
                .hdl_prepare(&params, true)
                .and_then(|request| self.hdl_ready(request));
            tests.push((name, ready));
        }
        Ok(LongRun::new(
            move |stop| Ok(run_tests(tests, stop)),
            |_, answer| Ok(answer),
        ))
    }

    /// Run the testbench and load its waveform as the results, also when a check in it failed.
    pub(crate) fn prepare_hdl_sim_run(&mut self, params: &Value) -> Result<LongRun, EngineError> {
        let append = parse_bool_param(params, "append", false)?;
        let keep_dump = parse_bool_param(params, "keep_dump", false)?;
        let request = self.hdl_prepare(params, true)?;
        let (request, backend) = self.hdl_ready(request)?;
        Ok(LongRun::new(
            move |stop| {
                let output = backend.run(&request, stop)?;
                let waves = waves_of(&output);
                Ok((request, output, waves))
            },
            move |session, (request, mut output, (dataset, no_waveform))| {
                let dump = std::mem::take(&mut output.dump_bytes);
                let mut result = session.keep_hdl_run(&request, output, dataset, append)?;
                result["dump_bytes"] = json!(dump.len());
                result["no_waveform"] = json!(no_waveform);
                session.hdl_last_dump = keep_dump.then_some(dump);
                Ok(result)
            },
        ))
    }

    fn keep_hdl_run(
        &mut self,
        request: &HdlRequest,
        output: HdlOutput,
        dataset: Option<WaveformDataset>,
        append: bool,
    ) -> Result<Value, EngineError> {
        let mut result = output_json(&output, request);
        if let Some(dataset) = dataset {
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
