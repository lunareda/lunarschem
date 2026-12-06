// SPDX-License-Identifier: GPL-3.0-or-later
//! Portable SPICE `B`-source behavioral equation validation, multi-line
//! SPICE continuation formatting, and curated preset templates.
//!
//! SPICE `B`-sources (`ASRC`) are part of `ngspice`'s core solver and run
//! identically on Desktop native `ngspice` and WebAssembly `ngspice-wasm`,
//! forming Tier 1 of FerroSchem's dual-tier custom component system.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::config::PrepareDiagnostic;

/// Maximum accepted `B`-source equation length in bytes.
pub const MAX_BEHAVIORAL_EXPR_BYTES: usize = 8 * 1024;
/// Maximum accepted line count in a multi-line `B`-source expression.
pub const MAX_BEHAVIORAL_LINES: usize = 64;

const FORBIDDEN_EXPR_TOKENS: &[&str] = &[
    "`", "$(", ".control", ".endc", ".end", ".include", ".inc", ".lib", ".osdi", ".exec",
    ".csparam", ".subckt", ".ends", "shell", "system", "cshell", "pipe", "codeload",
];

const SPICE_MATH_BUILTINS: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "exp", "log",
    "log10", "ln", "sqrt", "abs", "sgn", "pwr", "pow", "min", "max", "pwl", "idt", "ddt", "u",
    "uramp", "floor", "ceil", "nint", "int", "time", "temp", "temper", "hertz", "pi", "e", "v",
    "i",
];

/// Output quantity controlled by a SPICE `B`-source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BehavioralKind {
    Voltage,
    Current,
}

/// Curated portable `B`-source preset template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BehavioralPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub symbol_id: &'static str,
    pub kind: BehavioralKind,
    pub func: &'static str,
    pub description: &'static str,
}

/// Diagnostic severity for behavioral equation validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BehavioralSeverity {
    Warning,
    Error,
}

/// Single diagnostic reported by [`validate_bsource_expr`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BehavioralDiagnostic {
    pub severity: BehavioralSeverity,
    pub message: String,
}

/// Result of validating a `B`-source behavioral equation (`V=...` or `I=...`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BehavioralValidation {
    pub valid: bool,
    pub kind: Option<BehavioralKind>,
    pub normalized_spice: String,
    pub referenced_nodes: Vec<String>,
    pub referenced_params: Vec<String>,
    pub diagnostics: Vec<BehavioralDiagnostic>,
}

const BUILTIN_PRESETS: &[BehavioralPreset] = &[
    BehavioralPreset {
        id: "dc_offset",
        label: "Constant Voltage",
        category: "Basic",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Voltage,
        func: "V=1.0",
        description: "Constant 1 V behavioral voltage source",
    },
    BehavioralPreset {
        id: "diff_gain",
        label: "Differential Gain",
        category: "Amplifiers",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Voltage,
        func: "V=100 * V(inp, inm)",
        description: "Linear differential voltage amplifier between inp and inm",
    },
    BehavioralPreset {
        id: "soft_limiter",
        label: "Soft Tanh Limiter",
        category: "Nonlinear",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Voltage,
        func: "V=1.65 + 1.65 * tanh(10 * V(inp, inm))",
        description: "Smooth 0..3.3 V rail-to-rail hyperbolic-tangent limiter",
    },
    BehavioralPreset {
        id: "ideal_comparator",
        label: "Smooth Comparator",
        category: "Mixed-Signal",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Voltage,
        func: "V=3.3 * (0.5 + 0.5 * tanh(1000 * (V(inp) - V(inm))))",
        description: "Convergence-friendly behavioral comparator (0 V to 3.3 V)",
    },
    BehavioralPreset {
        id: "nonlinear_res",
        label: "Voltage-Controlled Conductance",
        category: "Nonlinear",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Current,
        func: "I=V(p, m) / 1k",
        description: "Behavioral current source modeling a 1 kOhm branch element",
    },
    BehavioralPreset {
        id: "vco_sine",
        label: "Behavioral VCO Sine",
        category: "RF & Timing",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Voltage,
        func: "V=1.65 + 1.65 * sin(2 * 3.14159265 * (1e6 + 5e5 * V(ctrl)) * time)",
        description: "Voltage-controlled sinusoidal oscillator modulated by V(ctrl)",
    },
    BehavioralPreset {
        id: "integrator_idt",
        label: "Ideal Integrator (idt)",
        category: "Dynamics",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Voltage,
        func: "V=idt(V(ctrl) / 1e-6, 0)",
        description: "Time-domain integral of V(ctrl) with 1 us time constant",
    },
    BehavioralPreset {
        id: "pwl_waveform",
        label: "Time PWL Expression",
        category: "Sources",
        symbol_id: "devices/bsource.sym",
        kind: BehavioralKind::Voltage,
        func: "V=pwl(time, 0, 0, 1u, 3.3, 2u, 3.3, 3u, 0)",
        description: "Piecewise-linear behavioral voltage waveform over simulation time",
    },
];

