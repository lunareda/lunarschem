// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading what a SPICE model file holds, without running anything.
//!
//! [`inspect_model_text`] lists every `.model` and `.subckt`, their pins and
//! parameters, guesses what kind of part each one is, reads pin descriptions from
//! the comment block above a `.subckt`, and guesses the dialect the file was written
//! for. Safety refusals ([`super::safety`]) and conversions ([`super::convert`]) are
//! reported alongside.

use serde::{Deserialize, Serialize};

use super::lines::{CommentLine, SplitFile, split_logical, words};
use super::pins::{PinRole, describe_pins};
use super::safety::scan_safety;
use super::{
    Dialect, Issue, MAX_MODEL_FILE_BYTES, MAX_MODEL_PARAMS, MAX_MODELS_PER_FILE, ModelError,
};

/// Whether an entry is a primitive `.model` card or a `.subckt` macro model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Model,
    Subckt,
}

/// What a model most likely is, which picks its symbol and its test circuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Diode,
    Npn,
    Pnp,
    Nmos,
    Pmos,
    Njf,
    Pjf,
    Switch,
    OpAmp,
    Comparator,
    Regulator,
    Reference,
    Other,
}

impl PartKind {
    /// The built-in symbol a primitive of this kind uses, when there is one.
    #[must_use]
    pub const fn builtin_symbol(self) -> Option<&'static str> {
        match self {
            Self::Diode => Some("devices/diode.sym"),
            Self::Npn => Some("devices/npn.sym"),
            Self::Pnp => Some("devices/pnp.sym"),
            Self::Nmos => Some("devices/nmos.sym"),
            Self::Pmos => Some("devices/pmos.sym"),
            Self::Njf => Some("devices/njfet.sym"),
            Self::Pjf => Some("devices/pjfet.sym"),
            Self::Switch => Some("devices/vswitch.sym"),
            _ => None,
        }
    }
}

/// One pin of a `.subckt`, with what the file's comments say about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinInfo {
    pub name: String,
    /// Description from the comment block above the `.subckt`, if the file has one.
    pub description: Option<String>,
    /// The role the name or description suggests (input, supply, output...).
    pub role: PinRole,
}

/// One `.model` or `.subckt` found in a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelEntry {
    pub name: String,
    pub kind: EntryKind,
    /// The SPICE device type of a `.model` (`D`, `NPN`, `NMOS`...), upper-case.
    pub device_type: Option<String>,
    pub part_kind: PartKind,
    pub pins: Vec<PinInfo>,
    /// `name=value` parameters of the card (`.model` parameters or `.subckt` `params:`).
    pub params: Vec<(String, String)>,
    /// 1-based line where the entry starts.
    pub line: usize,
    /// 1-based line where a `.subckt` ends (its `.ends`).
    pub end_line: Option<usize>,
    /// Subcircuits and models this entry uses that the file does not define.
    pub missing: Vec<String>,
}

/// Everything [`inspect_model_text`] learns about one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSummary {
    pub file_name: String,
    pub bytes: usize,
    pub sha256: String,
    pub entries: Vec<ModelEntry>,
    pub dialect: Dialect,
    /// Lines that point to the dialect guess.
    pub dialect_evidence: Vec<String>,
    /// True when the model body is encrypted and so unusable in ngspice.
    pub encrypted: bool,
    pub issues: Vec<Issue>,
}

impl ModelSummary {
    /// True when nothing in the file was refused (conversions may still be needed).
    #[must_use]
    pub fn is_safe(&self) -> bool {
        !self.encrypted
            && !self
                .issues
                .iter()
                .any(|i| i.severity == super::Severity::Refused)
    }
}

