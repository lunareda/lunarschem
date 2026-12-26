// SPDX-License-Identifier: GPL-3.0-or-later
//! What a digital run asks for and what it gives back, the same for every simulator.
//!
//! A run is a list of project files (sources, headers, memory files), the sources to
//! compile in order, a top module and a few options. The runner copies the files into a
//! fresh folder, so every path in a request is project-relative and nothing outside the
//! project is visible to the simulator. These types build for `wasm32-unknown-unknown`, so
//! the browser can prepare a request for the Local Bridge; running one needs
//! [`crate::native`] or a bridge.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::{Diagnostic, HdlError, HdlLanguage, Simulator};

mod glob;
mod safety;

pub use glob::glob_match;
pub use safety::check_untrusted_code;

/// Time limit when a request gives none: one minute.
pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;
/// How [`HdlOutput::stop`] begins when a run reached its time limit, for hosts that say how to raise it.
pub const TIME_LIMIT: &str = "stopped at the time limit";
/// Longest time limit accepted: thirty minutes.
pub const MAX_TIMEOUT_MS: u64 = 30 * 60_000;
/// Most files staged for one run.
pub const MAX_RUN_FILES: usize = 1024;
/// Most bytes staged for one run, all files together.
pub const MAX_RUN_BYTES: usize = 64 * 1024 * 1024;
/// Most log text kept from one run, all steps together.
pub const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;
/// Waveform size at which a run is stopped when the request sets no cap: 256 MiB.
pub const DEFAULT_MAX_DUMP_BYTES: u64 = 256 * 1024 * 1024;
/// Largest waveform cap a request may set: 512 MiB, what `wave.load` reads.
pub const MAX_DUMP_BYTES: u64 = 512 * 1024 * 1024;
/// The module or entity name the runner gives its own dump and stop logic.
pub const RUNNER_MODULE: &str = "lunarschem_dump";
/// The file name the runner asks the simulator to write, without its extension.
pub const DUMP_STEM: &str = "lunarschem_dump";

/// The waveform format a run writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DumpFormat {
    /// The compressed binary format; smaller and faster to read.
    #[default]
    Fst,
    /// The text value change dump every simulator writes.
    Vcd,
}

impl DumpFormat {
    /// The name used in `lunarschem.toml` and commands.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Fst => "fst",
            Self::Vcd => "vcd",
        }
    }

    /// Parse a name from `lunarschem.toml` or a command.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "fst" => Some(Self::Fst),
            "vcd" => Some(Self::Vcd),
            _ => None,
        }
    }

    /// The format a dump file's first bytes show, whatever its name: a VCD starts with a
    /// `$` keyword, an FST file with a header block of type 0, or 254 when gzip wraps the whole
    /// file, as GHDL writes it.
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        let first_text = bytes.iter().find(|b| !b.is_ascii_whitespace());
        match (bytes.first(), first_text) {
            (Some(0 | 254), _) => Some(Self::Fst),
            (_, Some(b'$')) => Some(Self::Vcd),
            _ => None,
        }
    }
}

/// One project file staged for a run, at its project-relative path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdlFile {
    /// Project-relative, with `/` between folders.
    pub path: String,
    pub text: String,
}

/// A lint or a simulation run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdlRequest {
    pub simulator: Simulator,
    /// Every file to stage: sources, headers and the files a testbench reads.
    pub files: Vec<HdlFile>,
    /// The files to compile, in order; each one is among `files`.
    pub sources: Vec<String>,
    /// Project-relative folders searched for `` `include `` files.
    #[serde(default)]
    pub include_dirs: Vec<String>,
    /// Macros for Verilog sources (`-D NAME=VALUE`).
    #[serde(default)]
    pub defines: BTreeMap<String, String>,
    /// Verilog standard: `2001`, `2005` or `2012`; the simulator's default when unset.
    #[serde(default)]
    pub standard: Option<String>,
    /// VHDL standard: `93`, `02` or `08`; `08` when unset.
    #[serde(default)]
    pub vhdl_standard: Option<String>,
    /// The module or entity to run; a lint checks every source when unset.
    #[serde(default)]
    pub top: Option<String>,
    /// The Python file with cocotb tests to run against `top`, one of `files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python_test: Option<String>,
    #[serde(default)]
    pub dump: DumpFormat,
    /// Stop the simulation at this time, in picoseconds; the testbench decides when unset.
    #[serde(default)]
    pub end_time_ps: Option<u64>,
    /// Stop the run after this long; 0 means [`DEFAULT_TIMEOUT_MS`].
    #[serde(default)]
    pub timeout_ms: u64,
    /// Stop the run when the waveform grows past this; 0 means [`DEFAULT_MAX_DUMP_BYTES`].
    #[serde(default)]
    pub max_dump_bytes: u64,
    /// Allow code that runs commands or reaches outside the run folder (decision 6).
    #[serde(default)]
    pub trusted: bool,
}

