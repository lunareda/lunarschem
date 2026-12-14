// SPDX-License-Identifier: GPL-3.0-or-later
//! Converting vendor model syntax to what ngspice reads.
//!
//! Conversions happen once, at import, so the model file itself becomes plain
//! ngspice. (ngspice's own compatibility modes apply to a whole run and would
//! clash with PDK models, so they are not used.) Each rewrite is one of:
//!
//! - [`ChangeKind::Exact`]: the converted line computes the same values, checked
//!   on test circuits (for example `IF(c,a,b)` to `((c) ? (a) : (b))`). Applied
//!   without asking.
//! - [`ChangeKind::Approximate`]: behaviour changes slightly (a hard switch for a
//!   smooth one, a dropped `.options` line). Applied only with the user's okay.
//! - Refused: no faithful rewrite exists; the line is named and the file is not
//!   imported.
//!
//! The original text is never changed; [`apply_conversions`] returns a new text.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::expr::{called_functions, rewrite_calls};
use super::inspect::parse_params;
use super::lines::{LineEdit, LogicalLine, SplitFile, rewrite_logical, split_logical, words};
use super::{Dialect, Issue, ModelError, Severity};

/// Whether a conversion keeps behaviour exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Exact,
    Approximate,
}

/// One rewrite of one logical line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub line: usize,
    pub kind: ChangeKind,
    pub code: String,
    pub message: String,
    /// True when ngspice cannot use the line unconverted, so declining an
    /// approximate change makes the whole file unusable.
    pub required: bool,
}

/// Every rewrite and refusal for a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionPlan {
    pub changes: Vec<Change>,
    pub refused: Vec<Issue>,
}

impl ConversionPlan {
    /// The plan as inspection issues.
    #[must_use]
    pub fn issues(&self) -> Vec<Issue> {
        let mut out: Vec<Issue> = self
            .changes
            .iter()
            .map(|c| {
                let severity = match c.kind {
                    ChangeKind::Exact => Severity::Convert,
                    ChangeKind::Approximate => Severity::Approximate,
                };
                Issue::new(c.line, severity, &c.code, c.message.clone())
            })
            .collect();
        out.extend(self.refused.iter().cloned());
        out
    }

    /// True when at least one approximate change waits for the user's okay.
    #[must_use]
    pub fn needs_approval(&self) -> bool {
        self.changes
            .iter()
            .any(|c| c.kind == ChangeKind::Approximate)
    }
}

/// The converted file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Converted {
    pub text: String,
    pub applied: Vec<Change>,
    /// Approximate changes left out because they were not approved.
    pub skipped: Vec<Change>,
}

/// Functions ngspice evaluates in B sources and parameters.
const NGSPICE_FUNCTIONS: &[&str] = &[
    "abs", "acos", "acosh", "asin", "asinh", "atan", "atanh", "cos", "cosh", "exp", "ln", "log",
    "log10", "sin", "sinh", "sqrt", "tan", "tanh", "u", "u2", "uramp", "sgn", "pow", "pwr", "min",
    "max", "floor", "ceil", "nint", "ddt", "pwl", "v", "i", "agauss", "gauss", "aunif", "unif",
    "limit", "if", // Source shapes and card words that are written like calls.
    "pulse", "sin", "exp", "sffm", "am", "trnoise", "trrandom", "dc", "ac", "poly", "distof1",
    "distof2",
];

/// Model parameters that only document a part (ratings, maker) and that ngspice
/// would reject when their value is text.
fn is_text_value(v: &str) -> bool {
    let t = v.trim().trim_matches(['"', '\'']);
    !t.is_empty()
        && t.parse::<f64>().is_err()
        && !t.starts_with('{')
        && !super::lines::words(t).iter().any(|w| w.contains('('))
        && !looks_like_spice_number(t)
}

