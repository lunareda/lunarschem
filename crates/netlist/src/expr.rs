// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Pure-Rust bounded recursive-descent evaluator for xschem `expr(...)`, `expr_eng(...)`,
//! and `expr_eng4(...)` attribute expressions.
//!
//! Clean-room Rust port of `reference/xschem/src/eval_expr.y` and engineering number
//! helpers from `reference/xschem/src/editprop.c` (`atof_eng`, `dtoa_eng`).

use std::fmt::Write as _;

/// Hard cap on parenthesis/call recursion depth while evaluating `expr(...)`.
pub const MAX_EXPR_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExprKind {
    Plain,
    Eng,
    Eng4,
}

impl ExprKind {
    const fn prefix_len(self) -> usize {
        match self {
            Self::Plain => "expr(".len(),
            Self::Eng => "expr_eng(".len(),
            Self::Eng4 => "expr_eng4(".len(),
        }
    }
}

/// Evaluate all `expr(...)`, `expr_eng(...)`, and `expr_eng4(...)` spans in `input`.
///
/// If an expression contains symbolic SPICE parameters (such as `W_N`), division by zero,
/// non-finite arithmetic, or a syntax error, strips the `expr(...)` wrapper while leaving
/// its inner text intact (matching xschem's `remove_expr` fallback in `eval_expr.y`).
#[must_use]
pub fn eval_expr(input: &str) -> String {
    if !input.contains("expr(") && !input.contains("expr_eng(") && !input.contains("expr_eng4(") {
        return input.to_owned();
    }

    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while pos < input.len() {
        let rest = input.get(pos..).unwrap_or("");
        let Some((rel_start, kind)) = find_next_expr(input, pos) else {
            out.push_str(rest);
            break;
        };

        out.push_str(rest.get(..rel_start).unwrap_or(""));
        let expr_start = pos + rel_start;
        let inner_start = expr_start + kind.prefix_len();

        let Some(close_idx) = find_matching_paren(input, inner_start) else {
            out.push_str(input.get(expr_start..).unwrap_or(""));
            break;
        };

        let raw_inner = input.get(inner_start..close_idx).unwrap_or("");
        let eval_target = strip_outer_single_quotes(raw_inner);
        if let Some(val) = evaluate_math_expr(eval_target) {
            match kind {
                ExprKind::Plain => out.push_str(&format_sig_figs(val, 15)),
                ExprKind::Eng => out.push_str(&format_eng(val, 4)),
                ExprKind::Eng4 => out.push_str(&format_eng(val, 4)),
            }
        } else {
            // Symbolic fallback (`remove_expr`): strip outer `expr(...)` and any nested
            // `expr(...)` wrappers while keeping inner text (including `'...'`) intact.
            out.push_str(&strip_expr_wrappers(raw_inner));
        }

        pos = close_idx + 1;
    }

    out
}

fn find_next_expr(input: &str, from: usize) -> Option<(usize, ExprKind)> {
    let slice = input.get(from..)?;
    let mut offset = 0usize;
    while offset < slice.len() {
        let tail = slice.get(offset..)?;
        let kind = if tail.starts_with("expr(") {
            Some(ExprKind::Plain)
        } else if tail.starts_with("expr_eng(") {
            Some(ExprKind::Eng)
        } else if tail.starts_with("expr_eng4(") {
            Some(ExprKind::Eng4)
        } else {
            None
        };

        if let Some(k) = kind {
            let abs_idx = from + offset;
            let prev_is_ident = abs_idx > 0
                && input
                    .get(..abs_idx)
                    .and_then(|s| s.chars().next_back())
                    .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
            if !prev_is_ident {
                return Some((offset, k));
            }
        }

        let ch_len = tail.chars().next().map_or(1, char::len_utf8);
        offset += ch_len;
    }
    None
}

fn find_matching_paren(input: &str, inner_start: usize) -> Option<usize> {
    let tail = input.get(inner_start..)?;
    let mut depth = 1usize;
    let mut in_single_quote = false;
    for (rel_idx, ch) in tail.char_indices() {
        if ch == '\'' {
            in_single_quote = !in_single_quote;
            continue;
        }
        if !in_single_quote {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
                if depth == 0 {
                    return Some(inner_start + rel_idx);
                }
            }
        }
    }
    None
}

