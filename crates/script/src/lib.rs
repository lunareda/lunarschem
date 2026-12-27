// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust, `wasm32`-clean, sandboxed scripting engines for LunarSchem.
//!
//! Mirrors ADR 0002's canonical-core + pluggable-adapter design:
//! - Canonical [`ProjectConfig`] (`lunarschem.toml`), [`ScriptVfs`], [`ScriptHost`], and
//!   [`ExprEvaluator`] traits stay format- and language-agnostic.
//! - Pluggable `compat-xschem` feature (enabled by default) provides the pure-Rust sandboxed
//!   Tcl interpreter, `xschemrc` loader, `tcleval(...)` evaluator, and TOML migration helper.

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
mod config;
pub mod eng;
mod exec;
pub mod folder;
#[cfg(feature = "lua")]
pub mod lua;
mod paths;
#[cfg(feature = "compat-xschem")]
pub mod tcl;

pub use config::{digital, discover, edit, project, sections, starter, validate, workspace};
pub use confined::{ConfinedVfs, is_private_env};
pub use digital::{ConnectRuleConfig, DigitalConfig, LogicFamilyConfig};
pub use discover::{
    DEFAULT_DISCOVERY_MAX_DEPTH, DiscoveredProjectFiles, discover_project_files, normalize_dir,
};
pub use edit::{SettingLayer, SettingRow};
pub use exec::{confined, host, runtime};
pub use host::{ExprEvaluator, MemoryVfs, NoopHost, PdkVfs, ScriptHost, ScriptVfs};
#[cfg(not(target_arch = "wasm32"))]
pub use host::{NativeTclFallbackHost, NativeVfs, TclFallbackHost};
pub use project::{
    LibraryConfig, NetlistConfig, PdkConfig, ProjectConfig, ProjectMeta, ScriptConfig, SimConfig,
};
pub use runtime::{RuntimeEvaluator, ScriptRuntime};
pub use sections::{
    AiChoice, CornerConfig, LimitConfig, RunChoice, SessionState, TestbenchConfig,
    WORKSPACE_SCHEMA, WorkspaceMeta,
};
pub use validate::{Issue, Severity};
pub use workspace::{
    LOCAL_FILE_NAMES, LoadedWorkspace, SHARED_FILE_NAMES, WorkspaceError, WorkspaceFiles,
    WorkspaceFormat, find_workspace_files, find_workspace_root, load_workspace,
    parse_workspace_text, to_text,
};

/// Safety and resource bounds enforced across all script parsing and evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptLimits {
    /// Maximum script source length accepted in bytes (default 2 MiB).
    pub max_script_bytes: usize,
    /// Maximum number of parsed commands per script/block.
    pub max_commands: usize,
    /// Maximum nesting depth for `[...]`, `{...}`, array indices, and `expr` parentheses.
    pub max_nesting_depth: usize,
    /// Maximum interpreter evaluation steps before aborting runaway scripts.
    pub max_eval_steps: usize,
    /// Maximum tokens allowed in a single `expr` invocation.
    pub max_expr_tokens: usize,
    /// Maximum aggregate bytes stored in Tcl interpreter variables/output.
    pub max_var_bytes: usize,
    /// Maximum Lua VM heap allocation allowed per run in bytes.
    pub max_lua_memory_bytes: usize,
}

impl Default for ScriptLimits {
    fn default() -> Self {
        Self {
            max_script_bytes: 2 * 1024 * 1024,
            max_commands: 65_536,
            max_nesting_depth: 64,
            max_eval_steps: 200_000,
            max_expr_tokens: 2048,
            max_var_bytes: 8 * 1024 * 1024,
            max_lua_memory_bytes: 32 * 1024 * 1024,
        }
    }
}

/// Errors produced while parsing or evaluating scripts and expressions.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScriptError {
    #[error("script input exceeds limit ({size} > {max} bytes)")]
    InputTooLarge { size: usize, max: usize },
    #[error("script limit exceeded: {0}")]
    LimitExceeded(&'static str),
    #[error("syntax error at line {line}: {message}")]
    Syntax { line: usize, message: String },
    #[error("evaluation error: {0}")]
    Eval(String),
    #[error("division by zero")]
    DivideByZero,
}
