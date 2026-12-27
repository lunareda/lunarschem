// SPDX-License-Identifier: GPL-3.0-or-later
//! SPICE simulation engine interfaces, deck preparation, hostile-input-safe
//! `ngspice` Binary/ASCII `.raw` parser, and native subprocess runner.
//!
//! Layer `L1` (`wasm32`-clean except for [`native`]). Depends only on `L0`
//! [`lunarwave`] so `L2 lunarschem-engine` can wire netlisting and
//! simulation cleanly without any `L1 -> L1` dependency.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use thiserror::Error;

// The folders are private; every module keeps its public path through these re-exports.
mod deck;
pub mod extmodel;
mod models;
pub mod raw;
mod run;

pub use deck::{
    behavioral, config, control, corners, cosim, measure, safety, saves, spiceinit, trim,
};
#[cfg(not(target_arch = "wasm32"))]
pub use models::foreign_osdi;
#[cfg(not(target_arch = "wasm32"))]
pub use models::{openvaf, xspice_cm};
pub use models::{osdi_lsym, veriloga};
pub use run::backend;
pub use run::broken_off::broken_off;
pub use run::install_guide;
pub use run::live::{LivePreview, preview as preview_raw};
#[cfg(not(target_arch = "wasm32"))]
pub use run::native;
pub use run::parallel::{run_each, runs_at_once};

pub use backend::{
    CosimRun, DEFAULT_TIMEOUT_MS, MAX_DECK_BYTES, MAX_EXTRA_FILE_BYTES, MAX_EXTRA_FILES,
    MAX_LOG_BYTES, MAX_TIMEOUT_MS, SimBackend, SimOutput, SimRequest,
};
pub use behavioral::{
    BehavioralDiagnostic, BehavioralKind, BehavioralPreset, BehavioralSeverity,
    BehavioralValidation, MAX_BEHAVIORAL_EXPR_BYTES, MAX_BEHAVIORAL_LINES, behavioral_presets,
    find_behavioral_preset, format_behavioral_summary, format_bsource_spice_continuation,
    validate_bsource_expr, validate_deck_behavioral_lines,
};
pub use config::{
    AcConfig, AcSweepKind, AnalysisConfig, AnalysisMode, DEFAULT_TRTOL, DcConfig,
    IntegrationMethod, PrepareDiagnostic, PreparedDeck, TranConfig, expand_pdk_model_vars,
    format_spice_eng, prepare_deck,
};
pub use corners::{
    CornerSpec, MAX_CORNERS, apply_corner_to_deck, corner_decks, default_pvt_corners,
    validate_corners,
};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{NativeNgspiceBackend, validate_sandbox_includes};
#[cfg(not(target_arch = "wasm32"))]
pub use openvaf::{CompiledOsdi, OpenVafCompiler, OpenVafConfig};
pub use osdi_lsym::{generate_osdi_lsym, sha256_hex, veriloga_cache_key};
#[cfg(not(target_arch = "wasm32"))]
pub use raw::parse_raw_file;
pub use raw::{
    DEFAULT_DOWNSAMPLE_MAX_POINTS, MAX_RAW_BYTES, MAX_STREAM_RAW_BYTES, MAX_STREAM_SOURCE_POINTS,
    RawError, RawLoadOptions, RawPlotHeaderSummary, inspect_raw_reader, parse_raw_bytes,
    parse_raw_bytes_with_options, parse_raw_reader,
};
pub use safety::{
    validate_bridge_control_safety, validate_bridge_file, validate_deck_safety, validate_run_deck,
};
pub use spiceinit::{
    MAX_SPICEINIT_BYTES, MAX_SPICEINIT_LINES, SanitizedSpiceInit, build_spiceinit,
    build_spiceinit_with_models, sanitize_spiceinit,
};
#[cfg(not(target_arch = "wasm32"))]
pub use spiceinit::{discover_pdk_spiceinit, discover_pdk_spiceinit_checked, model_dirs_of_deck};
pub use veriloga::{
    MAX_VERILOGA_BYTES, MAX_VERILOGA_PARAMS, MAX_VERILOGA_PORTS, VerilogAModule, VerilogAParam,
    VerilogAPort, VerilogAPortDir, is_safe_va_ident, parse_veriloga_module,
    strip_veriloga_comments,
};
#[cfg(not(target_arch = "wasm32"))]
pub use xspice_cm::{
    CompiledCodeModel, DEFAULT_XSPICE_TIMEOUT_MS, MAX_XSPICE_SOURCE_BYTES, XspiceCmCompiler,
    XspiceCmConfig,
};

/// Errors produced during deck preparation, safety validation, `.raw` parsing, or simulation.
#[derive(Debug, Error)]
pub enum SimError {
    #[error("failed to parse .raw waveform data: {0}")]
    RawParse(String),
    #[error("simulation limit exceeded: {0}")]
    LimitExceeded(&'static str),
    #[error("invalid simulation configuration: {0}")]
    InvalidConfig(String),
    #[error("unsafe SPICE deck rejected: {0}")]
    UnsafeDeck(String),
    #[error("simulation backend unavailable: {0}")]
    BackendUnavailable(String),
    #[error("simulation execution failed: {0}")]
    ExecutionFailed(String),
    #[error("simulation stopped at its time limit of {} s; a higher limit lets it finish", *timeout_ms as f64 / 1000.0)]
    Timeout { timeout_ms: u64 },
    #[error("simulation stopped")]
    Stopped,
    #[error("waveform error: {0}")]
    Waveform(#[from] lunarwave::WaveformError),
}
