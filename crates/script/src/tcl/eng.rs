// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Engineering-notation and safe expression evaluation helpers matching `xschem.tcl`
//! (`from_eng`, `to_eng`, `ev`, `ev7`, `ev0`).

use crate::ScriptLimits;

pub use crate::eng::{DEFAULT_EV_PRECISION, format_eng_value, format_sig_figs, from_eng};

use super::expr::eval_expr_with_vars;

/// Evaluate `expr_str` and format in engineering notation (returning `expr_str` unchanged on error).
#[must_use]
pub fn to_eng(expr_str: &str, precision: usize) -> String {
    to_eng_with_vars(
        expr_str,
        precision,
        &ScriptLimits::default(),
        &mut |_, _| None,
    )
}

/// Evaluate `expr_str` with variable lookup and format in engineering notation.
pub fn to_eng_with_vars<F>(
    expr_str: &str,
    precision: usize,
    limits: &ScriptLimits,
    resolve_var: &mut F,
) -> String
where
    F: FnMut(&str, Option<&str>) -> Option<String>,
{
    let Ok(val) = eval_expr_with_vars(expr_str, limits, resolve_var).and_then(|v| v.as_f64())
    else {
        return expr_str.to_owned();
    };
    format_eng_value(val, precision)
}

/// Evaluate `expr_str` with `precision` significant digits, returning `expr_str` unchanged on error.
#[must_use]
pub fn ev(expr_str: &str, precision: usize) -> String {
    ev_with_vars(
        expr_str,
        precision,
        &ScriptLimits::default(),
        &mut |_, _| None,
    )
}

/// Evaluate `expr_str` with variable lookup, returning `expr_str` unchanged on error.
pub fn ev_with_vars<F>(
    expr_str: &str,
    precision: usize,
    limits: &ScriptLimits,
    resolve_var: &mut F,
) -> String
where
    F: FnMut(&str, Option<&str>) -> Option<String>,
{
    match eval_expr_with_vars(expr_str, limits, resolve_var).and_then(|v| v.as_f64()) {
        Ok(val) => format_sig_figs(val, precision),
        Err(_) => expr_str.to_owned(),
    }
}

/// Evaluate `expr_str` with 7 significant digits (`proc ev7`), falling back to `expr_str` on error.
#[must_use]
pub fn ev7(expr_str: &str) -> String {
    ev(expr_str, 7)
}

/// Evaluate `expr_str` with variable lookup and 7 significant digits (`proc ev7`).
pub fn ev7_with_vars<F>(expr_str: &str, limits: &ScriptLimits, resolve_var: &mut F) -> String
where
    F: FnMut(&str, Option<&str>) -> Option<String>,
{
    ev_with_vars(expr_str, 7, limits, resolve_var)
}

/// Evaluate `expr_str` (`proc ev0`), falling back to `"0"` on error.
#[must_use]
pub fn ev0(expr_str: &str, precision: usize) -> String {
    ev0_with_vars(
        expr_str,
        precision,
        &ScriptLimits::default(),
        &mut |_, _| None,
    )
}

/// Evaluate `expr_str` with variable lookup (`proc ev0`), falling back to `"0"` on error.
pub fn ev0_with_vars<F>(
    expr_str: &str,
    precision: usize,
    limits: &ScriptLimits,
    resolve_var: &mut F,
) -> String
where
    F: FnMut(&str, Option<&str>) -> Option<String>,
{
    match eval_expr_with_vars(expr_str, limits, resolve_var).and_then(|v| v.as_f64()) {
        Ok(val) => format_sig_figs(val, precision),
        Err(_) => "0".to_owned(),
    }
}