impl HdlRequest {
    /// A request for `simulator` with no files and every option at its default.
    #[must_use]
    pub fn new(simulator: Simulator) -> Self {
        Self {
            simulator,
            files: Vec::new(),
            sources: Vec::new(),
            include_dirs: Vec::new(),
            defines: BTreeMap::new(),
            standard: None,
            vhdl_standard: None,
            top: None,
            python_test: None,
            dump: DumpFormat::default(),
            end_time_ps: None,
            timeout_ms: 0,
            max_dump_bytes: 0,
            trusted: false,
        }
    }

    /// The time limit to apply.
    #[must_use]
    pub fn effective_timeout_ms(&self) -> u64 {
        match self.timeout_ms {
            0 => DEFAULT_TIMEOUT_MS,
            ms => ms.clamp(100, MAX_TIMEOUT_MS),
        }
    }

    /// The waveform cap to apply.
    #[must_use]
    pub fn effective_max_dump_bytes(&self) -> u64 {
        match self.max_dump_bytes {
            0 => DEFAULT_MAX_DUMP_BYTES,
            n => n.min(MAX_DUMP_BYTES),
        }
    }

    /// The file staged at `path`.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<&HdlFile> {
        self.files.iter().find(|f| f.path == path)
    }

    /// Check everything a runner relies on before any file is written: sizes, paths,
    /// names, options, the language each simulator takes and, unless `trusted`, the code
    /// itself (see [`check_untrusted_code`]).
    ///
    /// # Errors
    /// [`HdlError::Invalid`], [`HdlError::TooLarge`] or [`HdlError::NotSupported`].
    pub fn validate(&self) -> Result<(), HdlError> {
        if self.files.len() > MAX_RUN_FILES {
            return Err(HdlError::TooLarge(format!(
                "{} files, more than {MAX_RUN_FILES}",
                self.files.len()
            )));
        }
        let total = self
            .files
            .iter()
            .fold(0usize, |sum, f| sum.saturating_add(f.text.len()));
        if total > MAX_RUN_BYTES {
            return Err(HdlError::TooLarge(format!(
                "{total} bytes of files, more than {MAX_RUN_BYTES}"
            )));
        }
        for file in &self.files {
            check_relative_path(&file.path)?;
        }
        for dir in &self.include_dirs {
            check_relative_path(dir)?;
        }
        if self.sources.is_empty() {
            return Err(HdlError::Invalid("no sources to compile".into()));
        }
        for source in &self.sources {
            if self.file(source).is_none() {
                return Err(HdlError::Invalid(format!("source {source} is not staged")));
            }
            self.check_language(source)?;
        }
        if let Some(top) = &self.top {
            check_identifier(top, "top")?;
            if top == RUNNER_MODULE {
                return Err(HdlError::Invalid(format!("{RUNNER_MODULE} is reserved")));
            }
        }
        if let Some(test) = &self.python_test {
            if self.file(test).is_none() || !is_python(test) {
                return Err(HdlError::Invalid(format!(
                    "{test} is not a staged Python file"
                )));
            }
            if !self.trusted {
                return Err(HdlError::Invalid(format!(
                    "{test} is a Python program, which can do anything on this computer. Trust this design to run it"
                )));
            }
        }
        for (name, value) in &self.defines {
            check_identifier(name, "define")?;
            if value.len() > 256 || value.contains(['\n', '\r', '\0']) {
                return Err(HdlError::Invalid(format!(
                    "define {name} must be one line of at most 256 bytes"
                )));
            }
        }
        if let Some(std) = &self.standard
            && !matches!(std.as_str(), "2001" | "2005" | "2012")
        {
            return Err(HdlError::Invalid(format!(
                "Verilog standard {std} (expected 2001, 2005 or 2012)"
            )));
        }
        if let Some(std) = &self.vhdl_standard
            && !matches!(std.as_str(), "93" | "02" | "08")
        {
            return Err(HdlError::Invalid(format!(
                "VHDL standard {std} (expected 93, 02 or 08)"
            )));
        }
        if !self.trusted {
            safety::check_untrusted_run(&self.files, &self.defines)?;
        }
        Ok(())
    }

    fn check_language(&self, source: &str) -> Result<(), HdlError> {
        let language = HdlLanguage::from_path(source)
            .ok_or_else(|| HdlError::Invalid(format!("{source} is not a Verilog or VHDL file")))?;
        match (self.simulator, language.is_verilog()) {
            (Simulator::Ghdl, true) | (Simulator::Icarus | Simulator::Verilator, false) => {
                Err(HdlError::NotSupported(format!(
                    "{source} with {}: runs that mix Verilog and VHDL",
                    self.simulator.id()
                )))
            }
            _ => Ok(()),
        }
    }
}

/// True for a Python file, which can hold cocotb tests.
#[must_use]
pub fn is_python(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("py"))
}

/// The module that a test's file name says it is for: `counter` for `tb/test_counter.py`.
#[must_use]
pub fn tested_module(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let after = ["test_", "tb_"].iter().find_map(|p| stem.strip_prefix(p));
    after.or_else(|| ["_test", "_tb"].iter().find_map(|s| stem.strip_suffix(s)))
}

