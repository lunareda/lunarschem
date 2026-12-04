// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded recursive-descent Tcl `expr` evaluator.
//!
//! Supports integer, floating-point, boolean, and string scalars, variable lookup
//! (`$x`, `${x}`, `$::ns::x`, `$arr(key)`), short-circuit `&&`/`||`/`?:`, `eq`/`ne`,
//! bitwise/shift/power (`**`) operators, and standard Tcl math functions.

use crate::{ScriptError, ScriptLimits};

/// Scalar value produced by evaluating a Tcl expression.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprValue {
    Int(i64),
    Float(f64),
    String(String),
}

impl ExprValue {
    /// Convert scalar to `f64` when numeric (or boolean keyword).
    pub fn as_f64(&self) -> Result<f64, ScriptError> {
        match self {
            Self::Int(n) => Ok(*n as f64),
            Self::Float(f) => {
                if f.is_finite() {
                    Ok(*f)
                } else {
                    Err(ScriptError::Eval("non-finite floating-point value".into()))
                }
            }
            Self::String(s) => parse_numeric_str(s.trim()).map_or_else(
                || {
                    Err(ScriptError::Eval(format!(
                        "expected numeric value but got \"{s}\""
                    )))
                },
                |v| match v {
                    Self::Int(n) => Ok(n as f64),
                    Self::Float(f) => Ok(f),
                    Self::String(_) => Err(ScriptError::Eval(format!(
                        "expected numeric value but got \"{s}\""
                    ))),
                },
            ),
        }
    }

    /// Convert scalar to `i64` when an integer or boolean keyword.
    pub fn as_i64(&self) -> Result<i64, ScriptError> {
        match self {
            Self::Int(n) => Ok(*n),
            Self::Float(_) => Err(ScriptError::Eval(format!(
                "expected integer value but got \"{}\"",
                self.to_tcl_string()
            ))),
            Self::String(s) => match parse_int_str(s.trim()) {
                Some(n) => Ok(n),
                None => parse_bool_keyword(s.trim()).map(i64::from).ok_or_else(|| {
                    ScriptError::Eval(format!("expected integer value but got \"{s}\""))
                }),
            },
        }
    }

    /// Interpret scalar as a Tcl boolean (`0`/`false`/`no`/`off` vs non-zero/`true`/`yes`/`on`).
    pub fn as_bool(&self) -> Result<bool, ScriptError> {
        match self {
            Self::Int(n) => Ok(*n != 0),
            Self::Float(f) => Ok(*f != 0.0),
            Self::String(s) => {
                let t = s.trim();
                if let Some(b) = parse_bool_keyword(t) {
                    return Ok(b);
                }
                if let Some(num) = parse_numeric_str(t) {
                    return num.as_bool();
                }
                Err(ScriptError::Eval(format!(
                    "expected boolean value but got \"{s}\""
                )))
            }
        }
    }

    /// Format scalar using canonical Tcl string conversion.
    #[must_use]
    pub fn to_tcl_string(&self) -> String {
        match self {
            Self::Int(n) => n.to_string(),
            Self::Float(f) => {
                let clean = if *f == 0.0 { 0.0 } else { *f };
                if clean.is_finite() && clean.fract() == 0.0 && clean.abs() < 1e15 {
                    format!("{clean:.1}")
                } else {
                    clean.to_string()
                }
            }
            Self::String(s) => s.clone(),
        }
    }
}

/// Evaluate a Tcl expression with no external variables using [`ScriptLimits::default()`].
pub fn eval_expr(input: &str) -> Result<ExprValue, ScriptError> {
    eval_expr_with_vars(input, &ScriptLimits::default(), &mut |_, _| None)
}