/// Return all built-in portable `B`-source presets.
#[must_use]
pub fn behavioral_presets() -> &'static [BehavioralPreset] {
    BUILTIN_PRESETS
}

/// Look up a built-in behavioral preset by its stable identifier.
#[must_use]
pub fn find_behavioral_preset(id: &str) -> Option<&'static BehavioralPreset> {
    BUILTIN_PRESETS.iter().find(|p| p.id == id)
}

/// Join multi-line user `B`-source text into a clean single-line SPICE expression
/// and also provide `+`-continued multi-line formatting when lines are present.
#[must_use]
pub fn format_bsource_spice_continuation(raw: &str) -> String {
    let parts = collect_expr_lines(raw);
    if parts.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 {
            out.push_str("\n+ ");
        }
        out.push_str(part);
    }
    out
}

/// Validate a SPICE `B`-source expression (`V = ...` or `I = ...`) with bounded
/// memory, balanced delimiter checking, security checks, and node/param extraction.
#[must_use]
pub fn validate_bsource_expr(raw: &str) -> BehavioralValidation {
    let mut diagnostics = Vec::new();
    if raw.len() > MAX_BEHAVIORAL_EXPR_BYTES {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: format!("equation exceeds {MAX_BEHAVIORAL_EXPR_BYTES} byte limit"),
        });
        return invalid_result(diagnostics);
    }
    if raw.contains('\0') {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: "equation contains NUL byte".to_owned(),
        });
        return invalid_result(diagnostics);
    }

    let line_count = raw.lines().count();
    if line_count > MAX_BEHAVIORAL_LINES {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: format!("equation exceeds {MAX_BEHAVIORAL_LINES} line limit"),
        });
        return invalid_result(diagnostics);
    }

    let lines = collect_expr_lines(raw);
    if lines.is_empty() {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: "equation cannot be empty (expected `V=...` or `I=...`)".to_owned(),
        });
        return invalid_result(diagnostics);
    }

    let joined = lines.join(" ");
    if let Some(tok) = find_forbidden_token(&joined) {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: format!(
                "unsafe directive or token `{tok}` is not allowed in behavioral equations"
            ),
        });
        return invalid_result(diagnostics);
    }

    let (kind, rhs) = match split_behavioral_lhs(&joined) {
        Some((k, r)) => (Some(k), r),
        None => {
            diagnostics.push(BehavioralDiagnostic {
                severity: BehavioralSeverity::Error,
                message: "equation must start with `V = ...` or `I = ...`".to_owned(),
            });
            return invalid_result(diagnostics);
        }
    };

    if rhs.trim().is_empty() {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: "right-hand side of equation cannot be empty".to_owned(),
        });
        return invalid_result(diagnostics);
    }

    check_balanced_delimiters(rhs, &mut diagnostics);
    check_operator_syntax(rhs, &mut diagnostics);

    let mut nodes = BTreeSet::new();
    let mut params = BTreeSet::new();
    collect_probes_and_params(rhs, &mut nodes, &mut params, &mut diagnostics);

    let has_error = diagnostics
        .iter()
        .any(|d| d.severity == BehavioralSeverity::Error);
    BehavioralValidation {
        valid: !has_error,
        kind,
        normalized_spice: format_bsource_spice_continuation(raw),
        referenced_nodes: nodes.into_iter().collect(),
        referenced_params: params.into_iter().collect(),
        diagnostics,
    }
}

/// Scan a full SPICE deck (outside `.control` blocks and line 1 title) for `B`-source cards
/// (`B...`), joining `+` continuation lines and emitting [`PrepareDiagnostic`] entries on
/// malformed behavioral expressions.
#[must_use]
pub fn validate_deck_behavioral_lines(deck: &str) -> Vec<PrepareDiagnostic> {
    validate_deck_behavioral_inner(deck).unwrap_or_else(|e| {
        vec![PrepareDiagnostic {
            severity: "error".to_owned(),
            line: None,
            message: e.to_string(),
        }]
    })
}