fn looks_like_spice_number(t: &str) -> bool {
    let lower = t.to_ascii_lowercase();
    let digits_end = lower
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e')))
        .unwrap_or(lower.len());
    if digits_end == 0 {
        return false;
    }
    let (num, suffix) = lower.split_at(digits_end);
    num.parse::<f64>().is_ok()
        && ["", "f", "p", "n", "u", "m", "k", "meg", "g", "t", "mil"]
            .iter()
            .any(|s| suffix.starts_with(s) && suffix.chars().all(|c| c.is_ascii_alphabetic()))
}

/// What one line turned into.
struct LineResult {
    text: Option<String>,
    changes: Vec<Change>,
    refused: Vec<Issue>,
}

struct Context<'a> {
    dialect: Dialect,
    models: BTreeMap<String, (String, Vec<(String, String)>)>,
    user_functions: Vec<String>,
    /// Lines of devices placed outside any subcircuit: an example circuit.
    top_level_devices: std::collections::BTreeSet<usize>,
    allow_approximate: &'a dyn Fn(&str) -> bool,
}

/// Work out every conversion the file needs, without changing it.
#[must_use]
pub fn plan_conversions(split: &SplitFile, dialect: Dialect) -> ConversionPlan {
    let allow_all = |_: &str| true;
    let ctx = context(split, dialect, &allow_all);
    let mut plan = ConversionPlan::default();
    for line in &split.lines {
        let r = convert_line(line, &ctx);
        plan.changes.extend(r.changes);
        plan.refused.extend(r.refused);
    }
    plan
}

/// Convert `text`. Exact changes are always applied; approximate ones only when
/// their code is in `approved` (or `approve_all`).
///
/// # Errors
/// [`ModelError::Refused`] when a line has no faithful rewrite, or when a change the
/// file needs to run at all was not approved.
pub fn apply_conversions(
    text: &str,
    approved: &[String],
    approve_all: bool,
) -> Result<Converted, ModelError> {
    let split = split_logical(text);
    let dialect = super::inspect::inspect_model_text("", text)
        .map(|s| s.dialect)
        .unwrap_or(Dialect::Portable);
    let full = plan_conversions(&split, dialect);
    if let Some(r) = full.refused.first() {
        return Err(ModelError::Refused(format!(
            "line {}: {}",
            r.line, r.message
        )));
    }
    let allow = |code: &str| approve_all || approved.iter().any(|a| a == code);
    let ctx = context(&split, dialect, &allow);
    let mut applied = Vec::new();
    let mut refused: Option<Issue> = None;
    let out = rewrite_logical(text, |line| {
        let r = convert_line(line, &ctx);
        if refused.is_none() {
            refused = r.refused.into_iter().next();
        }
        if r.changes.is_empty() {
            return LineEdit::Keep;
        }
        applied.extend(r.changes);
        match r.text {
            Some(t) => LineEdit::Replace(t),
            None => LineEdit::Remove,
        }
    });
    if let Some(r0) = refused {
        return Err(ModelError::Refused(format!(
            "line {}: {}",
            r0.line, r0.message
        )));
    }
    let skipped: Vec<Change> = full
        .changes
        .into_iter()
        .filter(|c| !applied.iter().any(|a| a.line == c.line && a.code == c.code))
        .collect();
    if let Some(blocking) = skipped.iter().find(|c| c.required) {
        return Err(ModelError::Refused(format!(
            "line {}: {} (this change needs your okay; without it ngspice cannot use the model)",
            blocking.line, blocking.message
        )));
    }
    Ok(Converted {
        text: out,
        applied,
        skipped,
    })
}

