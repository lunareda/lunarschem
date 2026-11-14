// SPDX-License-Identifier: GPL-3.0-or-later
//! FerroSchem's native `.fsch` and `.fsym` S-expression codec.
//!
//! Uses human-readable, git-diff-friendly KiCad-style S-expressions with zero
//! external dependencies.

pub mod s_exp;

pub use s_exp::{
    SExp, is_bare_atom, parse_s_exp, parse_s_exp_with_limits, write_atom, write_quoted, write_s_exp,
};
