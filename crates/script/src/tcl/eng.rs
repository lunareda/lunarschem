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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_engineering_suffixes_matching_xschem() {
        assert_eq!(from_eng("2.5meg"), Ok(2.5e6));
        assert_eq!(from_eng("10k"), Ok(1e4));
        assert_eq!(from_eng("0.15u"), Ok(1.5e-7));
        assert_eq!(from_eng("-4.7m"), Ok(-4.7e-3));
        let Ok(val) = from_eng("1.5f") else {
            assert_eq!(from_eng("1.5f"), Ok(1.5e-15));
            return;
        };
        assert!((val - 1.5e-15).abs() < 1e-29);
        assert_eq!(from_eng("42"), Ok(42.0));
        assert!(from_eng("abc").is_err());
    }

    #[test]
    fn formats_to_eng_and_ev_variants_with_symbolic_fallbacks() {
        assert_eq!(to_eng("0.25", 4), "0.25");
        assert_eq!(to_eng("0.05", 4), "50m");
        assert_eq!(to_eng("1.5e-15", 4), "1.5f");
        assert_eq!(to_eng("0.125 * 10 / 2 / 1", 4), "0.625");
        assert_eq!(to_eng("0.0", 4), "0");

        assert_eq!(ev("2 * W_N", 4), "2 * W_N");
        assert_eq!(ev0("2 * W_N", 4), "0");
        assert_eq!(ev7("1.0 / 3.0"), "0.3333333");
        assert_eq!(format_sig_figs(9.9999, 4), "10");
        assert_eq!(format_sig_figs(1.23e-6, 4), "1.23e-06");
    }
}
