// SPDX-License-Identifier: GPL-3.0-or-later
//! Language- and format-agnostic inline expression evaluation port.

use std::sync::Arc;

use crate::{Instance, Symbol};

/// Read-only circuit context supplied to an [`InlineEvaluator`].
#[derive(Debug, Clone, Copy, Default)]
pub struct EvalContext<'a> {
    pub instance: Option<&'a Instance>,
    pub symbol: Option<&'a Symbol>,
    pub schematic_name: Option<&'a str>,
    pub hier_path: &'a str,
}

/// Language- and format-agnostic port for evaluating inline schematic/symbol
/// expressions (e.g. `tcleval(...)`, future `lua(...)`) without coupling `L1 netlist`
/// or `L1 render` to any scripting engine.
pub trait InlineEvaluator {
    /// Fast-path check returning `true` only when `input` contains an inline
    /// expression handled by this evaluator.
    fn needs_eval(&self, input: &str) -> bool;

    /// Evaluate inline expressions inside `input` within `ctx`.
    fn eval_inline(&mut self, input: &str, ctx: &EvalContext<'_>) -> Result<String, String>;

    /// Text of a SPICE file that a subcircuit definition includes, when files can be read here.
    fn read_include(&mut self, _path: &str) -> Option<Arc<str>> {
        None
    }
}
