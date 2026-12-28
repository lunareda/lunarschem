// SPDX-License-Identifier: GPL-3.0-or-later
//! The simulators as programs on this machine: Icarus Verilog, Verilator and GHDL.
//!
//! Desktop, CLI and Local Bridge only. Each backend stages the request in a fresh folder
//! ([`stage`]), runs the simulator's steps with one shared time limit ([`process`]), and turns
//! the log into diagnostics. The programs are found on `PATH`, or at the paths that
//! `IVERILOG_BIN`, `VVP_BIN`, `VERILATOR_BIN` and `GHDL_BIN` give; LunarSchem never fetches
//! or bundles them (decision 11).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::diag::last_words;
use crate::{
    CosimLibrary, HdlBackend, HdlError, HdlOutput, HdlRequest, MAX_LOG_BYTES, Severity, Simulator,
    parse_diagnostics,
};

mod cocotb;
mod cosim;
mod format;
mod ghdl;
mod icarus;
mod layout_flow;
mod process;
mod project;
mod rtl;
mod stage;
mod verilator;

pub use format::format_source;
pub use ghdl::GhdlBackend;
pub use icarus::IcarusBackend;
pub use layout_flow::{
    LayoutTools, find_layout_tools, layout_progress, read_layout_report, run_layout,
};
pub use project::{MAX_WALK_ENTRIES, ProjectFiles, collect_project_files};
pub use rtl::read_design;
pub use stage::default_cache_dir;
pub use verilator::VerilatorBackend;

use process::{Limits, StepResult, run_step};
use stage::RunDir;

/// One backend per simulator, all sharing the default compile cache. Each looks its programs up when it is
/// used, so that a path set in Preferences or by a workspace counts at once.
#[must_use]
pub fn native_backends() -> Vec<Arc<dyn HdlBackend>> {
    let all = [Simulator::Icarus, Simulator::Verilator, Simulator::Ghdl];
    all.into_iter()
        .map(|simulator| Arc::new(Installed(simulator)) as Arc<dyn HdlBackend>)
        .collect()
}

/// The simulator as it is installed now.
#[derive(Debug)]
struct Installed(Simulator);

impl Installed {
    fn now(&self) -> Box<dyn HdlBackend> {
        let cache = Some(default_cache_dir());
        match self.0 {
            Simulator::Icarus => Box::new(IcarusBackend {
                cache,
                ..IcarusBackend::default()
            }),
            Simulator::Verilator => Box::new(VerilatorBackend {
                cache,
                ..VerilatorBackend::default()
            }),
            Simulator::Ghdl => Box::new(GhdlBackend::default()),
        }
    }
}

impl HdlBackend for Installed {
    fn simulator(&self) -> Simulator {
        self.0
    }

    fn version(&self) -> Result<String, HdlError> {
        self.now().version()
    }

    fn lint(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        self.now().lint(request, cancel)
    }

    fn run(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        self.now().run(request, cancel)
    }

    fn cosim_support(&self) -> Result<String, HdlError> {
        self.now().cosim_support()
    }