/// True when the Python `text` has a cocotb test.
#[must_use]
pub fn has_cocotb_test(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim_start().starts_with("@cocotb."))
}

/// One test of a Python file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TestCase {
    pub name: String,
    pub ok: bool,
    #[serde(default)]
    pub skipped: bool,
    /// Why it failed.
    #[serde(default)]
    pub message: String,
    /// Where it starts in its file, from 1; 0 when not known.
    #[serde(default)]
    pub line: u32,
}

/// What a lint or run gave back. A run that compiled with errors, or stopped at a limit, is
/// still a result: `ok` is false and `stop` or `diagnostics` say why.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HdlOutput {
    /// True when every step ended normally and no error was reported.
    pub ok: bool,
    /// The waveform file's bytes; empty for a lint or when nothing was written.
    #[serde(skip)]
    pub dump_bytes: Vec<u8>,
    /// The format the waveform's content shows, which can differ from its name.
    pub dump_format: Option<DumpFormat>,
    /// The waveform's file name in the run folder.
    pub dump_name: Option<String>,
    /// Every step's output, capped at [`MAX_LOG_BYTES`].
    pub log: String,
    pub diagnostics: Vec<Diagnostic>,
    /// What each test of a Python file came to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<TestCase>,
    /// The last step's exit code; `None` when it was stopped.
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub simulator_version: Option<String>,
    /// True when the compiled design came from the cache.
    pub cache_hit: bool,
    /// Why the run was stopped early (the time limit, the waveform cap, a cancel).
    pub stop: Option<String>,
}

/// A simulator that can check and run HDL: Icarus Verilog, Verilator or GHDL.
///
/// The desktop and CLI use the runners in [`crate::native`]; the browser reaches them
/// through the Local Bridge.
pub trait HdlBackend: Send + Sync + std::fmt::Debug {
    fn simulator(&self) -> Simulator;

    /// The simulator's version, which also shows that it can be started.
    ///
    /// # Errors
    /// [`HdlError::Run`] when the program cannot be found or started.
    fn version(&self) -> Result<String, HdlError>;

    /// Compile without running and report problems.
    ///
    /// # Errors
    /// An invalid request, refused code, or a simulator that cannot be started.
    fn lint(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError>;

    /// Compile and run `request.top`, returning its waveform.
    ///
    /// # Errors
    /// As [`HdlBackend::lint`]; problems in the design come back in the output.
    fn run(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError>;

    /// What this backend uses to build blocks for mixed analog and digital runs, or why it
    /// cannot.
    ///
    /// # Errors
    /// [`HdlError::NotSupported`] naming what is missing.
    fn cosim_support(&self) -> Result<String, HdlError> {
        Err(HdlError::NotSupported(format!(
            "{} cannot build blocks for mixed analog and digital runs",
            self.simulator().id()
        )))
    }

    /// Build `request.top` as a library that ngspice's `d_cosim` model loads.
    ///
    /// # Errors
    /// As [`HdlBackend::cosim_support`], or the build failed (the log is in the message).
    fn build_cosim(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<crate::CosimLibrary, HdlError> {
        let _ = (request, cancel);
        Err(self
            .cosim_support()
            .err()
            .unwrap_or_else(|| HdlError::NotSupported("building blocks".into())))
    }
}

/// The backend for `simulator` among `backends`.
#[must_use]
pub fn backend_for(
    backends: &[std::sync::Arc<dyn HdlBackend>],
    simulator: Simulator,
) -> Option<std::sync::Arc<dyn HdlBackend>> {
    backends
        .iter()
        .find(|b| b.simulator() == simulator)
        .cloned()
}

/// A project-relative path: not empty, not absolute, no `.` or `..`, no part that starts
/// with `-` (it would read as an option), and no control characters.
///
/// # Errors
/// [`HdlError::Invalid`] naming the path.
pub fn check_relative_path(path: &str) -> Result<(), HdlError> {
    let bad = |why: &str| HdlError::Invalid(format!("path {path:?} {why}"));
    if path.is_empty() || path.len() > 1024 {
        return Err(bad("must be 1 to 1024 bytes"));
    }
    if path.starts_with('/') || path.contains('\\') || path.get(1..2) == Some(":") {
        return Err(bad(
            "must be relative to the project, with / between folders",
        ));
    }
    if path.chars().any(char::is_control) {
        return Err(bad("has a control character"));
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(bad("has an empty, . or .. part"));
        }
        if part.starts_with('-') {
            return Err(bad("has a part that starts with -"));
        }
    }
    Ok(())
}

/// A Verilog or VHDL identifier: a letter or `_`, then letters, digits, `_` or `$`.
fn check_identifier(name: &str, what: &str) -> Result<(), HdlError> {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if !first_ok
        || name.len() > 256
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    {
        return Err(HdlError::Invalid(format!(
            "{what} {name:?} is not a plain identifier"
        )));
    }
    Ok(())
}