fn context<'a>(
    split: &SplitFile,
    dialect: Dialect,
    allow: &'a dyn Fn(&str) -> bool,
) -> Context<'a> {
    let mut models = BTreeMap::new();
    let mut user_functions = Vec::new();
    let mut top_level_devices = std::collections::BTreeSet::new();
    let mut depth = 0usize;
    for line in &split.lines {
        let ws = words(&line.text);
        let first = ws
            .first()
            .map(|w| w.to_ascii_lowercase())
            .unwrap_or_default();
        if first == ".subckt" {
            depth += 1;
        } else if first == ".ends" {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && first.starts_with(|c: char| c.is_ascii_alphabetic()) {
            top_level_devices.insert(line.line);
        }
        if first == ".model" {
            if let (Some(name), Some(rest)) = (ws.get(1), line.text.get(6..)) {
                let tail = rest
                    .trim_start()
                    .get(name.len()..)
                    .unwrap_or("")
                    .trim_start();
                let type_end = tail
                    .find(|c: char| c == '(' || c.is_whitespace())
                    .unwrap_or(tail.len());
                let ty = tail.get(..type_end).unwrap_or("").to_owned();
                let params = parse_params(tail.get(type_end..).unwrap_or(""));
                models.insert(name.to_ascii_lowercase(), (ty, params));
            }
        } else if first == ".func" {
            if let Some(name) = ws.get(1) {
                let n = name.split('(').next().unwrap_or(name).to_ascii_lowercase();
                user_functions.push(n);
            }
        }
    }
    Context {
        dialect,
        models,
        user_functions,
        top_level_devices,
        allow_approximate: allow,
    }
}

fn change(
    line: &LogicalLine,
    kind: ChangeKind,
    code: &str,
    message: &str,
    required: bool,
) -> Change {
    Change {
        line: line.line,
        kind,
        code: code.to_owned(),
        message: message.to_owned(),
        required,
    }
}

fn convert_line(line: &LogicalLine, ctx: &Context<'_>) -> LineResult {
    let mut res = LineResult {
        text: Some(line.text.clone()),
        changes: Vec::new(),
        refused: Vec::new(),
    };
    let lower = line.text.to_ascii_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("").to_owned();

    // Cards that do not belong in a model file.
    let removal: Option<(ChangeKind, &str, &str)> = match first.as_str() {
        _ if ctx.top_level_devices.contains(&line.line) => Some((
            ChangeKind::Exact,
            "example_circuit",
            "device outside any subcircuit removed; it belongs to an example circuit, and only the models are imported",
        )),
        ".end" => Some((
            ChangeKind::Exact,
            "end_card",
            "`.end` removed; a model file is included in another deck",
        )),
        ".prot" | ".protect" | ".unprot" | ".unprotect" => Some((
            ChangeKind::Exact,
            "protect_marker",
            "listing-protection marker removed; the text inside is plain",
        )),
        ".save" | ".probe" | ".print" | ".plot" | ".four" | ".width" | ".backanno" => Some((
            ChangeKind::Exact,
            "output_card",
            "output request removed; it does not change the model",
        )),
        ".tran" | ".ac" | ".dc" | ".op" | ".noise" | ".tf" | ".pz" | ".sens" | ".disto"
        | ".meas" | ".measure" | ".step" => Some((
            ChangeKind::Exact,
            "analysis_card",
            "analysis removed; your own simulation sets the analyses",
        )),
        ".option" | ".options" | ".opt" => Some((
            ChangeKind::Approximate,
            "options_card",
            "`.options` removed; it would change solver settings for your whole simulation",
        )),
        ".temp" => Some((
            ChangeKind::Approximate,
            "temp_card",
            "`.temp` removed; your own simulation sets the temperature",
        )),
        _ => None,
    };
    if let Some((kind, code, msg)) = removal {
        if kind == ChangeKind::Exact || (ctx.allow_approximate)(code) {
            res.text = None;
            res.changes.push(change(line, kind, code, msg, false));
        }
        return res;
    }

    if first == ".model" {
        convert_model_card(line, ctx, &mut res);
        return res;
    }

    // Controlled sources with frequency-domain forms have no ngspice equivalent.
    if matches!(first.chars().next(), Some('e' | 'g')) {
        for word in ["laplace", "freq", "chebyshev"] {
            if words(&lower)
                .iter()
                .any(|w| w == word || w.starts_with(&format!("{word}=")))
            {
                res.refused.push(Issue::new(
                    line.line,
                    Severity::Refused,
                    "frequency_domain_source",
                    format!(
                        "`{}` source has no ngspice equivalent",
                        word.to_ascii_uppercase()
                    ),
                ));
                return res;
            }
        }
    }

    let mut text = line.text.clone();
    rewrite_functions(line, ctx, &mut text, &mut res);
    rewrite_logical_operators(line, &first, &mut text, &mut res);
    if text != line.text {
        res.text = Some(text.clone());
    }
    check_unknown_functions(line, ctx, &text, &first, &mut res);
    res
}