/// Like [`validate_deck_behavioral_lines`], but rejects security-violating tokens in
/// behavioral expressions with `Err(SimError::UnsafeDeck(_))`.
pub fn validate_deck_behavioral_safety_and_lines(
    deck: &str,
) -> Result<Vec<PrepareDiagnostic>, crate::SimError> {
    validate_deck_behavioral_inner(deck)
}

fn validate_deck_behavioral_inner(deck: &str) -> Result<Vec<PrepareDiagnostic>, crate::SimError> {
    let mut diagnostics = Vec::new();
    let mut in_control = false;
    let mut active_b_card: Option<(usize, String)> = None;

    for (idx, raw_line) in deck.lines().enumerate() {
        let line_no = idx + 1;
        // SPICE line 1 is unconditionally the circuit title card.
        if idx == 0 {
            continue;
        }
        let without_comment = strip_inline_semicolon_comment(raw_line);
        let trimmed = without_comment.trim();
        let lower = trimmed.to_ascii_lowercase();

        if lower == ".control" || lower.starts_with(".control ") || lower.starts_with(".control\t")
        {
            flush_b_card(&mut active_b_card, &mut diagnostics)?;
            in_control = true;
            continue;
        }
        if lower == ".endc" || lower.starts_with(".endc ") || lower.starts_with(".endc\t") {
            in_control = false;
            continue;
        }
        if in_control || trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }

        if let Some(cont) = trimmed.strip_prefix('+') {
            if let Some((_, buf)) = active_b_card.as_mut() {
                buf.push(' ');
                buf.push_str(cont.trim());
            }
            continue;
        }

        flush_b_card(&mut active_b_card, &mut diagnostics)?;

        if is_bsource_card(trimmed) {
            active_b_card = Some((line_no, trimmed.to_owned()));
        }
    }

    flush_b_card(&mut active_b_card, &mut diagnostics)?;
    Ok(diagnostics)
}

fn flush_b_card(
    active: &mut Option<(usize, String)>,
    diagnostics: &mut Vec<PrepareDiagnostic>,
) -> Result<(), crate::SimError> {
    let Some((line_no, card)) = active.take() else {
        return Ok(());
    };
    let Some(expr) = extract_bsource_card_expr(&card) else {
        diagnostics.push(PrepareDiagnostic {
            severity: "warning".to_owned(),
            line: Some(line_no),
            message: "behavioral B-source card is missing a `V=` or `I=` equation".to_owned(),
        });
        return Ok(());
    };
    if let Some(tok) = find_forbidden_token(expr) {
        return Err(crate::SimError::UnsafeDeck(format!(
            "unsafe directive or token `{tok}` in B-source equation at line {line_no}"
        )));
    }
    let validation = validate_bsource_expr(expr);
    for diag in validation.diagnostics {
        let severity = match diag.severity {
            BehavioralSeverity::Error => "error",
            BehavioralSeverity::Warning => "warning",
        };
        diagnostics.push(PrepareDiagnostic {
            severity: severity.to_owned(),
            line: Some(line_no),
            message: format!("B-source equation: {}", diag.message),
        });
    }
    Ok(())
}

fn strip_inline_semicolon_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            ';' if !in_single && !in_double => return line.get(..idx).unwrap_or(line),
            _ => {}
        }
    }
    line
}

fn is_bsource_card(trimmed: &str) -> bool {
    let Some(first) = trimmed.chars().next() else {
        return false;
    };
    if !first.eq_ignore_ascii_case(&'b') {
        return false;
    }
    trimmed.split_ascii_whitespace().count() >= 3
}

