// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Feature-independent engineering notation parsing and formatting (`from_eng`, `format_eng_value`).

use crate::ScriptError;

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
    if !value.is_finite() || value == 0.0 {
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

/// Format a numeric `f64` value in engineering notation (`50m`, `1.5f`, `10k`).
#[must_use]
pub fn format_eng_value(val: f64, precision: usize) -> String {
    if !val.is_finite() || val == 0.0 {
        return "0".to_owned();
    }
    let absi = val.abs();
    let (mult, suffix) = if absi >= 1e12 {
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
