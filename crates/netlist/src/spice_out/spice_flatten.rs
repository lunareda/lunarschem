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

    let mut ctx = FlattenCtx {
        globals_ci: &parsed.globals_ci,
        subckts: &parsed.subckts,
        active_stack: Vec::new(),
        emitted_lines: 0,
    };

    expand_subckt(top_def, "", &[], &[], &mut ctx, &mut out)?;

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

    let mut active_subckt: Option<SubcktDef> = None;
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

            for tok in tokens.iter().skip(2) {
                if tok.starts_with('*') || tok.starts_with(';') {
                    break;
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

            active_subckt = Some(SubcktDef {
                name,
                ports,
                port_index_ci,
                default_params,
                body_lines: Vec::new(),
            });
            continue;
        }

        if !in_control && (first_lower == ".ends" || first_lower == "**.ends") {
            if let Some(def) = active_subckt.take() {
                let key = def.name.to_ascii_lowercase();
                if first_subckt_key.is_none() {
                    first_subckt_key = Some(key.clone());
                    saw_top_ends = true;
                }
                subckts.entry(key).or_insert(def);
            }
            continue;
        }

        if let Some(def) = active_subckt.as_mut() {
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

    if let Some(def) = active_subckt.take() {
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

fn expand_subckt(
    def: &SubcktDef,
    path: &str,
    actual_ports: &[String],
    call_params: &[(String, String)],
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

    let is_top = path.is_empty() && ctx.active_stack.len() == 1;
    let inst_suffix = if path.is_empty() {
        String::new()
    } else {
        format!("_{path}")
    };
    let node_prefix = if path.is_empty() {
        String::new()
    } else {
        format!("{path}_")
    };

    let mut params_ci: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in &def.default_params {
        params_ci.insert(k.to_ascii_lowercase(), v.clone());
    }
    for (k, v) in call_params {
        params_ci.insert(k.to_ascii_lowercase(), v.clone());
    }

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

        if first_lower == ".control" {
            in_control = true;
            ctx.push_line(out, raw_line)?;
            continue;
        }
        if first_lower == ".endc" {
            in_control = false;
            ctx.push_line(out, raw_line)?;
            continue;
        }
        if in_control {
            ctx.push_line(out, raw_line)?;
            continue;
        }

        if trimmed.starts_with('*') {
            if !is_top && is_pin_marker_comment(trimmed) {
                continue;
            }
            ctx.push_line(out, raw_line)?;
            continue;
        }

        let first_char = first_tok
            .chars()
            .next()
            .unwrap_or('\0')
            .to_ascii_uppercase();
        if first_char == 'X' {
            let (ports, callee_opt, next_params) = split_x_call(&tokens, &params_ci);
            let mapped_ports: Vec<String> = ports
                .iter()
                .map(|p| resolve_node(is_top, def, &node_prefix, actual_ports, ctx.globals_ci, p))
                .collect();

            if let Some(callee_name) = callee_opt {
                let callee_key = callee_name.to_ascii_lowercase();
                if let Some(callee_def) = ctx.subckts.get(&callee_key) {
                    let begin_marker =
                        format!("*--------BEGIN_{node_prefix}{first_tok}->{callee_name}");
                    ctx.push_line(out, &begin_marker)?;
                    let next_path = if path.is_empty() {
                        first_tok.clone()
                    } else {
                        format!("{path}_{first_tok}")
                    };
                    expand_subckt(
                        callee_def,
                        &next_path,
                        &mapped_ports,
                        &next_params,
                        ctx,
                        out,
                    )?;
                    let end_marker =
                        format!("*--------END___{node_prefix}{first_tok}->{callee_name}");
                    ctx.push_line(out, &end_marker)?;
                } else {
                    let mut line_out = format!("{first_tok}{inst_suffix}");
                    for port in &mapped_ports {
                        let _ = write!(line_out, " {port}");
                    }
                    let _ = write!(line_out, " {callee_name}");
                    for (k, v) in &next_params {
                        let _ = write!(line_out, " {k}={v}");
                    }
                    ctx.push_line(out, &line_out)?;
                }
                continue;
            }
        }

        if let Some(words) = leading_words(first_char, &tokens, &params_ci) {
            let mut line_out = format!("{first_tok}{inst_suffix}");
            for (word, tok) in words.iter().zip(tokens.iter().skip(1)) {
                let node = |net: &str| {
                    resolve_node(is_top, def, &node_prefix, actual_ports, ctx.globals_ci, net)
                };
                let mapped = match word {
                    Word::Node => node(tok),
                    Word::Port => map_code_model_port(tok, &node),
                    Word::Part => format!("{tok}{inst_suffix}"),
                    Word::Keep => tok.clone(),
                };
                let _ = write!(line_out, " {mapped}");
            }
            let mut idx = 1 + words.len();
            while idx < tokens.len() {
                let Some(tok) = tokens.get(idx) else {
                    break;
                };
                if let Some((k, v)) = tok.split_once('=') {
                    let k_upper = k.to_ascii_uppercase();
                    let sub_v = subst_param_expr(v, &params_ci);
                    let final_v = if matches!(
                        k_upper.as_str(),
                        "VALUE" | "VOL" | "CUR" | "V" | "I" | "R" | "C" | "L"
                    ) {
                        let v = rewrite_v_expr_nodes(
                            &sub_v,
                            is_top,
                            def,
                            &node_prefix,
                            actual_ports,
                            ctx.globals_ci,
                        );
                        rewrite_i_expr_devices(&v, &inst_suffix)
                    } else {
                        sub_v
                    };
                    let _ = write!(line_out, " {k}={final_v}");
                } else {
                    let replaced = resolve_bare_param_token(tok, &params_ci);
                    let v = rewrite_v_expr_nodes(
                        &replaced,
                        is_top,
                        def,
                        &node_prefix,
                        actual_ports,
                        ctx.globals_ci,
                    );
                    let final_tok = rewrite_i_expr_devices(&v, &inst_suffix);
                    let _ = write!(line_out, " {final_tok}");
                }
                idx += 1;
            }
            ctx.push_line(out, &line_out)?;
            continue;
        }

        if matches!(first_lower.as_str(), ".save" | ".print" | ".probe") {
            let rewritten_v = rewrite_v_expr_nodes(
                trimmed,
                is_top,
                def,
                &node_prefix,
                actual_ports,
                ctx.globals_ci,
            );
            let rewritten = if inst_suffix.is_empty() {
                rewritten_v
            } else {
                rewrite_i_expr_devices(&rewritten_v, &inst_suffix)
            };
            ctx.push_line(out, &rewritten)?;
            continue;
        }

        ctx.push_line(out, trimmed)?;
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

/// What a word at the start of an element line stands for, after the name of the element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    Node,
    /// A node of a code model, which may be in a list or have a type: `[a`, `~b]`, `%vd(c`.
    Port,
    /// Another element of the same sheet.
    Part,
    Keep,
}

/// The words of an element line up to its model or value; `None` when the element is not known.
fn leading_words(
    letter: char,
    tokens: &[String],
    params_ci: &BTreeMap<String, String>,
) -> Option<Vec<Word>> {
    use Word::{Keep, Node, Part, Port};
    let word = |index: usize| tokens.get(index).map_or("", String::as_str);
    // Everything before the model, which is the last word that sets no parameter.
    let before_model = |kind: Word| {
        let words = tokens.iter().skip(1).take_while(|tok| !tok.contains('='));
        vec![kind; words.count().saturating_sub(1)]
    };
    let words = match letter {
        'R' | 'D' | 'V' | 'I' | 'C' | 'L' | 'B' => vec![Node; 2],
        'J' | 'Z' | 'U' => vec![Node; 3],
        'M' | 'S' | 'T' | 'O' | 'Y' => vec![Node; 4],
        'Q' => {
            // `Q1 c b e substrate model`, but not `Q1 c b e model area`.
            let after = word(5).to_ascii_lowercase();
            let is_model = after.starts_with(|c: char| c.is_ascii_alphabetic())
                && !after.contains('=')
                && after != "off"
                && !params_ci.contains_key(&after);
            vec![Node; if is_model { 4 } else { 3 }]
        }
        'W' => vec![Node, Node, Part],
        'K' => vec![Part; 2],
        'N' | 'P' => before_model(Node),
        'A' => before_model(Port),
        'E' | 'G' => match input_count(word(3)) {
            Some(count) => [vec![Node, Node, Keep], vec![Node; 2 * count]].concat(),
            None if is_expression(word(3)) => vec![Node; 2],
            None => vec![Node; 4],
        },
        'F' | 'H' => match input_count(word(3)) {
            Some(count) => [vec![Node, Node, Keep], vec![Part; count]].concat(),
            None => vec![Node, Node, Part],
        },
        _ => return None,
    };
    Some(words)
}

/// How many inputs a controlled source has whose kind says it: `poly(2)`, `and(3)`, `pwl(1)`.
fn input_count(word: &str) -> Option<usize> {
    let (kind, count) = word.strip_suffix(')')?.split_once('(')?;
    let kind = kind.to_ascii_lowercase();
    let known = matches!(
        kind.as_str(),
        "poly" | "pwl" | "and" | "nand" | "or" | "nor"
    );
    // A bound that no line reaches keeps a wrong count from asking for memory.
    count.trim().parse().ok().filter(|n| known && *n <= 1024)
}

/// Whether a controlled source goes on with an expression instead of the nodes that control it.
fn is_expression(word: &str) -> bool {
    let key = word.split(['=', '{']).next().unwrap_or(word);
    let key = key.to_ascii_lowercase();
    matches!(
        key.as_str(),
        "value" | "vol" | "cur" | "table" | "laplace" | "freq"
    )
}

/// Map the node inside a word such as `[a`, `~b]` or `%vd(c`.
fn map_code_model_port(word: &str, node: &dyn Fn(&str) -> String) -> String {
    let mut core = word;
    loop {
        let typed = core.strip_prefix('%').map(|t| t.split_once('('));
        core = match typed {
            // `%vd` alone, or `[%vd`: the nodes are in the next words.
            Some(None) => return word.to_owned(),
            Some(Some((_, inner))) => inner,
            None => match core.strip_prefix(['[', '~', '(']) {
                Some(inner) => inner,
                None => break,
            },
        };
    }
    let head = word.strip_suffix(core).unwrap_or_default();
    // A `]` with its own `[` belongs to the name, as in `D[3]`.
    while let Some(inner) = core.strip_suffix([']', ')'])
        && core.matches([']', ')']).count() > core.matches(['[', '(']).count()
    {
        core = inner;
    }
    let tail = word
        .strip_prefix(head)
        .and_then(|rest| rest.strip_prefix(core))
        .unwrap_or_default();
    if core.is_empty() || core.eq_ignore_ascii_case("null") {
        return word.to_owned();
    }
    format!("{head}{}{tail}", node(core))
}

fn resolve_node(
    is_top: bool,
    def: &SubcktDef,
    node_prefix: &str,
    actual_ports: &[String],
    globals_ci: &BTreeSet<String>,
    node: &str,
) -> String {
    let trimmed = node.trim();
    if is_top {
        return trimmed.to_owned();
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(&port_idx) = def.port_index_ci.get(&lower)
        && let Some(actual) = actual_ports.get(port_idx)
    {
        return actual.clone();
    }
    if globals_ci.contains(&lower) {
        return trimmed.to_owned();
    }
    format!("{node_prefix}{trimmed}")
}

fn split_x_call(
    tokens: &[String],
    caller_params_ci: &BTreeMap<String, String>,
) -> (Vec<String>, Option<String>, Vec<(String, String)>) {
    let mut rev_params: Vec<(String, String)> = Vec::new();
    let mut callee_idx: Option<usize> = None;

    let mut idx = tokens.len();
    while idx > 1 {
        idx -= 1;
        let Some(tok) = tokens.get(idx) else {
            continue;
        };
        if let Some((k, v)) = tok.split_once('=') {
            let resolved_v = subst_param_expr(v, caller_params_ci);
            rev_params.push((k.to_owned(), resolved_v));
        } else {
            callee_idx = Some(idx);
            break;
        }
    }

    rev_params.reverse();
    let Some(cidx) = callee_idx else {
        return (Vec::new(), None, rev_params);
    };
    let ports = tokens.get(1..cidx).unwrap_or(&[]).to_vec();
    let callee = tokens.get(cidx).cloned();
    (ports, callee, rev_params)
}

fn resolve_bare_param_token(tok: &str, params_ci: &BTreeMap<String, String>) -> String {
    let lower = tok.to_ascii_lowercase();
    if let Some(val) = params_ci.get(&lower) {
        return val.clone();
    }
    let stripped = tok.trim_matches(|c| matches!(c, '{' | '}' | '\''));
    if !stripped.is_empty()
        && let Some(val) = params_ci.get(&stripped.to_ascii_lowercase())
    {
        return val.clone();
    }
    tok.to_owned()
}

fn subst_param_expr(expr: &str, params_ci: &BTreeMap<String, String>) -> String {
    if params_ci.is_empty() {
        return expr.to_owned();
    }
    let exact_key = expr.to_ascii_lowercase();
    if is_ident_only(expr)
        && let Some(val) = params_ci.get(&exact_key)
    {
        return val.clone();
    }

    let mut out = String::with_capacity(expr.len());
    let mut i = 0usize;
    let bytes = expr.as_bytes();
    while i < bytes.len() {
        let ch = expr[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();
        let prev_is_ident = i > 0
            && bytes
                .get(i - 1)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
        if !prev_is_ident && (ch.is_ascii_alphabetic() || ch == '_') {
            let mut end = i + ch_len;
            while end < bytes.len()
                && bytes
                    .get(end)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                end += 1;
            }
            let ident = expr.get(i..end).unwrap_or("");
            let followed_by_eq = bytes.get(end).copied() == Some(b'=');
            if !followed_by_eq && let Some(replacement) = params_ci.get(&ident.to_ascii_lowercase())
            {
                out.push_str(replacement);
            } else {
                out.push_str(ident);
            }
            i = end;
        } else {
            out.push(ch);
            i += ch_len;
        }
    }
    out
}

fn is_ident_only(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn rewrite_v_expr_nodes(
    input: &str,
    is_top: bool,
    def: &SubcktDef,
    node_prefix: &str,
    actual_ports: &[String],
    globals_ci: &BTreeSet<String>,
) -> String {
    if is_top || (!input.contains("v(") && !input.contains("V(")) {
        return input.to_owned();
    }
    rewrite_paren_call_args(input, b'v', |arg| {
        let mut out = String::new();
        for (idx, part) in arg.split(',').enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let mapped = resolve_node(is_top, def, node_prefix, actual_ports, globals_ci, trimmed);
            out.push_str(&mapped);
        }
        out
    })
}

fn rewrite_i_expr_devices(input: &str, inst_suffix: &str) -> String {
    if inst_suffix.is_empty() || (!input.contains("i(") && !input.contains("I(")) {
        return input.to_owned();
    }
    rewrite_paren_call_args(input, b'i', |arg| {
        let trimmed = arg.trim();
        if trimmed.is_empty() || trimmed.contains('.') {
            trimmed.to_owned()
        } else {
            format!("{trimmed}{inst_suffix}")
        }
    })
}

fn rewrite_paren_call_args<F>(input: &str, func_char: u8, mut map_arg: F) -> String
where
    F: FnMut(&str) -> String,
{
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        let prev_is_ident = i > 0
            && bytes
                .get(i - 1)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
        if !prev_is_ident
            && b.to_ascii_lowercase() == func_char
            && bytes.get(i + 1).copied() == Some(b'(')
            && let Some(close_rel) = find_matching_paren(input.get(i + 2..).unwrap_or(""))
        {
            let prefix_char = input.get(i..i + 1).unwrap_or("");
            let arg = input.get(i + 2..i + 2 + close_rel).unwrap_or("");
            out.push_str(prefix_char);
            out.push('(');
            out.push_str(&map_arg(arg));
            out.push(')');
            i = i + 2 + close_rel + 1;
            continue;
        }
        let ch = input[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_matching_paren(rest: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, ch) in rest.char_indices() {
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

fn split_spice_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut brace_depth = 0usize;

    for ch in line.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        if brace_depth > 0 {
            cur.push(ch);
            if ch == '{' {
                brace_depth += 1;
            } else if ch == '}' {
                brace_depth -= 1;
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            cur.push(ch);
            continue;
        }
        if ch == '{' {
            brace_depth = 1;
            cur.push(ch);
            continue;
        }
        if ch.is_ascii_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            continue;
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}
