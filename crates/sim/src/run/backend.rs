// SPDX-License-Identifier: GPL-3.0-or-later
//! Platform-agnostic [`SimBackend`] trait and bounded request/output types.

use crate::run::live::LivePreview;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::SimError;

/// Default simulation timeout (5 minutes). Loading SKY130 alone takes ngspice up to 2 minutes on a busy
/// computer, and longer on a small one.
pub const DEFAULT_TIMEOUT_MS: u64 = 300_000;
/// Maximum configurable simulation timeout (1 hour).
pub const MAX_TIMEOUT_MS: u64 = 3_600_000;
/// Maximum SPICE deck size accepted by backends (2 MiB).
pub const MAX_DECK_BYTES: usize = 2 * 1024 * 1024;
/// Maximum combined stdout/stderr log size captured from a backend (2 MiB).
pub const MAX_LOG_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of companion model/include files staged alongside a simulation deck.
/// A process design kit alone has about a thousand.
pub const MAX_EXTRA_FILES: usize = 8 * 1024;
/// Maximum combined byte size of companion model/include files staged per run (96 MiB).
/// The browser keeps no more than this in imported libraries, so a run takes all of them.
pub const MAX_EXTRA_FILE_BYTES: usize = 96 * 1024 * 1024;

/// Inputs sent to any [`SimBackend`] implementation (native, Web Worker, or HTTP bridge).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimRequest {
    pub deck: String,
    pub timeout_ms: u64,
    pub working_dir: Option<String>,
    #[serde(default)]
    pub extra_files: Vec<(String, String)>,
    #[serde(default)]
    pub spiceinit: Option<String>,
    /// Digital blocks simulated inside the analog run, when the deck has any.
    #[serde(default)]
    pub cosim: CosimRun,
}

/// Mixed-signal settings for one run: the digital libraries the host built for this
/// deck and the digital nodes whose waveforms should come back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosimRun {
    /// Absolute paths (or the exact `simulation=... sim_args=[...]` values) of the
    /// libraries the host built. A `d_cosim` model naming anything else is refused.
    #[serde(default)]
    pub libraries: Vec<String>,
    /// Digital node names to record as a VCD waveform next to the analog results.
    #[serde(default)]
    pub digital_nodes: Vec<String>,
}

impl CosimRun {
    /// True when the run has no digital blocks.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.libraries.is_empty() && self.digital_nodes.is_empty()
    }
}

impl SimRequest {
    /// Construct a simulation request using [`DEFAULT_TIMEOUT_MS`].
    #[must_use]
    pub fn new(deck: impl Into<String>) -> Self {
        Self {
            deck: deck.into(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            working_dir: None,
            extra_files: Vec::new(),
            spiceinit: None,
            cosim: CosimRun::default(),
        }
    }
}

/// Raw `.raw` bytes and simulator diagnostics returned by a [`SimBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimOutput {
    pub raw_bytes: Vec<u8>,
    pub log: String,
    pub exit_code: i32,
    pub duration_ms: u64,
    pub simulator_version: Option<String>,
    /// Waveform of the digital nodes in VCD form, when the run had digital blocks.
    #[serde(default)]
    pub digital_vcd: Option<Vec<u8>>,
}

/// Synchronous simulation execution backend (native `ngspice`, mock test runner, etc.).
///
/// Browser/WebAssembly hosts execute asynchronously via `sim.prepare` + Web Worker /
/// `sim-bridge` + `sim.load_raw`, leaving `Session::sim_backend` unset when offline-async.
pub trait SimBackend: Send + Sync + std::fmt::Debug {
    /// Human-readable backend identifier (e.g. `"ngspice-native"`).
    fn name(&self) -> &str;

    /// Execute `request` and return `.raw` bytes plus simulator output logs.
    fn run(&self, request: &SimRequest) -> Result<SimOutput, SimError>;

    /// As [`SimBackend::run`], and end the simulator with [`SimError::Stopped`] once `stop` is set.
    /// A backend that cannot be stopped runs to its end.
    ///
    /// # Errors
    /// As [`SimBackend::run`], or the run was stopped.
    fn run_until(&self, request: &SimRequest, stop: &AtomicBool) -> Result<SimOutput, SimError> {
        let _ = stop;
        self.run(request)
    }

    /// As [`SimBackend::run_until`], handing `watch` what the simulator has computed so far while
    /// it runs. When the run reaches its time limit, or is stopped while `keep` is set, `watch` gets
    /// everything it had computed as its last. A backend that cannot tell simply runs to the end.
    ///
    /// # Errors
    /// As [`SimBackend::run_until`].
    fn run_watched(
        &self,
        request: &SimRequest,
        stop: &AtomicBool,
        keep: &AtomicBool,
        watch: &mut dyn FnMut(LivePreview),
    ) -> Result<SimOutput, SimError> {
        let _ = (keep, watch);
        self.run_until(request, stop)
    }
}