fn extract_bsource_card_expr(card: &str) -> Option<&str> {
    let bytes = card.as_bytes();
    let mut i = 0usize;
    let mut tokens_seen = 0usize;

    // Skip the instance name (`B1`) and at least two terminal nets (`n1 n2`).
    while let Some(&b) = bytes.get(i) {
        if tokens_seen >= 3 {
            break;
        }
        let _ = b;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let start = i;
        while bytes.get(i).is_some_and(|c| !c.is_ascii_whitespace()) {
            i += 1;
        }
        if i > start {
            tokens_seen += 1;
        }
    }

    while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    let tail = card.get(i..)?.trim();
    if tail.is_empty() {
        return None;
    }

    // Locate `V=` or `I=` anywhere at a token boundary after the terminals (supports >2 pin blocks).
    let mut search_idx = 0usize;
    while search_idx < tail.len() {
        let slice = tail.get(search_idx..)?;
        if starts_with_vi_assign(slice) {
            return Some(slice);
        }
        let next_ws = slice.find(|c: char| c.is_ascii_whitespace())?;
        let after_ws = slice.get(next_ws..)?;
        let non_ws = after_ws.find(|c: char| !c.is_ascii_whitespace())?;
        search_idx += next_ws + non_ws;
    }

    None
}

fn invalid_result(diagnostics: Vec<BehavioralDiagnostic>) -> BehavioralValidation {
    BehavioralValidation {
        valid: false,
        kind: None,
        normalized_spice: String::new(),
        referenced_nodes: Vec::new(),
        referenced_params: Vec::new(),
        diagnostics,
    }
}

fn collect_expr_lines(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let clean = trimmed.strip_prefix('+').map_or(trimmed, str::trim_start);
        if !clean.is_empty() {
            out.push(clean);
        }
    }
    out
}

fn find_forbidden_token(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    for &tok in FORBIDDEN_EXPR_TOKENS {
        if tok == "`" || tok == "$(" {
            if lower.contains(tok) {
                return Some(tok);
            }
            continue;
        }
        if tok.starts_with('.') {
            if contains_spice_directive(&lower, tok) {
                return Some(tok);
            }
            continue;
        }
        // Identifier tokens must match whole words so `pipe_cap` or `mysystem` are not false-flagged.
        for word in lower.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if word == tok {
                return Some(tok);
            }
        }
    }
    None
}

fn contains_spice_directive(lower: &str, directive: &str) -> bool {
    let mut start = 0usize;
    while let Some(rel) = lower.get(start..).and_then(|s| s.find(directive)) {
        let abs = start + rel;
        let before_ok = abs == 0
            || lower
                .get(..abs)
                .and_then(|s| s.chars().next_back())
                .is_some_and(|c| c.is_ascii_whitespace());
        let after = abs + directive.len();
        let after_ok = after >= lower.len()
            || lower
                .get(after..)
                .and_then(|s| s.chars().next())
                .is_some_and(|c| c.is_ascii_whitespace());
        if before_ok && after_ok {
            return true;
        }
        start = after;
    }
    false
}

fn starts_with_vi_assign(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.eq_ignore_ascii_case(&'v') && !first.eq_ignore_ascii_case(&'i') {
        return false;
    }
    let rest = chars.as_str().trim_start();
    rest.starts_with('=')
}

fn split_behavioral_lhs(s: &str) -> Option<(BehavioralKind, &str)> {
    let trimmed = s.trim_start();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    let kind = if first.eq_ignore_ascii_case(&'v') {
        BehavioralKind::Voltage
    } else if first.eq_ignore_ascii_case(&'i') {
        BehavioralKind::Current
    } else {
        return None;
    };
    let rest = chars.as_str().trim_start();
    let rhs = rest.strip_prefix('=')?;
    Some((kind, rhs.trim()))
}

fn check_balanced_delimiters(rhs: &str, diagnostics: &mut Vec<BehavioralDiagnostic>) {
    let mut stack: Vec<char> = Vec::new();
    for ch in rhs.chars() {
        match ch {
            '(' | '{' => stack.push(ch),
            ')' | '}' => {
                let (expected, msg) = if ch == ')' {
                    ('(', "unmatched closing `)` in equation")
                } else {
                    ('{', "unmatched closing `}` in parameter brace")
                };
                if stack.pop() != Some(expected) {
                    diagnostics.push(BehavioralDiagnostic {
                        severity: BehavioralSeverity::Error,
                        message: msg.to_owned(),
                    });
                    return;
                }
            }
            _ => {}
        }
    }
    if let Some(unclosed) = stack.last() {
        let msg = if *unclosed == '{' {
            "unclosed `{` in parameter reference"
        } else {
            "unclosed `(` in equation"
        };
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: msg.to_owned(),
        });
    }
}