fn rewrite_functions(
    line: &LogicalLine,
    ctx: &Context<'_>,
    text: &mut String,
    res: &mut LineResult,
) {
    let mut apply = |names: &[&str],
                     kind: ChangeKind,
                     code: &str,
                     msg: &str,
                     required: bool,
                     f: &dyn Fn(&[String]) -> Option<String>| {
        if kind == ChangeKind::Approximate && !(ctx.allow_approximate)(code) {
            // Still listed in the plan by the allow-all pass; nothing to do here.
            return;
        }
        if let Some(new) = rewrite_calls(text, names, |c| f(&c.args)) {
            *text = new;
            res.changes.push(change(line, kind, code, msg, required));
        }
    };
    apply(
        &["if"],
        ChangeKind::Exact,
        "if_function",
        "IF(c, a, b) rewritten as (c ? a : b)",
        true,
        &|a| {
            let [c, x, y] = a else { return None };
            Some(format!("(({c}) ? ({x}) : ({y}))"))
        },
    );
    apply(
        &["limit"],
        ChangeKind::Exact,
        "limit_function",
        "LIMIT(x, lo, hi) rewritten with min and max (ngspice's own limit returns 0)",
        true,
        &|a| {
            let [x, lo, hi] = a else { return None };
            Some(format!(
                "min(max(({x}), min(({lo}), ({hi}))), max(({lo}), ({hi})))"
            ))
        },
    );
    apply(
        &["pwrs"],
        ChangeKind::Exact,
        "pwrs_function",
        "PWRS(x, y) rewritten as sgn(x)*pow(abs(x), y)",
        true,
        &|a| {
            let [x, y] = a else { return None };
            Some(format!("(sgn({x})*pow(abs({x}), ({y})))"))
        },
    );
    match ctx.dialect {
        Dialect::VendorMacro => apply(
            &["pwr"],
            ChangeKind::Exact,
            "pwr_function",
            "PWR(x, y) rewritten as pow(abs(x), y); ngspice's pwr keeps the sign of x",
            true,
            &|a| {
                let [x, y] = a else { return None };
                Some(format!("pow(abs({x}), ({y}))"))
            },
        ),
        Dialect::Mixed => apply(
            &["pwr"],
            ChangeKind::Approximate,
            "pwr_function_mixed",
            "PWR(x, y) read as |x|^y as in vendor files; this file mixes dialects",
            false,
            &|a| {
                let [x, y] = a else { return None };
                Some(format!("pow(abs({x}), ({y}))"))
            },
        ),
        Dialect::Ngspice | Dialect::Portable => {}
    }
    apply(
        &["table"],
        ChangeKind::Exact,
        "table_function",
        "TABLE(x, pairs) rewritten as pwl with x held inside the table's ends",
        true,
        &|a| {
            let (x, pairs) = a.split_first()?;
            if pairs.len() < 2 || pairs.len() % 2 != 0 {
                return None;
            }
            let x_first = pairs.first()?;
            let x_last = pairs.get(pairs.len() - 2)?;
            Some(format!(
                "pwl(min(max(({x}), ({x_first})), ({x_last})), {})",
                pairs.join(", ")
            ))
        },
    );
    apply(
        &["int", "trunc"],
        ChangeKind::Exact,
        "int_function",
        "INT(x) rewritten as sgn(x)*floor(abs(x))",
        true,
        &|a| {
            let [x] = a else { return None };
            Some(format!("(sgn({x})*floor(abs({x})))"))
        },
    );
    apply(
        &["fabs"],
        ChangeKind::Exact,
        "fabs_function",
        "FABS(x) rewritten as abs(x)",
        true,
        &|a| {
            let [x] = a else { return None };
            Some(format!("abs({x})"))
        },
    );
    apply(
        &["db"],
        ChangeKind::Exact,
        "db_function",
        "DB(x) rewritten as 20*log10(abs(x))",
        true,
        &|a| {
            let [x] = a else { return None };
            Some(format!("(20*log10(abs({x})))"))
        },
    );
    apply(
        &["atan2"],
        ChangeKind::Exact,
        "atan2_function",
        "ATAN2(y, x) rewritten with atan and the quadrant",
        true,
        &|a| {
            let [y, x] = a else { return None };
            Some(format!(
                "(({x}) > 0 ? atan(({y})/({x})) : (({x}) < 0 ? (atan(({y})/({x})) + (({y}) >= 0 ? pi : -pi)) : (({y}) > 0 ? pi/2 : (({y}) < 0 ? -pi/2 : 0))))"
            ))
        },
    );
    apply(
        &["stp"],
        ChangeKind::Approximate,
        "stp_function",
        "STP(x) rewritten as (x > 0 ? 1 : 0); results may differ at exactly x = 0",
        true,
        &|a| {
            let [x] = a else { return None };
            Some(format!("(({x}) > 0 ? 1 : 0)"))
        },
    );
    apply(
        &["round"],
        ChangeKind::Approximate,
        "round_function",
        "ROUND(x) rewritten as nint(x); halves may round the other way",
        true,
        &|a| {
            let [x] = a else { return None };
            Some(format!("nint({x})"))
        },
    );
}