    fn build_cosim(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<CosimLibrary, HdlError> {
        self.now().build_cosim(request, cancel)
    }
}

/// The environment variable that makes a live check fail when its tools are missing.
pub const REQUIRE_TOOLS_ENV: &str = "LUNARSCHEM_REQUIRE_TOOLS";

/// For tests that run the installed tools. A check that cannot run here is skipped with a
/// notice that it did not pass, unless `LUNARSCHEM_REQUIRE_TOOLS` is set to anything but empty
/// or `0`, or `required` is true; then it is an error, so a machine meant to have the tools
/// cannot read a missing one as a pass.
pub fn skip_live_check(reason: &str, required: bool) -> Result<(), HdlError> {
    let by_env = std::env::var_os(REQUIRE_TOOLS_ENV).is_some_and(|v| !v.is_empty() && v != "0");
    if required || by_env {
        return Err(HdlError::NotSupported(format!(
            "this live check must run here but cannot: {reason}"
        )));
    }
    eprintln!(
        "SKIPPED, not passed: {reason}. Set {REQUIRE_TOOLS_ENV}=1 to make a missing tool fail"
    );
    Ok(())
}

/// The program to start for `tool`, from the shared tool lookup: the command line, the local
/// and shared workspace files, Preferences, its `*_BIN` variable, then `PATH` and the usual
/// install folders.
pub(crate) fn program(tool: lunarschem_toolpaths::Tool) -> PathBuf {
    lunarschem_toolpaths::program(tool)
}

/// Run `program args` briefly and return the first line of its output that `pick` accepts.
pub(crate) fn probe_version(
    tool: &str,
    program: &Path,
    args: &[&str],
    pick: fn(&str) -> Option<String>,
) -> Result<String, HdlError> {
    let cancel = AtomicBool::new(false);
    let limits = Limits {
        deadline: Instant::now() + Duration::from_secs(15),
        timeout_ms: 15_000,
        cancel: &cancel,
        dump_cap: None,
        env: Vec::new(),
    };
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let mut log = String::new();
    let ended = run_step(
        tool,
        program,
        &args,
        &std::env::temp_dir(),
        &limits,
        &mut log,
        64 * 1024,
    )?;
    log.lines()
        .skip(1)
        .find_map(pick)
        .ok_or_else(|| HdlError::Run(no_version(tool, program, &ended, &log)))
}

/// Why `program` did not say its version, from how it `ended` and what it wrote to `log`.
fn no_version(tool: &str, program: &Path, ended: &StepResult, log: &str) -> String {
    // The first line is the command, the last one of a stopped program the reason.
    let printed = log.lines().skip(1).map(str::trim).filter(|l| !l.is_empty());
    let printed: Vec<&str> = printed.filter(|l| !l.starts_with("LunarSchem: ")).collect();
    let why = match (&ended.stop, ended.code) {
        (Some(reason), _) => reason.clone(),
        (None, Some(code)) => exit_text(code),
        (None, None) => "it was stopped from outside".to_owned(),
    };
    let mut text = format!(
        "{tool} did not report a version. `{}`: {why}",
        program.display()
    );
    let said: String = printed.join(" ").chars().take(MAX_SAID).collect();
    if !said.is_empty() {
        text.push_str(&format!(". It printed: {said}"));
    }
    text
}

/// Most characters of what such a program printed.
const MAX_SAID: usize = 300;

/// How a program ended, with the words for the ends that Windows gives to one that cannot start.
fn exit_text(code: i32) -> String {
    let meaning = match code.cast_unsigned() {
        0xC000_0135 => "Windows did not find a library (DLL) that it needs",
        0xC000_0139 => "it found a library (DLL) of another version than it was built with",
        0xC000_007B => "it, or a library (DLL) that it needs, is not for 64-bit Windows",
        0xC000_0005 => "it crashed",
        other if other > 0x8000_0000 => return format!("it ended with exit code {other:#010X}"),
        _ => return format!("it ended with exit code {code}"),
    };
    format!("{meaning} (exit code {:#010X})", code.cast_unsigned())
}

/// One lint or run in progress: its folder, its limits and the log so far.
pub(crate) struct Job<'a> {
    pub request: &'a HdlRequest,
    pub run: RunDir,
    limits: Limits<'a>,
    log: String,
    started: Instant,
    last_code: Option<i32>,
    stop: Option<String>,
    pub cache_hit: bool,
}