/// Evaluate a Tcl expression with variable resolution callback `resolve_var(name, index)`.
pub fn eval_expr_with_vars<F>(
    input: &str,
    limits: &ScriptLimits,
    resolve_var: &mut F,
) -> Result<ExprValue, ScriptError>
where
    F: FnMut(&str, Option<&str>) -> Option<String>,
{
    if input.len() > limits.max_script_bytes {
        return Err(ScriptError::InputTooLarge {
            size: input.len(),
            max: limits.max_script_bytes,
        });
    }
    let tokens = tokenize(input, limits)?;
    if tokens.is_empty() {
        return Err(ScriptError::Eval("empty expression".into()));
    }
    super::expr_eval::evaluate_tokens(&tokens, limits, resolve_var)
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Token {
    Int(i64),
    Float(f64),
    Ident(String),
    Str(String),
    Var { name: String, index: Option<String> },
    LParen,
    RParen,
    Comma,
    Question,
    Colon,
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    Bang,
    Tilde,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    Caret,
    Lt,
    Le,
    Gt,
    Ge,
    EqEq,
    BangEq,
    EqStr,
    NeStr,
    Shl,
    Shr,
}

fn tokenize(input: &str, limits: &ScriptLimits) -> Result<Vec<Token>, ScriptError> {
    let mut tokens = Vec::new();
    let mut pos = 0usize;

    while pos < input.len() {
        let rest = input.get(pos..).unwrap_or("");
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch.is_ascii_whitespace() {
            pos += ch.len_utf8();
            continue;
        }

        if tokens.len() >= limits.max_expr_tokens {
            return Err(ScriptError::LimitExceeded(
                "expression token count exceeds max_expr_tokens",
            ));
        }

        // Two-character operators first.
        if rest.starts_with("**") {
            tokens.push(Token::StarStar);
            pos += 2;
        } else if rest.starts_with("&&") {
            tokens.push(Token::AmpAmp);
            pos += 2;
        } else if rest.starts_with("||") {
            tokens.push(Token::PipePipe);
            pos += 2;
        } else if rest.starts_with("==") {
            tokens.push(Token::EqEq);
            pos += 2;
        } else if rest.starts_with("!=") {
            tokens.push(Token::BangEq);
            pos += 2;
        } else if rest.starts_with("<=") {
            tokens.push(Token::Le);
            pos += 2;
        } else if rest.starts_with(">=") {
            tokens.push(Token::Ge);
            pos += 2;
        } else if rest.starts_with("<<") {
            tokens.push(Token::Shl);
            pos += 2;
        } else if rest.starts_with(">>") {
            tokens.push(Token::Shr);
            pos += 2;
        } else {
            match ch {
                '(' => {
                    tokens.push(Token::LParen);
                    pos += 1;
                }
                ')' => {
                    tokens.push(Token::RParen);
                    pos += 1;
                }
                ',' => {
                    tokens.push(Token::Comma);
                    pos += 1;
                }
                '?' => {
                    tokens.push(Token::Question);
                    pos += 1;
                }
                ':' => {
                    tokens.push(Token::Colon);
                    pos += 1;
                }
                '+' => {
                    tokens.push(Token::Plus);
                    pos += 1;
                }
                '-' => {
                    tokens.push(Token::Minus);
                    pos += 1;
                }
                '*' => {
                    tokens.push(Token::Star);
                    pos += 1;
                }
                '/' => {
                    tokens.push(Token::Slash);
                    pos += 1;
                }
                '%' => {
                    tokens.push(Token::Percent);
                    pos += 1;
                }
                '!' => {
                    tokens.push(Token::Bang);
                    pos += 1;
                }
                '~' => {
                    tokens.push(Token::Tilde);
                    pos += 1;
                }
                '&' => {
                    tokens.push(Token::Amp);
                    pos += 1;
                }
                '|' => {
                    tokens.push(Token::Pipe);
                    pos += 1;
                }
                '^' => {
                    tokens.push(Token::Caret);
                    pos += 1;
                }
                '<' => {
                    tokens.push(Token::Lt);
                    pos += 1;
                }
                '>' => {
                    tokens.push(Token::Gt);
                    pos += 1;
                }
                '"' => {
                    let (s, consumed) = lex_quoted(rest)?;
                    tokens.push(Token::Str(s));
                    pos += consumed;
                }
                '{' => {
                    let (s, consumed) = lex_braced(rest, limits)?;
                    tokens.push(Token::Str(s));
                    pos += consumed;
                }
                '$' => {
                    let (var_tok, consumed) = lex_var(rest)?;
                    tokens.push(var_tok);
                    pos += consumed;
                }
                _ if ch.is_ascii_digit()
                    || (ch == '.' && rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit)) =>
                {
                    let (num_tok, consumed) = lex_number(rest)?;
                    tokens.push(num_tok);
                    pos += consumed;
                }
                _ if ch.is_ascii_alphabetic() || ch == '_' => {
                    let len = rest
                        .bytes()
                        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                        .count();
                    let ident = &rest[..len];
                    match ident {
                        "eq" => tokens.push(Token::EqStr),
                        "ne" => tokens.push(Token::NeStr),
                        _ => tokens.push(Token::Ident(ident.to_owned())),
                    }
                    pos += len;
                }
                other => {
                    return Err(ScriptError::Eval(format!(
                        "unexpected character '{other}' in expression"
                    )));
                }
            }
        }
    }

    Ok(tokens)
}

fn lex_quoted(rest: &str) -> Result<(String, usize), ScriptError> {
    let mut out = String::new();
    let mut chars = rest.char_indices();
    chars.next(); // '"'
    while let Some((idx, ch)) = chars.next() {
        match ch {
            '"' => return Ok((out, idx + 1)),
            '\\' => {
                if let Some((_, esc)) = chars.next() {
                    match esc {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        other => out.push(other),
                    }
                } else {
                    out.push('\\');
                }
            }
            other => out.push(other),
        }
    }
    Err(ScriptError::Eval("unclosed '\"' in expression".into()))
}

fn lex_braced(rest: &str, limits: &ScriptLimits) -> Result<(String, usize), ScriptError> {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut escape = false;
    for (idx, ch) in rest.char_indices() {
        if escape {
            out.push('\\');
            out.push(ch);
            escape = false;
            continue;
        }
        match ch {
            '\\' => escape = true,
            '{' => {
                depth += 1;
                if depth > limits.max_nesting_depth {
                    return Err(ScriptError::LimitExceeded(
                        "brace nesting exceeds max_nesting_depth",
                    ));
                }
                if depth > 1 {
                    out.push('{');
                }
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok((out, idx + 1));
                }
                out.push('}');
            }
            other => out.push(other),
        }
    }
    Err(ScriptError::Eval("unclosed '{' in expression".into()))
}