/// Some dialects write logical OR and AND as single `|` and `&`; ngspice reads
/// only `||` and `&&`. Rewritten in expressions only.
fn rewrite_logical_operators(
    line: &LogicalLine,
    first: &str,
    text: &mut String,
    res: &mut LineResult,
) {
    let expression_line = text.contains('{')
        || first.starts_with(['b', 'e', 'g'])
        || first == ".param"
        || first == ".func";
    if !expression_line || !(text.contains('|') || text.contains('&')) {
        return;
    }
    let mut out = String::with_capacity(text.len() + 4);
    let mut changed = false;
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).and_then(|p| chars.get(p));
        let next = chars.get(i + 1);
        if (*c == '|' || *c == '&') && prev != Some(c) && next != Some(c) {
            out.push(*c);
            out.push(*c);
            changed = true;
        } else {
            out.push(*c);
        }
    }
    if changed {
        *text = out;
        res.changes.push(change(
            line,
            ChangeKind::Exact,
            "logical_operator",
            "single `|` and `&` rewritten as `||` and `&&`",
            true,
        ));
    }
}

fn check_unknown_functions(
    line: &LogicalLine,
    ctx: &Context<'_>,
    text: &str,
    first: &str,
    res: &mut LineResult,
) {
    // Subcircuit and model names on `.subckt`, `X` and `.lib` lines are not calls.
    // XSPICE `A` devices list ports and a model name, no expressions.
    if first.starts_with('a') {
        return;
    }
    let gate_source = first.starts_with(['e', 'g']);
    if first.starts_with(".subckt")
        || first.starts_with(".lib")
        || first.starts_with(".include")
        || first.starts_with(".inc")
    {
        return;
    }
    let mut scan = text.to_owned();
    if first.starts_with('x') {
        // `X1 a b name params: k={...}`: only the parameter values are expressions.
        let lower = text.to_ascii_lowercase();
        scan = match lower.find("params:").or_else(|| lower.find('=')) {
            Some(p) => text.get(p..).unwrap_or("").to_owned(),
            None => String::new(),
        };
    }
    for f in called_functions(&scan) {
        let known = NGSPICE_FUNCTIONS.contains(&f.as_str())
            || ctx.user_functions.contains(&f)
            || (gate_source && ["and", "nand", "or", "nor"].contains(&f.as_str()));
        if !known {
            res.refused.push(Issue::new(
                line.line,
                Severity::Refused,
                "unknown_function",
                format!("function `{f}` has no ngspice equivalent"),
            ));
        }
    }
}