impl<'a> Job<'a> {
    /// Check the request, make the run folder and copy the files in. `watch_dump` turns on
    /// the waveform size limit.
    pub(crate) fn start(
        request: &'a HdlRequest,
        cancel: &'a AtomicBool,
        watch_dump: bool,
    ) -> Result<Self, HdlError> {
        request.validate()?;
        let run = RunDir::create()?;
        run.stage(request)?;
        let timeout_ms = request.effective_timeout_ms();
        let started = Instant::now();
        Ok(Self {
            request,
            run,
            limits: Limits {
                deadline: started + Duration::from_millis(timeout_ms),
                timeout_ms,
                cancel,
                dump_cap: watch_dump.then(|| request.effective_max_dump_bytes()),
                env: Vec::new(),
            },
            log: String::new(),
            started,
            last_code: None,
            stop: None,
            cache_hit: false,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.run.path()
    }

    /// Set environment variables for the steps that follow.
    pub(crate) fn set_env(&mut self, env: Vec<(OsString, OsString)>) {
        self.limits.env = env;
    }

    /// The exit code of the last step; `None` when it was stopped.
    pub(crate) const fn exit_code(&self) -> Option<i32> {
        self.last_code
    }

    /// The log so far.
    pub(crate) fn log(&self) -> &str {
        &self.log
    }

    /// Run one step in the run folder. True when it ended with code 0 and the next step can
    /// follow.
    pub(crate) fn step(
        &mut self,
        tool: &str,
        program: &Path,
        args: Vec<OsString>,
    ) -> Result<bool, HdlError> {
        let result = run_step(
            tool,
            program,
            &args,
            self.run.path(),
            &self.limits,
            &mut self.log,
            MAX_LOG_BYTES,
        )?;
        self.last_code = result.code;
        self.stop = result.stop;
        Ok(self.stop.is_none() && result.code == Some(0))
    }

    /// The result: diagnostics from the whole log and, when `dump` names the runner's
    /// waveform file and the run was not stopped, the waveform.
    pub(crate) fn finish(
        self,
        version: Option<String>,
        dump: Option<&str>,
    ) -> Result<HdlOutput, HdlError> {
        let mut diagnostics = parse_diagnostics(self.request.simulator, &self.log);
        // Verilator writes `rtl\counter.v` there; the request, and so the user, has `rtl/counter.v`.
        if cfg!(windows) {
            for file in diagnostics.iter_mut().filter_map(|d| d.file.as_mut()) {
                *file = file.replace('\\', "/");
            }
        }
        // A tool that is not set up properly fails in words of its own, with no place in a file.
        if diagnostics.is_empty() && self.stop.is_none() && self.last_code != Some(0) {
            diagnostics.extend(last_words(&self.log));
        }
        let has_error = diagnostics.iter().any(|d| d.severity == Severity::Error);
        let mut output = HdlOutput {
            ok: self.stop.is_none() && self.last_code == Some(0) && !has_error,
            log: self.log,
            diagnostics,
            exit_code: self.last_code,
            duration_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            simulator_version: version,
            cache_hit: self.cache_hit,
            stop: self.stop,
            ..HdlOutput::default()
        };
        if let Some(expected) = dump
            && output.stop.is_none()
            && let Some(dump) =
                stage::read_dump(&self.run, expected, self.request.effective_max_dump_bytes())?
        {
            output.dump_name = Some(dump.name);
            output.dump_bytes = dump.bytes;
            output.dump_format = dump.format;
        }
        Ok(output)
    }
}

/// The Verilog `-D` macros, `NAME=VALUE` or `NAME` alone.
pub(crate) fn define_args(request: &HdlRequest) -> Vec<String> {
    request
        .defines
        .iter()
        .map(|(name, value)| {
            if value.is_empty() {
                name.clone()
            } else {
                format!("{name}={value}")
            }
        })
        .collect()
}

/// The runner's own Verilog module: dump everything under `top`, and stop at the end time.
/// With `wrap`, it also instantiates `top`, for simulators that take one top module.
pub(crate) fn runner_module(
    request: &HdlRequest,
    top: &str,
    dump_file: &str,
    wrap: bool,
) -> String {
    let module = crate::RUNNER_MODULE;
    let mut text = format!("`timescale 1ps/1ps\nmodule {module};\n");
    let scope = if wrap {
        text.push_str(&format!("  {top} {top}();\n"));
        format!("{module}.{top}")
    } else {
        top.to_owned()
    };
    text.push_str(&format!(
        "  initial begin\n    $dumpfile(\"{dump_file}\");\n    $dumpvars(0, {scope});\n  end\n"
    ));
    if let Some(ps) = request.end_time_ps {
        text.push_str(&format!("  initial #{ps} $finish;\n"));
    }
    text.push_str("endmodule\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_without_a_version_says_how_it_ended() {
        let program = Path::new("verilator_bin.exe");
        let said = |code: Option<i32>, stop: Option<&str>, log: &str| {
            let stop = stop.map(ToOwned::to_owned);
            no_version("Verilator", program, &StepResult { code, stop }, log)
        };
        // The two ends that a build has when Windows cannot give it its compiler's libraries.
        let missing = said(Some(0xC000_0135_u32.cast_signed()), None, "$ x --version\n");
        assert!(missing.contains("did not find a library"), "{missing}");
        assert!(missing.contains("0xC0000135"), "{missing}");
        assert!(!missing.contains("printed"), "{missing}");
        let other = said(Some(0xC000_0139_u32.cast_signed()), None, "$ x --version\n");
        assert!(other.contains("another version"), "{other}");

        let log = "$ x --version\ncannot open shared object file\n";
        let printed = said(Some(127), None, log);
        assert!(printed.contains("exit code 127"), "{printed}");
        assert!(
            printed.ends_with("It printed: cannot open shared object file"),
            "{printed}"
        );

        let log = "$ x --version\nLunarSchem: over the time limit\n";
        let slow = said(None, Some("over the time limit"), log);
        assert!(slow.ends_with("over the time limit"), "{slow}");
    }
}
