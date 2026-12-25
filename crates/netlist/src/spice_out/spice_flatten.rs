// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Recursive flat SPICE netlist expander (`--flat` / `hierarchical: false`).
//!
//! Clean-room Rust port of `reference/xschem/src/flatten.awk` (GPL-2.0-or-later), preserving original identifier casing with
//! case-insensitive SPICE matching and bounded recursion/line caps.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::NetlistError;
use crate::spice::MAX_SUBCKT_DEPTH;

mod scope;
mod words;

use scope::{AllNames, Scope};
use words::{
    Word, join_assignments, leading_words, map_code_model_port, split_spice_tokens, split_x_call,
};

/// Upper bound on total emitted lines during flat SPICE expansion.
pub const MAX_FLAT_LINES: usize = 500_000;

#[derive(Debug, Clone)]
struct SubcktDef {
    name: String,
    ports: Vec<String>,
    port_index_ci: BTreeMap<String, usize>,
    default_params: Vec<(String, String)>,
    body_lines: Vec<String>,
}

struct FlattenCtx<'a> {
    globals_ci: &'a BTreeSet<String>,
    subckts: &'a BTreeMap<String, SubcktDef>,
    names: &'a AllNames,
    active_stack: Vec<String>,
    emitted_lines: usize,
}

impl FlattenCtx<'_> {
    fn push_line(&mut self, out: &mut String, line: &str) -> Result<(), NetlistError> {
        self.emitted_lines += 1;
        if self.emitted_lines > MAX_FLAT_LINES {
            return Err(NetlistError::LimitExceeded {
                limit: MAX_FLAT_LINES,
                actual: self.emitted_lines,
            });
        }
        let _ = writeln!(out, "{line}");
        Ok(())
    }
}

/// Flatten a hierarchical SPICE netlist produced by [`crate::spice::generate_spice`]
/// into a single top-level netlist with all defined `.subckt` calls inlined.
///
/// Undefined `.subckt` references (such as PDK transistor or stdcell `.subckt` models
/// loaded via `.lib` / `.include`) are preserved with their mapped port nets.
pub fn flatten_spice_netlist(
    hierarchical_spice: &str,
    top_cell: &str,
    top_sub: bool,
) -> Result<String, NetlistError> {
    let logical_lines = join_continuation_lines(hierarchical_spice);
    let parsed = parse_hierarchy(&logical_lines, top_cell);

    let Some(top_def) = parsed.subckts.get(&parsed.top_key) else {
        return Ok(hierarchical_spice.to_owned());
    };

    let mut out = String::with_capacity(hierarchical_spice.len());
    if top_sub {
        let _ = write!(out, ".subckt {}", top_def.name);
        for port in &top_def.ports {
            let _ = write!(out, " {port}");
        }
        for (k, v) in &top_def.default_params {
            let _ = write!(out, " {k}={v}");
        }
        let _ = writeln!(out);
    } else {
        let _ = writeln!(out, "** {} flat netlist", top_def.name);
    }

    for line in &parsed.prelude_lines {
        let _ = writeln!(out, "{line}");
    }

    let names = AllNames::default();
    reserve_names(&names, top_def, &parsed.globals_ci);
    let mut ctx = FlattenCtx {
        globals_ci: &parsed.globals_ci,
        subckts: &parsed.subckts,
        names: &names,
        active_stack: Vec::new(),
        emitted_lines: 0,
    };

    let top = Instance {
        path: "",
        key: "",
        ports: &[],
        params: &[],
    };
    expand_subckt(top_def, &top, &mut ctx, &mut out)?;

    for line in &parsed.global_lines {
        ctx.push_line(&mut out, line)?;
    }
    for line in &parsed.postlude_lines {
        ctx.push_line(&mut out, line)?;
    }

    if top_sub {
        let _ = writeln!(out, ".ends");
    } else {
        let _ = writeln!(out, ".end");
    }

    Ok(out)
}

