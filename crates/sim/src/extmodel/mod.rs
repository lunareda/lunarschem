// SPDX-License-Identifier: GPL-3.0-or-later
//! External SPICE models: reading, safety checks, dialect conversion and test
//! circuits for third-party component models (op-amps, transistors, diodes,
//! regulators, references) used next to PDK devices.
//!
//! Everything here is pure text work and builds for `wasm32`: nothing is run,
//! loaded or fetched. The engine's `model.*` commands wire it to the session and
//! to a simulation backend.
//!
//! - [`inspect_model_text`] lists models, pins and parameters, guesses the part
//!   kind and the dialect, and reports refusals and needed conversions.
//! - [`plan_conversions`] and [`apply_conversions`] rewrite vendor syntax that
//!   ngspice does not take, keeping only changes proven exact unless the user
//!   approves the approximate ones.
//! - [`read_zip`] unpacks a zipped model bundle under strict limits.
//! - [`testbench`] builds a small test circuit for each part kind and judges the
//!   result.

pub mod archive;
pub mod convert;
pub mod expr;
pub mod includes;
pub mod inspect;
pub mod license;
pub mod lines;
pub mod pdk_mix;
pub mod pins;
pub mod safety;
pub mod symbol;
pub mod testbench;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use archive::{
    ArchiveContents, ArchiveEntry, ArchiveLimits, MODEL_EXTENSIONS, read_zip, write_zip,
};
pub use convert::{
    Change, ChangeKind, ConversionPlan, Converted, apply_conversions, plan_conversions,
};
pub use includes::{
    Found, IncludeLimits, IncludeResolver, IncludeState, IncludeStatus, clean_path, defined_names,
    end_line, include_refs, included_file_problem, includes_outside_folder, inline_includes,
};
pub use inspect::{EntryKind, ModelEntry, ModelSummary, PartKind, PinInfo, inspect_model_text};
pub use license::{LicenseClass, classify_license};
pub use pins::PinRole;

/// Largest model file accepted (4 MiB). Real vendor files are far smaller.
pub const MAX_MODEL_FILE_BYTES: usize = 4 * 1024 * 1024;
/// Most `.model`/`.subckt` entries read from one file.
pub const MAX_MODELS_PER_FILE: usize = 5_000;
/// Most parameters kept per entry.
pub const MAX_MODEL_PARAMS: usize = 1_000;

/// Problems reading a model file at all (as opposed to [`Issue`]s inside it).
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ModelError {
    #[error("{what} is over the limit of {limit}")]
    TooLarge { what: &'static str, limit: usize },
    #[error("`{0}` is not a text model file")]
    NotText(String),
    #[error("`{0}` holds no .model or .subckt")]
    Empty(String),
    #[error("archive refused: {0}")]
    Archive(String),
    #[error("conversion refused: {0}")]
    Refused(String),
}

/// The SPICE dialect a file seems written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    /// Uses only what every common simulator reads.
    Portable,
    /// Uses ngspice-only syntax (B sources, ternaries).
    Ngspice,
    /// Uses the controlled-source functions common in vendor macro models
    /// (`VALUE=`, `IF`, `LIMIT`, `TABLE`, `VSWITCH`...).
    VendorMacro,
    /// Uses both; conversions that depend on the dialect need the user's okay.
    Mixed,
}

/// How serious an [`Issue`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Worth knowing; nothing to do.
    Info,
    /// The model may not behave as the file intends.
    Warning,
    /// A conversion that keeps behaviour exactly is needed and will be applied.
    Convert,
    /// A conversion that changes behaviour slightly; needs the user's okay.
    Approximate,
    /// The line cannot be used; the file is not imported.
    Refused,
}

/// One finding about one line of a model file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    /// 1-based line number (0 for the whole file).
    pub line: usize,
    pub severity: Severity,
    /// Stable machine-readable code, such as `control_block` or `if_function`.
    pub code: String,
    pub message: String,
}

impl Issue {
    pub(crate) fn new(
        line: usize,
        severity: Severity,
        code: &str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            line,
            severity,
            code: code.to_owned(),
            message: message.into(),
        }
    }
}