fn check_operator_syntax(rhs: &str, diagnostics: &mut Vec<BehavioralDiagnostic>) {
    let mut trimmed = rhs.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        trimmed = trimmed.get(1..trimmed.len() - 1).unwrap_or(trimmed).trim();
    }
    if let Some(last) = trimmed.chars().last()
        && matches!(last, '+' | '-' | '*' | '/' | '^' | ',' | '?' | ':')
    {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: format!("equation ends with dangling operator `{last}`"),
        });
    }
    if let Some(first) = trimmed.chars().next()
        && matches!(first, '*' | '/' | '^' | ',')
    {
        diagnostics.push(BehavioralDiagnostic {
            severity: BehavioralSeverity::Error,
            message: format!("equation starts with unexpected operator `{first}`"),
        });
    }
}

fn collect_probes_and_params(
    rhs: &str,
    nodes: &mut BTreeSet<String>,
    params: &mut BTreeSet<String>,
    diagnostics: &mut Vec<BehavioralDiagnostic>,
) {
    let bytes = rhs.as_bytes();
    let mut i = 0usize;

    while let Some(&b) = bytes.get(i) {
        if b == b'{' {
            let after_brace = rhs.get(i + 1..).unwrap_or("");
            if let Some(end) = find_matching_brace(after_brace) {
                let inner = after_brace.get(..end).unwrap_or("").trim();
                if inner.is_empty() {
                    diagnostics.push(BehavioralDiagnostic {
                        severity: BehavioralSeverity::Error,
                        message: "empty `{}` parameter expression".to_owned(),
                    });
                } else {
                    collect_probes_and_params(inner, nodes, params, diagnostics);
                    collect_param_idents_outside_probes(inner, params);
                }
                i += end + 2;
                continue;
            }
            i += 1;
            continue;
        }

        // Match `V(...)` or `I(...)` probes at identifier boundaries.
        let is_boundary = i == 0
            || bytes
                .get(i - 1)
                .is_none_or(|&prev| !(prev.is_ascii_alphanumeric() || prev == b'_'));
        if is_boundary && matches!(b, b'v' | b'V' | b'i' | b'I') {
            let after_letter = rhs.get(i + 1..).unwrap_or("").trim_start();
            if let Some(after_paren) = after_letter.strip_prefix('(')
                && let Some(close) = find_matching_paren(after_paren)
            {
                let args = after_paren.get(..close).unwrap_or("").trim();
                let kind_ch = char::from(b).to_ascii_uppercase();
                if args.is_empty() {
                    diagnostics.push(BehavioralDiagnostic {
                        severity: BehavioralSeverity::Error,
                        message: format!("empty {kind_ch}() node/branch probe"),
                    });
                } else if matches!(b, b'v' | b'V') {
                    let parts: Vec<&str> = args.split(',').map(str::trim).collect();
                    if parts.len() > 2 || parts.iter().any(|p| p.is_empty()) {
                        diagnostics.push(BehavioralDiagnostic {
                            severity: BehavioralSeverity::Error,
                            message: format!("invalid V({args}) node probe syntax"),
                        });
                    } else {
                        for node in parts {
                            nodes.insert(node.to_owned());
                        }
                    }
                } else if args.contains(',') {
                    diagnostics.push(BehavioralDiagnostic {
                        severity: BehavioralSeverity::Error,
                        message: format!("I({args}) branch probe expects a single source name"),
                    });
                }
                let consumed = (rhs.len() - after_paren.len()) - i + close + 1;
                i += consumed;
                continue;
            }
        }

        let ch_len = rhs
            .get(i..)
            .and_then(|s| s.chars().next())
            .map_or(1, char::len_utf8);
        i += ch_len;
    }
}

fn collect_param_idents_outside_probes(expr: &str, params: &mut BTreeSet<String>) {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while bytes
                .get(i)
                .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'_')
            {
                i += 1;
            }
            let ident = expr.get(start..i).unwrap_or("");
            let is_probe = (ident.eq_ignore_ascii_case("v") || ident.eq_ignore_ascii_case("i"))
                && expr
                    .get(i..)
                    .is_some_and(|s| s.trim_start().starts_with('('));
            if is_probe {
                let after = expr.get(i..).unwrap_or("").trim_start();
                if let Some(after_paren) = after.strip_prefix('(')
                    && let Some(close) = find_matching_paren(after_paren)
                {
                    i = (expr.len() - after_paren.len()) + close + 1;
                    continue;
                }
            }
            let lower = ident.to_ascii_lowercase();
            let preceded_by_dot = start > 0 && bytes.get(start - 1) == Some(&b'.');
            if !preceded_by_dot && !SPICE_MATH_BUILTINS.contains(&lower.as_str()) {
                params.insert(ident.to_owned());
            }
            continue;
        }
        // Skip numeric literals including engineering suffixes like `1e6`, `10k`, `1.5u`.
        if b.is_ascii_digit() {
            i += 1;
            while bytes
                .get(i)
                .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'.')
            {
                i += 1;
            }
            continue;
        }
        let ch_len = expr
            .get(i..)
            .and_then(|s| s.chars().next())
            .map_or(1, char::len_utf8);
        i += ch_len;
    }
}

