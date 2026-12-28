// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust Tcl dodekalogue parser, `expr` evaluator, sandboxed runtime,
//! `xschem` engineering math helpers, and `xschemrc` loader (`compat-xschem`).

mod builtins;
pub mod eng;
pub mod eval;
pub mod expr;
mod expr_eval;
pub mod parser;
pub mod xschemrc;

pub(crate) use builtins::active_spice_simulator;
pub use eng::{
    ev, ev_with_vars, ev0, ev0_with_vars, ev7, ev7_with_vars, format_sig_figs, from_eng, to_eng,
    to_eng_with_vars,
};
pub use eval::{TclInterp, contains_tcleval};
pub use expr::{ExprValue, eval_expr, eval_expr_with_vars};
pub use parser::{Command, Script, VarRef, Word, WordPart, parse_script, parse_script_with_limits};
pub use xschemrc::{load_xschemrc, migrate_xschemrc_to_toml};
