// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL for LunarSchem: header readers, simulator diagnostics and, on the
//! desktop, the CLI and the Local Bridge, the digital simulation runners.
//!
//! Layer `L1`. The readers build for `wasm32-unknown-unknown`, so the browser can list a
//! project's modules and make symbols from them; only the runners need a process.
//! The simulators themselves (Icarus Verilog, Verilator, GHDL) are separate programs found
//! on the user's machine and never linked in (ADR 0024).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use thiserror::Error;

mod cosim;
mod diag;
mod expr;
mod layout_flow;
mod missing;
mod model;
mod names;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
mod outline;
mod paths;
mod rtl;
mod run;
mod scan;
mod symbol;
mod verilog;
mod verilog_pre;
mod vhdl;

pub use cosim::{
    CosimCount, CosimJob, CosimLibrary, CosimPort, CosimPorts, MAX_COSIM_PORT_WIDTH,
    MAX_COSIM_PORTS, build_cosim, check_cosim_count, cosim_candidates,
};
pub use diag::{Diagnostic, MAX_DIAGNOSTICS, Severity, Simulator, parse_diagnostics};
pub use layout_flow::{
    Clock, DEFAULT_LAYOUT_TIMEOUT_MS, LayoutCheck, LayoutReport, LayoutRequest, LayoutStep,
    MAX_LAYOUT_TIMEOUT_MS,
};
pub use missing::{MissingTool, missing_tool};
pub use model::{BitRange, HdlLanguage, HdlModule, HdlParam, HdlPort, PortDir};
pub use names::{NamedSource, Place, RenameEdit, definition, name_at, rename};
pub use outline::{Outline, Symbol, SymbolKind, WordSpan, outline, word_at, words};
pub use paths::Paths;
pub use rtl::{
    CellLook, LookRow, MAX_RTL_CELLS, RtlCell, RtlModule, RtlPiece, RtlPin, cell_look, read_rtl,
    verilog_constant,
};
pub use run::{
    DEFAULT_MAX_DUMP_BYTES, DEFAULT_TIMEOUT_MS, DUMP_STEM, DumpFormat, HdlBackend, HdlFile,
    HdlOutput, HdlRequest, MAX_DUMP_BYTES, MAX_LOG_BYTES, MAX_RUN_BYTES, MAX_RUN_FILES,
    MAX_TIMEOUT_MS, RUNNER_MODULE, TIME_LIMIT, TestCase, backend_for, check_relative_path,
    check_untrusted_code, glob_match, has_cocotb_test, is_python, tested_module,
};
pub use scan::{
    HdlSyntax, PYTHON_KEYWORDS, Token, VERILOG_KEYWORDS, VHDL_KEYWORDS, VHDL_TYPES, tokens,
};
pub use symbol::{generate_hdl_lsym, hdl_symbol_file_name};
pub use verilog::{VerilogReadOptions, read_verilog_modules};
pub use verilog_pre::IncludeResolver;
pub use vhdl::read_vhdl_entities;

/// Largest single source file read, in bytes. Gate-level netlists can be large.
pub const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
/// Most modules or entities read from one file.
pub const MAX_MODULES: usize = 10_000;
/// Most ports on one module.
pub const MAX_PORTS: usize = 4096;
/// Most parameters or generics on one module.
pub const MAX_PARAMS: usize = 1024;

/// What can go wrong reading HDL or running a simulator.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum HdlError {
    /// The source could not be read as a header; `line` is 1-based, 0 when unknown.
    #[error("line {line}: {message}")]
    Parse { line: u32, message: String },
    /// A size or count cap was reached.
    #[error("too large: {0}")]
    TooLarge(String),
    /// A request was not valid (a bad name, a path outside the project).
    #[error("invalid request: {0}")]
    Invalid(String),
    /// The simulator could not be started or did not finish.
    #[error("{0}")]
    Run(String),
    /// Something the plan has but this build does not do yet.
    #[error("not supported yet: {0}")]
    NotSupported(String),
}

/// Read every module or entity in one file, choosing the reader by the file's extension.
pub fn read_hdl_modules(
    path: &str,
    text: &str,
    options: &VerilogReadOptions<'_>,
) -> Result<Vec<HdlModule>, HdlError> {
    match HdlLanguage::from_path(path) {
        Some(HdlLanguage::Vhdl) => read_vhdl_entities(text),
        Some(language) => read_verilog_modules(
            text,
            &VerilogReadOptions {
                defines: options.defines.clone(),
                include: options.include,
                language: Some(language),
            },
        ),
        None => Err(HdlError::Invalid(format!(
            "{path} is not a Verilog or VHDL file (.v, .sv, .vhd, .vhdl)"
        ))),
    }
}