fn find_matching_brace(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

/// Format a summary string of referenced nodes and parameters for UI tooltips/badges.
#[must_use]
pub fn format_behavioral_summary(validation: &BehavioralValidation) -> String {
    let mut out = String::new();
    match validation.kind {
        Some(BehavioralKind::Voltage) => out.push_str("Voltage source"),
        Some(BehavioralKind::Current) => out.push_str("Current source"),
        None => out.push_str("Invalid behavioral equation"),
    }
    if !validation.referenced_nodes.is_empty() {
        let _ = write!(out, " · nodes: {}", validation.referenced_nodes.join(", "));
    }
    if !validation.referenced_params.is_empty() {
        let _ = write!(
            out,
            " · params: {}",
            validation.referenced_params.join(", ")
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_multiline_bsource_and_extracts_nodes_and_params() {
        let expr = "* nonlinear gain\nV = {gain} * tanh(\n+ (V(inp, inm) - {voff}) / 0.25\n+ )";
        let res = validate_bsource_expr(expr);
        assert!(res.valid, "unexpected diagnostics: {:?}", res.diagnostics);
        assert_eq!(res.kind, Some(BehavioralKind::Voltage));
        assert_eq!(res.referenced_nodes, vec!["inm", "inp"]);
        assert_eq!(res.referenced_params, vec!["gain", "voff"]);
        assert_eq!(
            res.normalized_spice,
            "V = {gain} * tanh(\n+ (V(inp, inm) - {voff}) / 0.25\n+ )"
        );
    }

    #[test]
    fn rejects_unbalanced_parens_missing_lhs_empty_probe_and_shell_escapes() {
        let missing_lhs = validate_bsource_expr("tanh(V(in))");
        assert!(!missing_lhs.valid);

        let unbalanced = validate_bsource_expr("V = 2 * (V(in) + 1");
        assert!(!unbalanced.valid);

        let empty_probe = validate_bsource_expr("V = V() + 1");
        assert!(!empty_probe.valid);

        let unsafe_expr = validate_bsource_expr("V = 1\n.control\nshell rm -rf /\n.endc");
        assert!(!unsafe_expr.valid);
    }

    #[test]
    fn validates_presets_and_deck_b_cards_with_continuations() {
        for preset in behavioral_presets() {
            let res = validate_bsource_expr(preset.func);
            assert!(
                res.valid,
                "preset {} failed validation: {:?}",
                preset.id, res.diagnostics
            );
        }

        let good_deck = "* test\nB1 out 0 V = 1.65 + 1.65 * tanh(\n+ 5 * V(in, ref))\n.op\n.end\n";
        assert!(validate_deck_behavioral_lines(good_deck).is_empty());

        let bad_deck = "* test\nB1 out 0 V = (V(in) + 1\n.op\n.end\n";
        let diags = validate_deck_behavioral_lines(bad_deck);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, "error");
        assert_eq!(diags[0].line, Some(2));
    }

    #[test]
    fn handles_titles_hierarchical_nodes_comments_braced_exprs_and_invalid_probes() {
        // Line 1 title starting with B must not be flagged as a B-source card.
        let titled = "Bandgap Reference Circuit\nB1 out 0 V = V(x1.end) + V(pll.control_v) ; gain stage\n.op\n.end\n";
        assert!(validate_deck_behavioral_lines(titled).is_empty());

        let braced = validate_bsource_expr("V = '{gain} * tanh(5 * V(in))'");
        assert!(braced.valid, "diagnostics: {:?}", braced.diagnostics);
        assert_eq!(braced.referenced_nodes, vec!["in"]);
        assert_eq!(braced.referenced_params, vec!["gain"]);

        let bad_comma = validate_bsource_expr("V = V(a, )");
        assert!(!bad_comma.valid);
    }
}
