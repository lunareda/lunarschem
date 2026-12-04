// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Engineering-notation and safe expression evaluation helpers matching `xschem.tcl`
//! (`from_eng`, `to_eng`, `ev`, `ev7`, `ev0`).

use crate::{ScriptError, ScriptLimits};

use super::expr::eval_expr_with_vars;

/// Default significant-figure precision matching `xschem.tcl` (`ev_precision = 4`).
pub const DEFAULT_EV_PRECISION: usize = 4;

/// Parse an engineering-suffixed number (`10k`, `2.5meg`, `0.15u`, `1.5f`) into `f64`.
///
/// Mirrors `proc from_eng` in `xschem.tcl`: recognizes `"meg"` (`1e6`) or single-letter
/// case-insensitive SI suffixes (`a`, `f`, `p`, `n`, `u`, `m`, `k`, `x`, `g`, `t`).
pub fn from_eng(input: &str) -> Result<f64, ScriptError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ScriptError::Eval("empty engineering value".into()));
    }

    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut saw_digit = false;
    while matches!(bytes.get(i), Some(b'0'..=b'9')) {
        saw_digit = true;
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while matches!(bytes.get(i), Some(b'0'..=b'9')) {
            saw_digit = true;
            i += 1;
        }
    }
    if !saw_digit {
        return Err(ScriptError::Eval(format!(
            "invalid engineering number `{trimmed}`"
        )));
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let exp_start = i;
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let digit_start = i;
        while matches!(bytes.get(i), Some(b'0'..=b'9')) {
            i += 1;
        }
        if i == digit_start {
            i = exp_start;
        }
    }

    let num = trimmed[..i]
        .parse::<f64>()
        .map_err(|_| ScriptError::Eval(format!("invalid numeric prefix in `{trimmed}`")))?;
    let suffix_lower = trimmed[i..].trim().to_ascii_lowercase();
    let mult = if suffix_lower.starts_with("meg") {
        1e6
    } else {
        match suffix_lower.as_bytes().first() {
            Some(b'a') => 1e-18,
            Some(b'f') => 1e-15,
            Some(b'p') => 1e-12,
            Some(b'n') => 1e-9,
            Some(b'u') => 1e-6,
            Some(b'm') => 1e-3,
            Some(b'k') => 1e3,
            Some(b'x') => 1e6,
            Some(b'g') => 1e9,
            Some(b't') => 1e12,
            _ => 1.0,
        }
    };

    let res = num * mult;
    if res.is_finite() {
        Ok(if res == 0.0 { 0.0 } else { res })
    } else {
        Err(ScriptError::Eval(format!(
            "engineering value `{trimmed}` overflows f64"
        )))
    }
}

/// Format `value` using C `%.<precision>g` significant-digit rules.
#[must_use]
pub fn format_sig_figs(value: f64, precision: usize) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    let pr = precision.clamp(1, 15);
    let sign = if value < 0.0 { "-" } else { "" };
    let sci = format!("{:.prec$e}", value.abs(), prec = pr - 1);
    let Some((mantissa, exp_str)) = sci.split_once('e') else {
        return format!("{sign}{sci}");
    };
    let Ok(exp) = exp_str.parse::<i32>() else {
        return format!("{sign}{sci}");
    };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();

    if exp < -4 || exp >= pr as i32 {
        let head = digits.get(..1).unwrap_or("0");
        let tail = digits.get(1..).unwrap_or("").trim_end_matches('0');
        if tail.is_empty() {
            format!("{sign}{head}e{exp:+03}")
        } else {
            format!("{sign}{head}.{tail}e{exp:+03}")
        }
    } else if exp < 0 {
        let zeros = "0".repeat((-exp - 1) as usize);
        let combined = format!("0.{zeros}{digits}");
        let trimmed = combined.trim_end_matches('0').trim_end_matches('.');
        format!("{sign}{trimmed}")
    } else {
        let split = (exp as usize) + 1;
        if split >= digits.len() {
            let zeros = "0".repeat(split - digits.len());
            format!("{sign}{digits}{zeros}")
        } else {
            let int_part = &digits[..split];
            let frac_part = digits[split..].trim_end_matches('0');
            if frac_part.is_empty() {
                format!("{sign}{int_part}")
            } else {
                format!("{sign}{int_part}.{frac_part}")
            }
        }
    }
}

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

    let absi = val.abs();
    let (mult, suffix) = if absi == 0.0 {
        (1.0, "")
    } else if absi >= 1e12 {
        (1e-12, "T")
    } else if absi >= 1e9 {
        (1e-9, "G")
    } else if absi >= 1e6 {
        (1e-6, "M")
    } else if absi >= 1e3 {
        (1e-3, "k")
    } else if absi >= 0.1 {
        (1.0, "")
    } else if absi >= 1e-3 {
        (1e3, "m")
    } else if absi >= 1e-6 {
        (1e6, "u")
    } else if absi >= 1e-9 {
        (1e9, "n")
    } else if absi >= 1e-12 {
        (1e12, "p")
    } else if absi >= 1e-15 {
        (1e15, "f")
    } else {
        (1e18, "a")
    };

    let formatted = format_sig_figs(val * mult, precision);
    format!("{formatted}{suffix}")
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