fn lex_var(rest: &str) -> Result<(Token, usize), ScriptError> {
    let after = &rest[1..];
    if let Some(braced) = after.strip_prefix('{') {
        let Some(end) = braced.find('}') else {
            return Err(ScriptError::Eval("unclosed '${...}' in expression".into()));
        };
        let name = braced[..end].to_owned();
        return Ok((Token::Var { name, index: None }, 1 + 1 + end + 1));
    }

    let mut idx = 0usize;
    while idx < after.len() {
        let slice = &after[idx..];
        if slice.starts_with("::") {
            idx += 2;
        } else if slice
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            idx += 1;
        } else {
            break;
        }
    }
    if idx == 0 {
        return Err(ScriptError::Eval("unexpected '$' in expression".into()));
    }
    let name = after[..idx].to_owned();
    let mut consumed = 1 + idx;

    let mut array_index = None;
    if after.get(idx..).is_some_and(|s| s.starts_with('(')) {
        let idx_rest = &after[idx + 1..];
        let mut pdepth = 1usize;
        let mut close_pos = None;
        for (i, ch) in idx_rest.char_indices() {
            match ch {
                '(' => pdepth += 1,
                ')' => {
                    pdepth -= 1;
                    if pdepth == 0 {
                        close_pos = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = close_pos else {
            return Err(ScriptError::Eval(
                "unclosed array index in expression".into(),
            ));
        };
        array_index = Some(idx_rest[..end].to_owned());
        consumed += 1 + end + 1;
    }

    Ok((
        Token::Var {
            name,
            index: array_index,
        },
        consumed,
    ))
}

fn lex_number(rest: &str) -> Result<(Token, usize), ScriptError> {
    if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        let len = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
        if len == 0 {
            return Err(ScriptError::Eval("invalid hexadecimal literal".into()));
        }
        let val = i64::from_str_radix(&hex[..len], 16)
            .map_err(|_| ScriptError::Eval("hex literal out of i64 range".into()))?;
        return Ok((Token::Int(val), 2 + len));
    }
    if let Some(oct) = rest.strip_prefix("0o").or_else(|| rest.strip_prefix("0O")) {
        let len = oct
            .bytes()
            .take_while(|b| (b'0'..=b'7').contains(b))
            .count();
        if len == 0 {
            return Err(ScriptError::Eval("invalid octal literal".into()));
        }
        let val = i64::from_str_radix(&oct[..len], 8)
            .map_err(|_| ScriptError::Eval("octal literal out of i64 range".into()))?;
        return Ok((Token::Int(val), 2 + len));
    }
    if let Some(bin) = rest.strip_prefix("0b").or_else(|| rest.strip_prefix("0B")) {
        let len = bin.bytes().take_while(|b| *b == b'0' || *b == b'1').count();
        if len == 0 {
            return Err(ScriptError::Eval("invalid binary literal".into()));
        }
        let val = i64::from_str_radix(&bin[..len], 2)
            .map_err(|_| ScriptError::Eval("binary literal out of i64 range".into()))?;
        return Ok((Token::Int(val), 2 + len));
    }

    let bytes = rest.as_bytes();
    let mut i = 0usize;
    let mut is_float = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        is_float = true;
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let exp_start = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let digits_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits_start {
            i = exp_start;
        } else {
            is_float = true;
        }
    }

    let slice = &rest[..i];
    if is_float {
        let val = slice
            .parse::<f64>()
            .map_err(|_| ScriptError::Eval(format!("invalid float literal `{slice}`")))?;
        if !val.is_finite() {
            return Err(ScriptError::Eval(format!(
                "non-finite float literal `{slice}`"
            )));
        }
        Ok((Token::Float(val), i))
    } else if let Ok(val) = slice.parse::<i64>() {
        Ok((Token::Int(val), i))
    } else {
        let val = slice
            .parse::<f64>()
            .map_err(|_| ScriptError::Eval(format!("invalid integer literal `{slice}`")))?;
        if !val.is_finite() {
            return Err(ScriptError::Eval("numeric literal overflow".into()));
        }
        Ok((Token::Float(val), i))
    }
}

pub(super) fn parse_bool_keyword(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => Some(true),
        "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub(super) fn parse_int_str(s: &str) -> Option<i64> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else if let Some(oct) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        i64::from_str_radix(oct, 8).ok()
    } else if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        i64::from_str_radix(bin, 2).ok()
    } else {
        s.parse::<i64>().ok()
    }
}

pub(super) fn parse_numeric_str(s: &str) -> Option<ExprValue> {
    if let Some(n) = parse_int_str(s) {
        return Some(ExprValue::Int(n));
    }
    if let Ok(f) = s.parse::<f64>()
        && f.is_finite()
    {
        return Some(ExprValue::Float(f));
    }
    None
}