fn join_continuation_lines(input: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut in_control = false;

    for raw in input.lines() {
        let trimmed_start = raw.trim_start();
        let lower_first = trimmed_start
            .split_ascii_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        if lower_first == ".control" {
            in_control = true;
            lines.push(raw.trim_end().to_owned());
            continue;
        }
        if lower_first == ".endc" {
            in_control = false;
            lines.push(raw.trim_end().to_owned());
            continue;
        }

        if !in_control
            && let Some(cont) = trimmed_start.strip_prefix('+')
            && let Some(prev) = lines.last_mut()
            && !prev.trim_start().starts_with('*')
        {
            let rest = cont.trim();
            if !rest.is_empty() {
                if !prev.ends_with(' ') && !prev.ends_with('\t') {
                    prev.push(' ');
                }
                prev.push_str(rest);
            }
            continue;
        }

        lines.push(raw.trim_end().to_owned());
    }

    lines
}

struct ParsedHierarchy {
    top_key: String,
    globals_ci: BTreeSet<String>,
    subckts: BTreeMap<String, SubcktDef>,
    prelude_lines: Vec<String>,
    global_lines: Vec<String>,
    postlude_lines: Vec<String>,
}

fn parse_hierarchy(lines: &[String], top_cell: &str) -> ParsedHierarchy {
    let mut globals_ci = BTreeSet::new();
    globals_ci.insert("0".to_owned());

    let mut subckts: BTreeMap<String, SubcktDef> = BTreeMap::new();
    let mut first_subckt_key: Option<String> = None;
    let mut prelude_lines = Vec::new();
    let mut global_lines = Vec::new();
    let mut postlude_lines = Vec::new();

    // A subcircuit can be defined inside another one.
    let mut active_subckts: Vec<SubcktDef> = Vec::new();
    let mut saw_top_ends = false;
    let mut in_control = false;

    for line in lines {
        let trimmed = line.trim();
        let tokens = split_spice_tokens(trimmed);
        let first_lower = tokens
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if first_lower == ".control" {
            in_control = true;
        }

        if !in_control && first_lower == ".global" {
            for tok in tokens.iter().skip(1) {
                if tok.starts_with('*') || tok.starts_with(';') {
                    break;
                }
                globals_ci.insert(tok.to_ascii_lowercase());
            }
            global_lines.push(trimmed.to_owned());
            continue;
        }

        if !in_control && (first_lower == ".subckt" || first_lower == "**.subckt") {
            let name = tokens
                .get(1)
                .cloned()
                .unwrap_or_else(|| top_cell.to_owned());
            let mut ports = Vec::new();
            let mut port_index_ci = BTreeMap::new();
            let mut default_params = Vec::new();
            let mut in_params = false;

            for tok in join_assignments(tokens).iter().skip(2) {
                if tok.starts_with('*') || tok.starts_with(';') {
                    break;
                }
                if tok.eq_ignore_ascii_case("params:") {
                    in_params = true;
                    continue;
                }
                if !in_params && let Some((k, v)) = tok.split_once('=') {
                    in_params = true;
                    default_params.push((k.to_owned(), v.to_owned()));
                    continue;
                }
                if in_params {
                    if let Some((k, v)) = tok.split_once('=') {
                        default_params.push((k.to_owned(), v.to_owned()));
                    }
                } else {
                    let idx = ports.len();
                    port_index_ci.entry(tok.to_ascii_lowercase()).or_insert(idx);
                    ports.push(tok.clone());
                }
            }

            active_subckts.push(SubcktDef {
                name,
                ports,
                port_index_ci,
                default_params,
                body_lines: Vec::new(),
            });
            continue;
        }

        if !in_control && (first_lower == ".ends" || first_lower == "**.ends") {
            if let Some(def) = active_subckts.pop() {
                let key = def.name.to_ascii_lowercase();
                if first_subckt_key.is_none() {
                    first_subckt_key = Some(key.clone());
                    saw_top_ends = true;
                }
                subckts.entry(key).or_insert(def);
            }
            continue;
        }

        if let Some(def) = active_subckts.last_mut() {
            def.body_lines.push(line.clone());
        } else if !in_control && (first_lower == ".end" || trimmed.starts_with("** sch_path:")) {
            // Top-level `.end` and `** sch_path:` wrapper are regenerated by the flattener.
        } else if !in_control && first_lower == "*" && trimmed.starts_with("* expanding   symbol:")
        {
            // Skip hierarchical expansion divider comments above `.subckt` defs.
        } else if !saw_top_ends {
            prelude_lines.push(line.clone());
        } else {
            postlude_lines.push(line.clone());
        }

        if first_lower == ".endc" {
            in_control = false;
        }
    }

    while let Some(def) = active_subckts.pop() {
        let key = def.name.to_ascii_lowercase();
        if first_subckt_key.is_none() {
            first_subckt_key = Some(key.clone());
        }
        subckts.entry(key).or_insert(def);
    }

    let requested_key = top_cell.to_ascii_lowercase();
    let top_key = if subckts.contains_key(&requested_key) {
        requested_key
    } else {
        first_subckt_key.unwrap_or(requested_key)
    };

    ParsedHierarchy {
        top_key,
        globals_ci,
        subckts,
        prelude_lines,
        global_lines,
        postlude_lines,
    }
}