fn convert_model_card(line: &LogicalLine, ctx: &Context<'_>, res: &mut LineResult) {
    let ws = words(&line.text);
    let Some(name) = ws.get(1).cloned() else {
        return;
    };
    let rest = line
        .text
        .get(6..)
        .unwrap_or("")
        .trim_start()
        .get(name.len()..)
        .unwrap_or("")
        .trim_start();
    let type_end = rest
        .find(|c: char| c == '(' || c.is_whitespace())
        .unwrap_or(rest.len());
    let mut ty = rest.get(..type_end).unwrap_or("").to_owned();
    let mut params = parse_params(rest.get(type_end..).unwrap_or(""));
    let mut changed = false;

    // `.model NEW AKO:BASE TYPE(overrides)`: copy BASE and apply overrides.
    if let Some(base) = ty
        .to_ascii_lowercase()
        .strip_prefix("ako:")
        .map(str::to_owned)
    {
        let Some((base_ty, base_params)) = ctx.models.get(&base) else {
            res.refused.push(Issue::new(
                line.line,
                Severity::Refused,
                "ako_missing_base",
                format!("AKO model `{name}` copies `{base}`, which this file does not define"),
            ));
            return;
        };
        let after = rest.get(type_end..).unwrap_or("").trim_start();
        let t_end = after
            .find(|c: char| c == '(' || c.is_whitespace())
            .unwrap_or(after.len());
        let explicit_ty = after.get(..t_end).unwrap_or("").trim();
        ty = if explicit_ty.is_empty() {
            base_ty.clone()
        } else {
            explicit_ty.to_owned()
        };
        let overrides = parse_params(after.get(t_end..).unwrap_or(""));
        let mut merged = base_params.clone();
        for (k, v) in overrides {
            match merged
                .iter_mut()
                .find(|(mk, _)| mk.eq_ignore_ascii_case(&k))
            {
                Some(slot) => slot.1 = v,
                None => merged.push((k, v)),
            }
        }
        params = merged;
        changed = true;
        res.changes.push(change(
            line,
            ChangeKind::Exact,
            "ako_model",
            "AKO model written out in full from the model it copies",
            true,
        ));
    }

    let before = params.len();
    params.retain(|(_, v)| !is_text_value(v));
    if params.len() != before {
        changed = true;
        res.changes.push(change(
            line,
            ChangeKind::Exact,
            "text_parameter",
            "text-valued documentation parameters (maker, part type) removed; ngspice rejects them",
            true,
        ));
    }

    let upper = ty.to_ascii_uppercase();
    if upper == "VSWITCH" || upper == "ISWITCH" {
        let code = "smooth_switch";
        if (ctx.allow_approximate)(code) {
            let get = |k: &str, d: f64| {
                params
                    .iter()
                    .find(|(pk, _)| pk.eq_ignore_ascii_case(k))
                    .and_then(|(_, v)| super::testbench::parse_spice_number(v))
                    .unwrap_or(d)
            };
            let (on_key, off_key, t_key, h_key, new_ty) = if upper == "VSWITCH" {
                ("von", "voff", "vt", "vh", "SW")
            } else {
                ("ion", "ioff", "it", "ih", "CSW")
            };
            let (on, off) = (get(on_key, 1.0), get(off_key, 0.0));
            let ron = get("ron", 1.0);
            let roff = get("roff", 1e6);
            params = vec![
                (t_key.to_owned(), format!("{}", (on + off) / 2.0)),
                (h_key.to_owned(), format!("{}", (on - off).abs() / 2.0)),
                ("ron".to_owned(), format!("{ron}")),
                ("roff".to_owned(), format!("{roff}")),
            ];
            ty = new_ty.to_owned();
            changed = true;
            res.changes.push(change(line, ChangeKind::Approximate, code, "smooth switch model replaced by ngspice's hysteresis switch with the same on and off points; the transition is sharper", true));
        }
    }

    if changed {
        let body: Vec<String> = params.iter().map(|(k, v)| format!("{k}={v}")).collect();
        res.text = Some(format!(".model {name} {ty}({})", body.join(" ")));
    }
}

#[cfg(test)]
#[path = "convert_tests.rs"]
mod tests;