/// Read a model file's text and summarize it. Never runs or loads anything.
///
/// # Errors
/// [`ModelError::TooLarge`] past [`MAX_MODEL_FILE_BYTES`], [`ModelError::NotText`] for a
/// NUL byte, and [`ModelError::Empty`] when the file has no model at all.
pub fn inspect_model_text(file_name: &str, text: &str) -> Result<ModelSummary, ModelError> {
    if text.len() > MAX_MODEL_FILE_BYTES {
        return Err(ModelError::TooLarge {
            what: "model file",
            limit: MAX_MODEL_FILE_BYTES,
        });
    }
    if text.contains('\0') {
        return Err(ModelError::NotText(file_name.to_owned()));
    }
    let split = split_logical(text);
    let safety = scan_safety(text, &split);
    let mut entries = parse_entries(&split)?;
    fill_missing(&mut entries, &split);
    if entries.is_empty() && !safety.encrypted {
        return Err(ModelError::Empty(file_name.to_owned()));
    }
    let (dialect, dialect_evidence) = guess_dialect(&split);
    let mut issues = safety.issues;
    if !safety.encrypted {
        issues.extend(unmatched_subckt(&split));
    }
    issues.extend(super::convert::plan_conversions(&split, dialect).issues());
    issues.sort_by_key(|i| i.line);
    Ok(ModelSummary {
        file_name: file_name.to_owned(),
        bytes: text.len(),
        sha256: ferroschem_core::sha256_hex(text.as_bytes()),
        entries,
        dialect,
        dialect_evidence,
        encrypted: safety.encrypted,
        issues,
    })
}

/// A `.subckt` without its `.ends`, or the other way round. ngspice stops at it, and in a netlist
/// that carries the model it would swallow the rest of the circuit.
fn unmatched_subckt(split: &SplitFile) -> Option<Issue> {
    let mut open: Vec<usize> = Vec::new();
    for line in &split.lines {
        match words(&line.text).first().map(|w| w.to_ascii_lowercase()) {
            Some(w) if w == ".subckt" => open.push(line.line),
            Some(w) if w == ".ends" && open.pop().is_none() => {
                return Some(Issue::new(
                    line.line,
                    super::Severity::Refused,
                    "unmatched_ends",
                    "this `.ends` closes no `.subckt`; the file is incomplete or damaged",
                ));
            }
            _ => {}
        }
    }
    let line = open.first()?;
    Some(Issue::new(
        *line,
        super::Severity::Refused,
        "missing_ends",
        "this `.subckt` has no `.ends`; the file is incomplete or cut off",
    ))
}

fn parse_entries(split: &SplitFile) -> Result<Vec<ModelEntry>, ModelError> {
    let mut entries = Vec::new();
    let mut open: Option<usize> = None;
    // Subcircuits defined inside another one are local to it, not entries.
    let mut depth = 0usize;
    // Comments above an entry describe it only back to the previous entry's end.
    let mut last_end = 0usize;
    for line in &split.lines {
        let ws = words(&line.text);
        let Some(first) = ws.first().map(|w| w.to_ascii_lowercase()) else {
            continue;
        };
        match first.as_str() {
            ".model" if open.is_none() => {
                if let Some(entry) = parse_model_card(&line.text, line.line) {
                    entries.push(entry);
                }
                last_end = line.last_line;
            }
            ".subckt" => {
                if depth == 0
                    && let Some(entry) =
                        parse_subckt_card(&ws, line.line, last_end, &split.comments)
                {
                    open = Some(entries.len());
                    entries.push(entry);
                }
                depth += 1;
            }
            ".ends" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    if let Some(idx) = open.take()
                        && let Some(e) = entries.get_mut(idx)
                    {
                        e.end_line = Some(line.last_line);
                    }
                    last_end = line.last_line;
                }
            }
            _ => {}
        }
        if entries.len() > MAX_MODELS_PER_FILE {
            return Err(ModelError::TooLarge {
                what: "number of models in one file",
                limit: MAX_MODELS_PER_FILE,
            });
        }
    }
    Ok(entries)
}