/// The names that the top sheet has, which nothing below may get.
fn reserve_names(names: &AllNames, top: &SubcktDef, globals_ci: &BTreeSet<String>) {
    let mut nodes = names.nodes.borrow_mut();
    let mut parts = names.parts.borrow_mut();
    let mut models = names.models.borrow_mut();
    for net in globals_ci.iter().chain(&top.ports) {
        nodes.reserve(net);
    }
    for line in &top.body_lines {
        let tokens = split_spice_tokens(line);
        let Some(first) = tokens.first() else {
            continue;
        };
        if first.eq_ignore_ascii_case(".model")
            && let Some(name) = tokens.get(1)
        {
            models.reserve(name);
        }
        parts.reserve(first);
        let letter = first.chars().next().unwrap_or('\0').to_ascii_uppercase();
        if letter == 'X' {
            let (ports, ..) = split_x_call(&tokens, &str::to_owned);
            ports.iter().for_each(|port| nodes.reserve(port));
        }
        let words = leading_words(letter, &tokens, &BTreeMap::new()).unwrap_or_default();
        for (word, token) in words.iter().zip(tokens.iter().skip(1)) {
            match word {
                Word::Node => nodes.reserve(token),
                Word::Port => {
                    let _ = map_code_model_port(token, &mut |net| {
                        nodes.reserve(net);
                        String::new()
                    });
                }
                Word::Part | Word::Keep => {}
            }
        }
    }
}

/// Where a subcircuit is used.
struct Instance<'a> {
    path: &'a str,
    key: &'a str,
    ports: &'a [String],
    params: &'a [(String, String)],
}

/// The parameters and models that the lines of a subcircuit define for themselves.
fn own_definitions(def: &SubcktDef, scope: &mut Scope<'_>) {
    for line in &def.body_lines {
        let tokens = join_assignments(split_spice_tokens(line));
        let first = tokens.first().map(|word| word.to_ascii_lowercase());
        match first.as_deref() {
            Some(".model") => scope
                .models_ci
                .extend(tokens.get(1).map(|name| name.to_ascii_lowercase())),
            Some(".param") => {
                for (key, value) in tokens.iter().skip(1).filter_map(|t| t.split_once('=')) {
                    let value = scope.value(value);
                    scope.params_ci.insert(key.to_ascii_lowercase(), value);
                }
            }
            _ => {}
        }
    }
}

/// The line of an element, with the names and values that it has in the flat netlist.
fn element_line(scope: &Scope<'_>, tokens: &[String], words: &[Word]) -> String {
    let mut line = tokens.first().map_or_else(String::new, |t| scope.part(t));
    for (word, tok) in words.iter().zip(tokens.iter().skip(1)) {
        let mapped = match word {
            Word::Node => scope.node(tok),
            Word::Port => map_code_model_port(tok, &mut |net| scope.node(net)),
            Word::Part => scope.part(tok),
            Word::Keep => tok.clone(),
        };
        let _ = write!(line, " {mapped}");
    }
    for tok in tokens.iter().skip(1 + words.len()) {
        // `=` in an expression, as in `{v(a)==1}`, sets nothing.
        let set = tok
            .split_once('=')
            .filter(|(key, _)| !key.starts_with(['{', '\'', '"']) && !key.contains('('));
        match set {
            Some((key, value)) if key.eq_ignore_ascii_case("model") => {
                let _ = write!(line, " {key}={}", scope.word(value));
            }
            Some((key, value)) => {
                let _ = write!(line, " {key}={}", scope.probes(&scope.value(value)));
            }
            None => {
                let _ = write!(line, " {}", scope.word(tok));
            }
        }
    }
    line
}