fn strip_outer_single_quotes(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && let Some(inner) = trimmed
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
        && !inner.contains('\'')
    {
        return inner;
    }
    trimmed
}

fn strip_expr_wrappers(raw: &str) -> String {
    if !raw.contains("expr(") && !raw.contains("expr_eng(") && !raw.contains("expr_eng4(") {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut pos = 0usize;
    let mut skip_depths: Vec<usize> = Vec::new();
    let mut paren_depth = 0usize;

    while let Some(ch) = raw.get(pos..).and_then(|s| s.chars().next()) {
        let rest = raw.get(pos..).unwrap_or("");
        let kind = if rest.starts_with("expr(") {
            Some(ExprKind::Plain)
        } else if rest.starts_with("expr_eng(") {
            Some(ExprKind::Eng)
        } else if rest.starts_with("expr_eng4(") {
            Some(ExprKind::Eng4)
        } else {
            None
        };
        if let Some(k) = kind {
            let prev_is_ident = pos > 0
                && raw
                    .get(..pos)
                    .and_then(|s| s.chars().next_back())
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            if !prev_is_ident {
                paren_depth += 1;
                skip_depths.push(paren_depth);
                pos += k.prefix_len();
                continue;
            }
        }

        if ch == '(' {
            paren_depth += 1;
            out.push(ch);
        } else if ch == ')' {
            if skip_depths.last().copied() == Some(paren_depth) {
                skip_depths.pop();
            } else {
                out.push(ch);
            }
            paren_depth = paren_depth.saturating_sub(1);
        } else {
            out.push(ch);
        }
        pos += ch.len_utf8();
    }
    out
}

fn evaluate_math_expr(expr: &str) -> Option<f64> {
    let mut parser = ExprParser {
        src: expr,
        pos: 0,
        depth: 0,
    };
    let val = parser.parse_ternary()?;
    parser.skip_ws();
    if parser.pos != parser.src.len() || !val.is_finite() {
        return None;
    }
    Some(if val == 0.0 { 0.0 } else { val })
}

struct ExprParser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
}

impl<'a> ExprParser<'a> {
    fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn skip_ws(&mut self) {
        let trimmed = self.rest().trim_start_matches([' ', '\t', '\n', '\r']);
        self.pos = self.src.len().saturating_sub(trimmed.len());
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.rest().starts_with(pat)
    }

    fn parse_ternary(&mut self) -> Option<f64> {
        let cond = self.parse_equality()?;
        self.skip_ws();
        if self.starts_with("?") {
            self.pos += 1;
            let when_true = self.parse_ternary()?;
            self.skip_ws();
            if !self.starts_with(":") {
                return None;
            }
            self.pos += 1;
            let when_false = self.parse_ternary()?;
            Some(if cond != 0.0 { when_true } else { when_false })
        } else {
            Some(cond)
        }
    }

    fn parse_equality(&mut self) -> Option<f64> {
        let mut lhs = self.parse_relational()?;
        loop {
            self.skip_ws();
            if self.starts_with("==") {
                self.pos += 2;
                let rhs = self.parse_relational()?;
                lhs = if lhs == rhs { 1.0 } else { 0.0 };
            } else if self.starts_with("!=") {
                self.pos += 2;
                let rhs = self.parse_relational()?;
                lhs = if lhs != rhs { 1.0 } else { 0.0 };
            } else {
                break;
            }
        }
        Some(lhs)
    }

    fn parse_relational(&mut self) -> Option<f64> {
        let mut lhs = self.parse_additive()?;
        loop {
            self.skip_ws();
            if self.starts_with("<=") {
                self.pos += 2;
                let rhs = self.parse_additive()?;
                lhs = if lhs <= rhs { 1.0 } else { 0.0 };
            } else if self.starts_with(">=") {
                self.pos += 2;
                let rhs = self.parse_additive()?;
                lhs = if lhs >= rhs { 1.0 } else { 0.0 };
            } else if self.starts_with("<") {
                self.pos += 1;
                let rhs = self.parse_additive()?;
                lhs = if lhs < rhs { 1.0 } else { 0.0 };
            } else if self.starts_with(">") {
                self.pos += 1;
                let rhs = self.parse_additive()?;
                lhs = if lhs > rhs { 1.0 } else { 0.0 };
            } else {
                break;
            }
        }
        Some(lhs)
    }