/// Parse `.model NAME TYPE (params)` or `.model NAME TYPE params`.
fn parse_model_card(card: &str, line: usize) -> Option<ModelEntry> {
    let rest = card.get(6..)?.trim_start();
    let mut it = rest.splitn(2, char::is_whitespace);
    let name = it.next()?.trim().to_owned();
    let tail = it.next().unwrap_or("").trim_start();
    let type_end = tail
        .find(|c: char| c == '(' || c.is_whitespace())
        .unwrap_or(tail.len());
    let mut device_type = tail.get(..type_end)?.trim().to_ascii_uppercase();
    if name.is_empty() || device_type.is_empty() {
        return None;
    }
    let mut after = tail.get(type_end..).unwrap_or("");
    // `.model NEW AKO:BASE TYPE (overrides)`: the device type follows the base name.
    if device_type.starts_with("AKO:") {
        let rest = after.trim_start();
        let end = rest
            .find(|c: char| c == '(' || c.is_whitespace())
            .unwrap_or(rest.len());
        let explicit = rest.get(..end).unwrap_or("").trim();
        if !explicit.is_empty() && !explicit.contains('=') {
            device_type = explicit.to_ascii_uppercase();
            after = rest.get(end..).unwrap_or("");
        }
    }
    let params = parse_params(after);
    // A vertical MOSFET card names its channel with a bare `pchan` flag.
    let pchan = device_type == "VDMOS"
        && after
            .split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',')
            .any(|w| w.eq_ignore_ascii_case("pchan"));
    let part_kind = if pchan {
        PartKind::Pmos
    } else {
        part_kind_for_model(&device_type)
    };
    Some(ModelEntry {
        name,
        kind: EntryKind::Model,
        device_type: Some(device_type),
        part_kind,
        pins: Vec::new(),
        params,
        line,
        end_line: None,
        missing: Vec::new(),
    })
}

/// `name=value` pairs from a parameter list, ignoring parentheses and commas.
#[must_use]
pub fn parse_params(text: &str) -> Vec<(String, String)> {
    let cleaned: String = text
        .chars()
        .map(|c| if c == ',' { ' ' } else { c })
        .collect();
    let mut inner = cleaned.trim();
    if let Some(stripped) = inner.strip_prefix('(') {
        inner = stripped.strip_suffix(')').unwrap_or(stripped);
    }
    // Put `=` against both neighbours so `a = 1` becomes one word.
    let mut joined = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '=' {
            while joined.ends_with(' ') {
                joined.pop();
            }
            joined.push('=');
            while chars.peek().is_some_and(|n| *n == ' ') {
                chars.next();
            }
        } else {
            joined.push(c);
        }
    }
    let mut out = Vec::new();
    for w in words(&joined) {
        if let Some((k, v)) = w.split_once('=')
            && !k.is_empty()
            && out.len() < MAX_MODEL_PARAMS
        {
            out.push((k.to_owned(), v.to_owned()));
        }
    }
    out
}

fn part_kind_for_model(device_type: &str) -> PartKind {
    match device_type {
        "D" => PartKind::Diode,
        "NPN" | "LPNP_NPN" => PartKind::Npn,
        "PNP" | "LPNP" => PartKind::Pnp,
        "NMOS" | "VDMOS" => PartKind::Nmos,
        "PMOS" => PartKind::Pmos,
        "NJF" => PartKind::Njf,
        "PJF" => PartKind::Pjf,
        "SW" | "CSW" | "VSWITCH" | "ISWITCH" => PartKind::Switch,
        _ => PartKind::Other,
    }
}

fn parse_subckt_card(
    ws: &[String],
    line: usize,
    after: usize,
    comments: &[CommentLine],
) -> Option<ModelEntry> {
    let name = ws.get(1)?.clone();
    let mut pins = Vec::new();
    let mut params = Vec::new();
    let mut in_params = false;
    for w in ws.iter().skip(2) {
        let lower = w.to_ascii_lowercase();
        if lower == "params:" || lower == "param:" {
            in_params = true;
            continue;
        }
        if let Some(rest) = lower.strip_prefix("params:") {
            in_params = true;
            if !rest.is_empty() {
                params.extend(parse_params(w.get(7..).unwrap_or("")));
            }
            continue;
        }
        if in_params || w.contains('=') {
            in_params = true;
            params.extend(parse_params(w));
        } else {
            pins.push(w.clone());
        }
    }
    let described = describe_pins(&pins, comments, line);
    let part_kind = guess_subckt_kind(&name, &described, comments, line, after);
    Some(ModelEntry {
        name,
        kind: EntryKind::Subckt,
        device_type: None,
        part_kind,
        pins: described,
        params,
        line,
        end_line: None,
        missing: Vec::new(),
    })
}