fn expand_subckt(
    def: &SubcktDef,
    instance: &Instance<'_>,
    ctx: &mut FlattenCtx<'_>,
    out: &mut String,
) -> Result<(), NetlistError> {
    let key = def.name.to_ascii_lowercase();
    if ctx.active_stack.iter().any(|s| s == &key) {
        let mut chain = ctx.active_stack.clone();
        chain.push(def.name.clone());
        return Err(NetlistError::SubcircuitCycle { chain });
    }
    if ctx.active_stack.len() >= MAX_SUBCKT_DEPTH {
        return Err(NetlistError::SubcircuitDepthExceeded {
            limit: MAX_SUBCKT_DEPTH,
        });
    }
    ctx.active_stack.push(key);

    let mut scope = Scope {
        def,
        path: instance.path.to_owned(),
        key: instance.key.to_owned(),
        actual_ports: instance.ports,
        globals_ci: ctx.globals_ci,
        names: ctx.names,
        params_ci: BTreeMap::new(),
        models_ci: BTreeSet::new(),
    };
    for (k, v) in def.default_params.iter().chain(instance.params) {
        scope.params_ci.insert(k.to_ascii_lowercase(), v.clone());
    }
    let is_top = scope.is_top();
    if !is_top {
        own_definitions(def, &mut scope);
    }
    let path = instance.path;
    let node_prefix = if is_top {
        String::new()
    } else {
        format!("{path}_")
    };

    let mut in_control = false;
    for raw_line in &def.body_lines {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let tokens = split_spice_tokens(trimmed);
        let Some(first_tok) = tokens.first() else {
            continue;
        };
        let first_lower = first_tok.to_ascii_lowercase();

        if in_control || first_lower == ".control" {
            in_control = first_lower != ".endc";
            ctx.push_line(out, raw_line)?;
            continue;
        }
        if trimmed.starts_with('*') {
            if is_top || !is_pin_marker_comment(trimmed) {
                ctx.push_line(out, raw_line)?;
            }
            continue;
        }

        let first_char = first_tok.chars().next().unwrap_or('\0');
        let first_char = first_char.to_ascii_uppercase();
        if first_char == 'X' {
            let tokens = join_assignments(tokens.clone());
            let (ports, callee_opt, next_params) = split_x_call(&tokens, &|v| scope.value(v));
            let ports: Vec<String> = ports.iter().map(|p| scope.node(p)).collect();
            if let Some(callee_name) = callee_opt {
                let callee_key = callee_name.to_ascii_lowercase();
                if let Some(callee_def) = ctx.subckts.get(&callee_key) {
                    let marked = format!("{node_prefix}{first_tok}->{callee_name}");
                    ctx.push_line(out, &format!("*--------BEGIN_{marked}"))?;
                    let next = Instance {
                        path: &format!("{node_prefix}{first_tok}"),
                        key: &format!("{}/{first_lower}", instance.key),
                        ports: &ports,
                        params: &next_params,
                    };
                    expand_subckt(callee_def, &next, ctx, out)?;
                    ctx.push_line(out, &format!("*--------END___{marked}"))?;
                } else {
                    let mut line_out = scope.part(first_tok);
                    for word in ports.iter().chain([&callee_name]) {
                        let _ = write!(line_out, " {word}");
                    }
                    for (k, v) in &next_params {
                        let _ = write!(line_out, " {k}={v}");
                    }
                    ctx.push_line(out, &line_out)?;
                }
                continue;
            }
        }

        if let Some(words) = leading_words(first_char, &tokens, &scope.params_ci) {
            ctx.push_line(out, &element_line(&scope, &tokens, &words))?;
            continue;
        }
        if is_top {
            ctx.push_line(out, trimmed)?;
            continue;
        }

        match first_lower.as_str() {
            // Their values are in the lines that use them.
            ".param" if !trimmed.contains('(') => {}
            ".model" => {
                let mut words = tokens.iter().skip(1);
                let name = words.next().map_or("", String::as_str);
                let mut line = format!("{first_tok} {}", scope.word(name));
                for word in words {
                    let _ = write!(line, " {}", scope.value(word));
                }
                ctx.push_line(out, &line)?;
            }
            ".include" | ".inc" | ".lib" => ctx.push_line(out, trimmed)?,
            _ => ctx.push_line(out, &scope.probes(trimmed))?,
        }
    }

    ctx.active_stack.pop();
    Ok(())
}

fn is_pin_marker_comment(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("*.ipin")
        || lower.starts_with("*.opin")
        || lower.starts_with("*.iopin")
        || lower.starts_with("*.pininfo")
}