    fn parse_additive(&mut self) -> Option<f64> {
        let mut lhs = self.parse_multiplicative()?;
        loop {
            self.skip_ws();
            if self.starts_with("+") {
                self.pos += 1;
                lhs += self.parse_multiplicative()?;
            } else if self.starts_with("-") {
                self.pos += 1;
                lhs -= self.parse_multiplicative()?;
            } else {
                break;
            }
        }
        Some(lhs)
    }

    fn parse_multiplicative(&mut self) -> Option<f64> {
        let mut lhs = self.parse_unary()?;
        loop {
            self.skip_ws();
            if self.starts_with("*") {
                self.pos += 1;
                lhs *= self.parse_unary()?;
            } else if self.starts_with("/") {
                self.pos += 1;
                let rhs = self.parse_unary()?;
                if rhs == 0.0 {
                    return None;
                }
                lhs /= rhs;
            } else if self.starts_with("%") {
                self.pos += 1;
                let rhs = self.parse_unary()?;
                let li = truncate_to_i64(lhs)?;
                let ri = truncate_to_i64(rhs)?;
                if ri == 0 {
                    return None;
                }
                lhs = li.checked_rem(ri)? as f64;
            } else {
                break;
            }
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        self.skip_ws();
        if self.starts_with("-") {
            self.pos += 1;
            Some(-self.parse_unary()?)
        } else if self.starts_with("+") {
            self.pos += 1;
            self.parse_unary()
        } else {
            self.parse_power()
        }
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_primary()?;
        self.skip_ws();
        if self.starts_with("^") {
            self.pos += 1;
            let exp = self.parse_unary()?;
            Some(base.powf(exp))
        } else {
            Some(base)
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        self.skip_ws();
        let rest = self.rest();
        let first = rest.chars().next()?;

        if first == '(' {
            if self.depth >= MAX_EXPR_DEPTH {
                return None;
            }
            self.pos += 1;
            self.depth += 1;
            let inner = self.parse_ternary()?;
            self.skip_ws();
            if !self.starts_with(")") {
                return None;
            }
            self.pos += 1;
            self.depth -= 1;
            return Some(inner);
        }

        if first == '.' || first.is_ascii_digit() {
            return self.parse_number();
        }

        if first.is_ascii_alphabetic() {
            return self.parse_ident_or_call();
        }

        None
    }

    fn parse_number(&mut self) -> Option<f64> {
        let rest = self.rest();
        let mut end = 0usize;
        let bytes = rest.as_bytes();
        while end < bytes.len() {
            let b = *bytes.get(end)?;
            let is_exp_sign = (b == b'+' || b == b'-')
                && end > 0
                && matches!(bytes.get(end - 1), Some(b'e' | b'E'));
            if b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || is_exp_sign {
                end += 1;
            } else {
                break;
            }
        }
        if end == 0 {
            return None;
        }
        let token = rest.get(..end)?;
        let val = parse_eng_number(token)?;
        self.pos += end;
        Some(val)
    }

    fn parse_ident_or_call(&mut self) -> Option<f64> {
        let rest = self.rest();
        let end = rest
            .char_indices()
            .find(|&(_, ch)| !ch.is_ascii_alphanumeric())
            .map_or(rest.len(), |(idx, _)| idx);
        let ident = rest.get(..end)?;
        self.pos += end;
        self.skip_ws();

        if self.starts_with("(") {
            if self.depth >= MAX_EXPR_DEPTH {
                return None;
            }
            self.pos += 1;
            self.depth += 1;
            let arg = self.parse_ternary()?;
            self.skip_ws();
            if !self.starts_with(")") {
                return None;
            }
            self.pos += 1;
            self.depth -= 1;
            eval_builtin_fn(ident, arg)
        } else {
            eval_builtin_const(ident)
        }
    }
}

fn truncate_to_i64(val: f64) -> Option<i64> {
    if !val.is_finite() || val < (i64::MIN as f64) || val > (i64::MAX as f64) {
        return None;
    }
    Some(val as i64)
}

fn eval_builtin_const(name: &str) -> Option<f64> {
    match name {
        "pi" => Some(std::f64::consts::PI),
        "e" => Some(std::f64::consts::E),
        "k" => Some(1.380_649e-23),
        "h" => Some(6.626_07e-34),
        "echarge" => Some(1.602_176_46e-19),
        "abszero" => Some(273.15),
        "c" => Some(2.997_924_58e8),
        _ => None,
    }
}

fn eval_builtin_fn(name: &str, x: f64) -> Option<f64> {
    let val = match name {
        "int" => {
            if x < 0.0 {
                x.ceil()
            } else {
                x.floor()
            }
        }
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" => x.tan(),
        "asin" => x.asin(),
        "acos" => x.acos(),
        "atan" => x.atan(),
        "log" => x.log10(),
        "ln" => x.ln(),
        "exp" => x.exp(),
        "sqrt" => x.sqrt(),
        "round" => x.round(),
        "round1" => (x * 10.0).round() / 10.0,
        "round6" => (x * 1_000_000.0).round() / 1_000_000.0,
        _ => return None,
    };
    val.is_finite().then_some(val)
}

fn parse_eng_number(token: &str) -> Option<f64> {
    if let Ok(direct) = token.parse::<f64>() {
        return direct.is_finite().then_some(direct);
    }

    let bytes = token.as_bytes();
    let mut num_end = 0usize;
    let mut seen_dot = false;
    let mut seen_exp = false;
    while num_end < bytes.len() {
        let b = *bytes.get(num_end)?;
        if b.is_ascii_digit() {
            num_end += 1;
        } else if b == b'.' && !seen_dot && !seen_exp {
            seen_dot = true;
            num_end += 1;
        } else if (b == b'e' || b == b'E') && !seen_exp && num_end > 0 {
            let next = bytes.get(num_end + 1).copied();
            let after_sign = bytes.get(num_end + 2).copied();
            let valid_exp = matches!(next, Some(d) if d.is_ascii_digit())
                || (matches!(next, Some(b'+' | b'-'))
                    && matches!(after_sign, Some(d) if d.is_ascii_digit()));
            if valid_exp {
                seen_exp = true;
                num_end += 1;
                if matches!(next, Some(b'+' | b'-')) {
                    num_end += 1;
                }
            } else {
                break;
            }
        } else {
            break;
        }
    }
    if num_end == 0 {
        return None;
    }

    let base: f64 = token.get(..num_end)?.parse().ok()?;
    let suffix = token.get(num_end..).unwrap_or("");
    let mul = if suffix.is_empty() {
        1.0
    } else if suffix.len() >= 3 && suffix.get(..3)?.eq_ignore_ascii_case("meg") {
        1e6
    } else {
        match suffix.chars().next()? {
            't' | 'T' => 1e12,
            'g' | 'G' => 1e9,
            'x' | 'X' | 'M' => 1e6,
            'k' | 'K' => 1e3,
            'm' => 1e-3,
            'u' | 'U' => 1e-6,
            'n' | 'N' => 1e-9,
            'p' | 'P' => 1e-12,
            'f' | 'F' => 1e-15,
            'a' | 'A' => 1e-18,
            _ => return None,
        }
    };
    let scaled = base * mul;
    scaled.is_finite().then_some(scaled)
}

fn format_sig_figs(val: f64, sig_figs: usize) -> String {
    if val == 0.0 || !val.is_finite() {
        return "0".to_owned();
    }
    let sig = sig_figs.clamp(1, 15);
    let neg = val < 0.0;
    let abs = val.abs();
    let sci = format!("{abs:.prec$e}", prec = sig - 1);
    let Some((mant, exp_str)) = sci.split_once('e') else {
        return format!("{val}");
    };
    let Ok(exp) = exp_str.parse::<i32>() else {
        return format!("{val}");
    };

    let mut digits: String = mant.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }

    let mut out = String::new();
    if neg {
        out.push('-');
    }

    if exp >= -4 && exp < sig as i32 {
        let int_digits = exp + 1;
        if int_digits <= 0 {
            out.push_str("0.");
            for _ in 0..(-int_digits) {
                out.push('0');
            }
            out.push_str(&digits);
        } else {
            let int_len = int_digits as usize;
            if int_len >= digits.len() {
                out.push_str(&digits);
                for _ in 0..(int_len - digits.len()) {
                    out.push('0');
                }
            } else {
                out.push_str(digits.get(..int_len).unwrap_or(""));
                out.push('.');
                out.push_str(digits.get(int_len..).unwrap_or(""));
            }
        }
    } else {
        out.push_str(digits.get(..1).unwrap_or("0"));
        if digits.len() > 1 {
            out.push('.');
            out.push_str(digits.get(1..).unwrap_or(""));
        }
        let exp_sign = if exp >= 0 { '+' } else { '-' };
        let _ = write!(out, "e{exp_sign}{:02}", exp.unsigned_abs());
    }

    out
}

fn format_eng(mut val: f64, precision: usize) -> String {
    let absi = val.abs();
    if absi == 0.0 || absi < 0.999_999e-23 {
        return "0".to_owned();
    }
    let suffix = if absi > 0.999_999e12 {
        val /= 1e12;
        "T"
    } else if absi > 0.999_999e9 {
        val /= 1e9;
        "G"
    } else if absi > 0.999_999e6 {
        val /= 1e6;
        "MEG"
    } else if absi > 0.999_999e3 {
        val /= 1e3;
        "k"
    } else if absi > 0.999_999e-1 {
        ""
    } else if absi > 0.999_999e-3 {
        val *= 1e3;
        "m"
    } else if absi > 0.999_999e-6 {
        val *= 1e6;
        "u"
    } else if absi > 0.999_999e-9 {
        val *= 1e9;
        "n"
    } else if absi > 0.999_999e-12 {
        val *= 1e12;
        "p"
    } else if absi > 0.999_999e-15 {
        val *= 1e15;
        "f"
    } else {
        val *= 1e18;
        "a"
    };
    format!("{}{}", format_sig_figs(val, precision), suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_sky130_mosfet_constant_expressions() {
        assert_eq!(
            eval_expr("ad=expr('int((1 + 1)/2) * 1 / 1 * 0.29')"),
            "ad=0.29"
        );
        assert_eq!(
            eval_expr("pd=expr('2*int((1 + 1)/2) * (1 / 1 + 0.29)')"),
            "pd=2.58"
        );
        assert_eq!(
            eval_expr("ad=expr('int((2 + 1)/2) * 0.5 / 2 * 0.29')"),
            "ad=0.0725"
        );
        assert_eq!(eval_expr("nrd=expr('0.29 / 1 ')"), "nrd=0.29");
    }

    #[test]
    fn strips_expr_wrapper_when_symbolic_parameters_remain() {
        assert_eq!(
            eval_expr("ad=expr('int((1 + 1)/2) * W_N / 1 * 0.29')"),
            "ad='int((1 + 1)/2) * W_N / 1 * 0.29'"
        );
        assert_eq!(
            eval_expr("ad=expr(3*xa) pd=expr(2*(3+xa))"),
            "ad=3*xa pd=2*(3+xa)"
        );
    }

    #[test]
    fn supports_engineering_units_functions_ternary_and_precedence() {
        assert_eq!(eval_expr("expr(1k + 500)"), "1500");
        assert_eq!(eval_expr("expr(2meg * 1u)"), "2");
        assert_eq!(eval_expr("expr(1.5e-3 * 2k)"), "3");
        assert_eq!(eval_expr("expr_eng(4700)"), "4.7k");
        assert_eq!(eval_expr("expr_eng4(0.0000012346)"), "1.235u");
        assert_eq!(eval_expr("expr(int(-1.7))"), "-1");
        assert_eq!(eval_expr("expr(sqrt(16) + round1(1.26))"), "5.3");
        assert_eq!(eval_expr("expr(log(100) + round(ln(e)))"), "3");
        assert_eq!(eval_expr("expr(2 > 1 ? 10 : 20)"), "10");
        assert_eq!(eval_expr("expr(2 == 3 ? 10 : 20)"), "20");
        assert_eq!(eval_expr("expr(-2^2)"), "-4");
        assert_eq!(eval_expr("expr(2^3^2)"), "512");
        assert_eq!(eval_expr("expr(10 % 3)"), "1");
    }

    #[test]
    fn falls_back_safely_on_div_by_zero_and_deep_nesting() {
        assert_eq!(eval_expr("x=expr(1 / 0)"), "x=1 / 0");
        let deep = format!("expr({}1{})", "(".repeat(80), ")".repeat(80));
        let stripped = eval_expr(&deep);
        assert!(!stripped.contains("expr("));
        assert!(stripped.contains('1'));
    }

    #[test]
    fn ignores_non_expr_identifiers_and_unclosed_parens() {
        assert_eq!(eval_expr("my_expr(1+1)"), "my_expr(1+1)");
        assert_eq!(eval_expr("expr(1+1"), "expr(1+1");
    }
}
