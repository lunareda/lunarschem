// SPDX-License-Identifier: GPL-3.0-or-later
//! LunarSchem's native `.lsch` and `.lsym` S-expression codec.
//!
//! Uses human-readable, git-diff-friendly KiCad-style S-expressions with zero
//! external dependencies.

pub mod parser;
pub mod s_exp;
pub mod writer;

pub(crate) const NATIVE_FORMAT_VERSION: &str = "1";

pub use parser::{
    parse_document, parse_document_with_limits, parse_schematic, parse_schematic_with_limits,
    parse_symbol, parse_symbol_with_limits,
};
pub use s_exp::{
    SExp, is_bare_atom, parse_s_exp, parse_s_exp_with_limits, write_atom, write_quoted, write_s_exp,
};
pub use writer::{write_document, write_schematic, write_symbol};