fn guess_subckt_kind(
    name: &str,
    pins: &[PinInfo],
    comments: &[CommentLine],
    line: usize,
    after: usize,
) -> PartKind {
    let header: String = comments
        .iter()
        .filter(|c| c.line < line && c.line > after && c.line + 40 >= line)
        .map(|c| c.text.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    let lname = name.to_ascii_lowercase();
    let has = |role: PinRole| pins.iter().any(|p| p.role == role);
    let mentions = |words: &[&str]| {
        words
            .iter()
            .any(|w| header.contains(w) || lname.contains(w))
    };
    if mentions(&["comparator"]) {
        return PartKind::Comparator;
    }
    if mentions(&["regulator", "ldo"]) {
        return PartKind::Regulator;
    }
    if mentions(&["shunt reference", "voltage reference", "reference"]) && pins.len() <= 4 {
        return PartKind::Reference;
    }
    if has(PinRole::InPlus) && has(PinRole::InMinus) && has(PinRole::Output) {
        if mentions(&["comp"]) {
            return PartKind::Comparator;
        }
        return PartKind::OpAmp;
    }
    if mentions(&["op amp", "opamp", "operational", "amplifier"]) && pins.len() >= 5 {
        return PartKind::OpAmp;
    }
    // `in`/`out` alone also fits gates and filters: a regulator has neither both
    // supply rails nor a name that says it is a logic cell.
    let logic_name = ["inv", "buf", "nand", "nor", "gate", "filter"]
        .iter()
        .any(|w| lname.contains(w));
    if has(PinRole::RegIn)
        && has(PinRole::Output)
        && (3..=5).contains(&pins.len())
        && !(has(PinRole::SupplyPos) && has(PinRole::SupplyNeg))
        && !logic_name
    {
        return PartKind::Regulator;
    }
    match pins.len() {
        2 if mentions(&["diode", "rectifier", "schottky", "zener"]) => PartKind::Diode,
        3 if mentions(&["mosfet", "fet"]) => {
            if mentions(&["p-channel", "pchannel", "p channel"]) {
                PartKind::Pmos
            } else {
                PartKind::Nmos
            }
        }
        3 if mentions(&["transistor", "bjt"]) => {
            if mentions(&["pnp"]) {
                PartKind::Pnp
            } else {
                PartKind::Npn
            }
        }
        _ => PartKind::Other,
    }
}

/// Names that entries use (subcircuit calls `X...` and model references) but the
/// file does not define. A missing name often means a second file is needed.
fn fill_missing(entries: &mut [ModelEntry], split: &SplitFile) {
    // Every model and subcircuit the file defines, including ones local to a
    // subcircuit, which the entry list leaves out.
    let mut defined: std::collections::BTreeSet<String> = entries
        .iter()
        .map(|e| e.name.to_ascii_lowercase())
        .collect();
    for line in &split.lines {
        let ws = words(&line.text);
        if let (Some(first), Some(name)) = (ws.first(), ws.get(1))
            && (first.eq_ignore_ascii_case(".model") || first.eq_ignore_ascii_case(".subckt"))
        {
            defined.insert(name.to_ascii_lowercase());
        }
    }
    let ranges: Vec<(usize, usize, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.end_line.map(|end| (i, e.line, end)))
        .collect();
    // Subcircuits each entry calls, to carry a callee's missing names to its callers.
    let mut calls: Vec<(usize, Vec<String>)> = Vec::new();
    for (idx, start, end) in ranges {
        let mut missing = Vec::new();
        let mut called = Vec::new();
        for line in split
            .lines
            .iter()
            .filter(|l| l.line > start && l.line < end)
        {
            let ws = words(&line.text);
            let Some(first) = ws.first() else { continue };
            let referenced = if first.starts_with(['x', 'X']) {
                ws.iter()
                    .skip(1)
                    .take_while(|w| !w.contains('=') && !w.eq_ignore_ascii_case("params:"))
                    .last()
                    .cloned()
            } else if first.starts_with(['d', 'D', 'q', 'Q', 'm', 'M', 'j', 'J']) {
                model_ref_of_device(&ws)
            } else {
                None
            };
            if let Some(r) = referenced {
                let lower = r.to_ascii_lowercase();
                if first.starts_with(['x', 'X']) {
                    called.push(lower.clone());
                }
                if !defined.contains(&lower)
                    && !missing.iter().any(|m: &String| m.eq_ignore_ascii_case(&r))
                {
                    missing.push(r);
                }
            }
        }
        if let Some(e) = entries.get_mut(idx) {
            e.missing = missing;
        }
        calls.push((idx, called));
    }
    // A cell that calls a cell with missing names cannot run either.
    for _ in 0..8 {
        let mut grew = false;
        for (idx, called) in &calls {
            let inherited: Vec<String> = called
                .iter()
                .filter_map(|c| entries.iter().find(|e| e.name.eq_ignore_ascii_case(c)))
                .flat_map(|e| e.missing.clone())
                .collect();
            if let Some(e) = entries.get_mut(*idx) {
                for m in inherited {
                    if !e.missing.iter().any(|x| x.eq_ignore_ascii_case(&m)) {
                        e.missing.push(m);
                        grew = true;
                    }
                }
            }
        }
        if !grew {
            break;
        }
    }
}

fn model_ref_of_device(ws: &[String]) -> Option<String> {
    let first = ws.first()?.chars().next()?.to_ascii_lowercase();
    let nodes = match first {
        'd' => 2,
        'j' | 'q' => 3,
        'm' => 4,
        _ => return None,
    };
    let is_name = |w: &&String| {
        !w.contains('=')
            && w.parse::<f64>().is_err()
            && !w.eq_ignore_ascii_case("off")
            && !w.eq_ignore_ascii_case("on")
    };
    // Transistors may add substrate and thermal nodes before the model, so the
    // model is the last plain name after the required nodes (area and `off` aside).
    ws.iter()
        .skip(1 + nodes)
        .take_while(|w| !w.contains('='))
        .filter(is_name)
        .last()
        .cloned()
}

/// Guess the dialect from the functions and cards a file uses.
fn guess_dialect(split: &SplitFile) -> (Dialect, Vec<String>) {
    let mut vendor = Vec::new();
    let mut ngspice = Vec::new();
    for line in &split.lines {
        let lower = line.text.to_ascii_lowercase();
        let tag = |v: &mut Vec<String>, why: &str| {
            if v.len() < 5 {
                v.push(format!("line {}: {why}", line.line));
            }
        };
        if lower.contains("value=") || lower.contains("value =") || lower.contains(" table ") {
            tag(&mut vendor, "VALUE or TABLE controlled source");
        }
        if super::expr::find_calls(&lower, &["if", "limit", "pwrs", "stp", "table"])
            .next()
            .is_some()
        {
            tag(&mut vendor, "IF, LIMIT, PWRS, STP or TABLE function");
        }
        if lower.contains("vswitch") || lower.contains("iswitch") || lower.contains("ako:") {
            tag(&mut vendor, "VSWITCH, ISWITCH or AKO model");
        }
        if lower.starts_with('b') && (lower.contains(" v=") || lower.contains(" i=")) {
            tag(&mut ngspice, "B source");
        }
        if lower.contains(" ? ")
            || lower.contains("?") && lower.contains(':') && lower.starts_with('b')
        {
            tag(&mut ngspice, "ternary expression");
        }
    }
    let dialect = match (vendor.is_empty(), ngspice.is_empty()) {
        (false, true) => Dialect::VendorMacro,
        (true, false) => Dialect::Ngspice,
        (false, false) => Dialect::Mixed,
        (true, true) => Dialect::Portable,
    };
    vendor.extend(ngspice);
    (dialect, vendor)
}

#[cfg(test)]
#[path = "inspect_tests.rs"]
mod tests;
