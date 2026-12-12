// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! SPICE instance `format=` string and `@token` expander (`@name`, `@pinlist`,
//! `@@pin`, `@#n:attr`, `@spiceprefix`, `@savecurrent`, and vectorized instances).

use std::borrow::Cow;
use std::collections::BTreeSet;

use ferroschem_core::{
    EvalContext, InlineEvaluator, Instance, Pin, Properties, Symbol, instance_schematic_ref,
    is_generator_ref, parse_template_props, sim_pin_order, static_symbol_ref,
};

use crate::NetlistError;
use crate::bus::{expand_label, map_pin_bus_to_instances};
use crate::connectivity::{ConnectivityDiagnostic, ConnectivityGraph};
use crate::expr::eval_expr;

/// Maximum depth for recursive `@token` / `%token` expansion inside property values.
const MAX_TOKEN_RECURSION: usize = 8;

/// Evaluate `text` through `evaluator` when `evaluator` is `Some` and `needs_eval(text)`.
///
/// In non-strict mode, evaluation errors record a [`ConnectivityDiagnostic::ScriptEvalError`]
/// and return `text` unchanged so users still see the full netlist alongside the diagnostic.
#[allow(clippy::too_many_arguments)]
pub(crate) fn eval_inline_if_needed<'e>(
    text: &str,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    instance_index: usize,
    instance: Option<&Instance>,
    symbol: Option<&Symbol>,
    schematic_name: &str,
    hier_path: &str,
    strict_scripts: bool,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<String, NetlistError> {
    let Some(eval) = evaluator else {
        return Ok(text.to_owned());
    };
    if !eval.needs_eval(text) {
        return Ok(text.to_owned());
    }
    let ctx = EvalContext {
        instance,
        symbol,
        schematic_name: Some(schematic_name),
        hier_path,
    };
    match eval.eval_inline(text, &ctx) {
        Ok(out) => Ok(out),
        Err(message) => {
            if strict_scripts {
                return Err(NetlistError::ScriptEval(message));
            }
            diagnostics.push(ConnectivityDiagnostic::ScriptEvalError {
                instance_index,
                instance_name: instance.and_then(|i| i.instance_name().map(str::to_owned)),
                expr: text.to_owned(),
                message,
            });
            Ok(text.to_owned())
        }
    }
}

/// Return `true` when `spice_ignore` is truthy (`"true"` or `"1"`) on `inst`, its
/// symbol template defaults, or `sym`.
#[must_use]
pub fn is_spice_ignored(inst: &Instance, sym: &Symbol, template_props: &Properties) -> bool {
    resolve_prop(inst, sym, template_props, "spice_ignore").is_some_and(is_truthy)
}

/// Evaluate `spice_ignore` with an optional [`InlineEvaluator`] (supporting
/// `spice_ignore="tcleval([if ...])"`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn is_spice_ignored_with_eval<'e>(
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    template_props: &Properties,
    schematic_name: &str,
    hier_path: &str,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    strict_scripts: bool,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<bool, NetlistError> {
    let Some(raw) = resolve_prop(inst, sym, template_props, "spice_ignore") else {
        return Ok(false);
    };
    let evaluated = eval_inline_if_needed(
        raw,
        evaluator,
        instance_index,
        Some(inst),
        Some(sym),
        schematic_name,
        hier_path,
        strict_scripts,
        diagnostics,
    )?;
    Ok(is_truthy(&evaluated))
}

/// Return `true` when a symbol [`Pin`] has `spice_ignore=true` (or `1`).
#[must_use]
pub fn is_pin_spice_ignored(pin: &Pin) -> bool {
    pin.props.get("spice_ignore").is_some_and(is_truthy)
}

/// Extract the cell stem name from a symbol or schematic path (e.g. `"devices/res.sym"` -> `"res"`).
#[must_use]
pub fn symbol_cell_name(symbol_ref: &str) -> &str {
    let base = basename(symbol_ref);
    for ext in [".sym", ".fsym", ".sch", ".fsch"] {
        if let Some(stem) = base.strip_suffix(ext) {
            return stem;
        }
    }
    base
}

/// The symbol reference an instance is netlisted under: its symbol, or, when the instance
/// has its own `schematic=`, that name with `.sym`, as xschem does. Two instances of one
/// symbol with different contents must not share one subcircuit.
#[must_use]
pub fn instance_symbol_ref(inst: &Instance) -> Cow<'_, str> {
    let Some(sheet) = instance_schematic_ref(&inst.symbol, &inst.props) else {
        return Cow::Borrowed(static_symbol_ref(&inst.symbol));
    };
    if is_generator_ref(&sheet) {
        // `gen.tcl(buf,4)` is the cell `gen_tcl_buf_4`.
        let mut cell = String::new();
        for part in basename(&sheet)
            .split(['.', '(', ')', ','])
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            if !cell.is_empty() {
                cell.push('_');
            }
            cell.push_str(part);
        }
        return Cow::Owned(cell);
    }
    let base = basename(&sheet);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    if stem.is_empty() || stem.contains(char::is_whitespace) || stem.contains(['(', '[', '{']) {
        return Cow::Borrowed(&inst.symbol);
    }
    Cow::Owned(format!("{stem}.sym"))
}

/// Return default subcircuit parameter `(key, value)` pairs from `sym.props["template"]`,
/// excluding `"name"`, `"model"`, `"spiceprefix"`, `"m"`, and any parameter names listed in
/// `sym.props["extra"]`.
#[must_use]
pub fn subcircuit_default_params(sym: &Symbol) -> Vec<(String, String)> {
    let template_props = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();
    let extra_keys: BTreeSet<&str> = sym
        .props
        .get("extra")
        .map(|s| s.split_whitespace().collect())
        .unwrap_or_default();

    let mut out = Vec::new();
    for (k, v) in template_props.iter() {
        if matches!(k, "name" | "model" | "spiceprefix" | "m")
            || extra_keys.contains(k)
            || v.is_empty()
        {
            continue;
        }
        out.push((k.to_owned(), v.to_owned()));
    }
    out
}

/// Extract ordered `.subckt` port names for `sym` from its `format` (or `lvs_format` when
/// `lvs_netlist` is true), including `@pinlist`, `@@pin`, `@#n`, and trailing extra node tokens
/// (such as `@VCCPIN @VSSPIN`), matching `reference/xschem/src/token.c::print_spice_subckt_nodes`.
#[must_use]
pub fn subcircuit_port_names(sym: &Symbol, lvs_netlist: bool) -> Vec<String> {
    let fmt = if lvs_netlist {
        sym.props
            .get("lvs_format")
            .or_else(|| sym.props.get("format"))
    } else {
        sym.props.get("format")
    };

    let mut ports = Vec::new();
    if let Some(format_str) = fmt {
        let mut chars = format_str.char_indices().peekable();
        while let Some((idx, ch)) = chars.next() {
            if ch == '\\' {
                chars.next();
                continue;
            }
            if ch != '@' && ch != '%' {
                continue;
            }

            let mut token_end = idx + ch.len_utf8();
            let mut paren_depth = 0usize;
            let mut followed_by_boundary = false;

            while let Some(&(next_idx, next_ch)) = chars.peek() {
                if next_ch == '\\' {
                    chars.next();
                    break;
                }
                if next_ch == '(' {
                    paren_depth += 1;
                    token_end = next_idx + 1;
                    chars.next();
                    continue;
                }
                if next_ch == ')' {
                    if paren_depth == 0 {
                        break;
                    }
                    paren_depth -= 1;
                    token_end = next_idx + 1;
                    chars.next();
                    continue;
                }
                if paren_depth == 0 {
                    let is_second_at = token_end == idx + ch.len_utf8() && next_ch == '@';
                    // `@@A[3:0]` names a bus pin.
                    let in_bus_pin = format_str
                        .get(idx..next_idx)
                        .is_some_and(|t| t.starts_with("@@") && !t.ends_with(']'))
                        && matches!(next_ch, '[' | ']' | ',' | '.' | '*' | '-');
                    let is_token_char = next_ch.is_ascii_alphanumeric()
                        || matches!(next_ch, '_' | '#' | ':')
                        || in_bus_pin;
                    if !is_second_at && !is_token_char {
                        followed_by_boundary = next_ch.is_ascii_whitespace()
                            || next_ch == '@'
                            || next_ch == '%'
                            || next_ch == ';';
                        break;
                    }
                }
                token_end = next_idx + next_ch.len_utf8();
                chars.next();
            }
            if chars.peek().is_none() {
                followed_by_boundary = true;
            }

            let raw_token = format_str.get(idx..token_end).unwrap_or("");
            let Some(name) = raw_token.get(1..) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            match name {
                "spiceprefix" | "name" => {}
                "symname" | "model" => break,
                "pinlist" => append_all_symbol_pins(sym, &mut ports),
                _ if name.starts_with('@') => {
                    let pin_name = name.get(1..).unwrap_or("");
                    if let Some(pin) = sym
                        .pins
                        .iter()
                        .find(|p| p.name == pin_name && !is_pin_spice_ignored(p))
                    {
                        append_expanded_signal(&pin.name, &mut ports);
                    }
                }
                _ if name.starts_with('#') => {
                    let pin_expr = name.get(1..).unwrap_or("");
                    let pin_ref = pin_expr.split(':').next().unwrap_or(pin_expr);
                    let pin = if let Ok(pidx) = pin_ref.parse::<usize>() {
                        pin_at(sym, pidx).and_then(|i| sym.pins.get(i))
                    } else {
                        sym.pins.iter().find(|p| p.name == pin_ref)
                    };
                    if let Some(p) = pin
                        && !is_pin_spice_ignored(p)
                    {
                        append_expanded_signal(&p.name, &mut ports);
                    }
                }
                _ if followed_by_boundary => {
                    append_expanded_signal(name, &mut ports);
                }
                _ => {}
            }
        }
    }

    if ports.is_empty() && fmt.is_none() {
        append_all_symbol_pins(sym, &mut ports);
        if let Some(extra) = sym.props.get("extra") {
            for tok in extra.split_whitespace() {
                append_expanded_signal(tok, &mut ports);
            }
        }
    }

    ports
}

/// The pin that `@#n` means: the numbering follows the order of the netlist.
fn pin_at(sym: &Symbol, number: usize) -> Option<usize> {
    sim_pin_order(sym.pins.iter().map(|p| &p.props))
        .get(number)
        .copied()
}

fn append_all_symbol_pins(sym: &Symbol, out: &mut Vec<String>) {
    let mut seen_pins = BTreeSet::new();
    for index in sim_pin_order(sym.pins.iter().map(|p| &p.props)) {
        let Some(pin) = sym.pins.get(index) else {
            continue;
        };
        if is_pin_spice_ignored(pin) || !seen_pins.insert(pin.name.as_str()) {
            continue;
        }
        append_expanded_signal(&pin.name, out);
    }
}

fn append_expanded_signal(raw: &str, out: &mut Vec<String>) {
    match expand_label(raw) {
        Ok(exp) if !exp.is_empty() => out.extend(exp.items),
        _ => {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_owned());
            }
        }
    }
}

/// Ordered port names of the `.subckt <cell_name> <p1> <p2> ...` line in `sym_def`, up to the
/// parameters. Continuation lines count.
#[must_use]
pub fn extract_sym_def_subckt_ports(sym_def: &str, cell_name: &str) -> Option<Vec<String>> {
    let mut lines = sym_def.lines();
    while let Some(line) = lines.next() {
        let mut parts = line.split_whitespace();
        if !parts
            .next()
            .is_some_and(|kw| kw.eq_ignore_ascii_case(".subckt"))
            || !parts.next().is_some_and(|name| {
                name.eq_ignore_ascii_case(cell_name) || name.eq_ignore_ascii_case("@symname")
            })
        {
            continue;
        }
        let mut words: Vec<&str> = parts.collect();
        for more in lines.by_ref() {
            match more.trim_start().strip_prefix('+') {
                Some(rest) => words.extend(rest.split_whitespace()),
                None if more.trim_start().starts_with('*') => {}
                None => break,
            }
        }
        let mut ports: Vec<String> = Vec::new();
        for word in words {
            if word.starts_with(['*', ';']) || word.eq_ignore_ascii_case("params:") {
                break;
            }
            if word.contains('=') {
                // `w = 1` leaves the name of the parameter behind.
                if word.starts_with('=') {
                    ports.pop();
                }
                break;
            }
            ports.push(word.to_owned());
        }
        return Some(ports);
    }
    None
}

/// The file of a definition that is only `.include <file>`.
fn included_file(sym_def: &str) -> Option<&str> {
    let line = sym_def.trim();
    let (keyword, file) = line.split_once(char::is_whitespace)?;
    (keyword.eq_ignore_ascii_case(".include") && !file.trim().contains('\n'))
        .then(|| file.trim().trim_matches(['"', '\'']))
        .filter(|f| !f.is_empty())
}

/// Expand `inst` into zero or more SPICE lines using `format=` (or default subcircuit
/// format `"@name @pinlist @symname"`), handling vectorized instances like `R5[3:0]`.
pub fn format_spice_instance(
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    spiceprefix_enabled: bool,
) -> Result<Vec<String>, NetlistError> {
    let mut ignored = Vec::new();
    format_spice_instance_with_evaluator(
        instance_index,
        inst,
        sym,
        graph,
        schematic_name,
        spiceprefix_enabled,
        "",
        None,
        false,
        &mut ignored,
    )
}

/// Ambient LVS & parent-hierarchy flags passed when formatting SPICE instances.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SpiceFormatEnv<'a> {
    pub(crate) lvs_netlist: bool,
    pub(crate) lvs_ignore: bool,
    pub(crate) parent_inst_props: Option<&'a Properties>,
    pub(crate) parent_template_props: Option<&'a Properties>,
}

/// Expand `inst` into zero or more SPICE lines, running any inline expression
/// (such as `tcleval(...)`) through `evaluator` after `@token` substitution.
#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_spice_instance_with_evaluator<'e>(
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    spiceprefix_enabled: bool,
    hier_path: &str,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    strict_scripts: bool,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<String>, NetlistError> {
    format_spice_instance_inner(
        true,
        instance_index,
        inst,
        sym,
        graph,
        schematic_name,
        spiceprefix_enabled,
        hier_path,
        SpiceFormatEnv::default(),
        evaluator,
        strict_scripts,
        diagnostics,
    )
}

/// Same as [`format_spice_instance_with_evaluator`], when the caller has already
/// checked [`is_spice_ignored_with_eval`], with explicit [`SpiceFormatEnv`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_spice_instance_already_checked<'e>(
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    spiceprefix_enabled: bool,
    hier_path: &str,
    env: SpiceFormatEnv<'_>,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    strict_scripts: bool,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<String>, NetlistError> {
    format_spice_instance_inner(
        false,
        instance_index,
        inst,
        sym,
        graph,
        schematic_name,
        spiceprefix_enabled,
        hier_path,
        env,
        evaluator,
        strict_scripts,
        diagnostics,
    )
}

#[allow(clippy::too_many_arguments)]
fn format_spice_instance_inner<'e>(
    check_ignore: bool,
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    spiceprefix_enabled: bool,
    hier_path: &str,
    env: SpiceFormatEnv<'_>,
    mut evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    strict_scripts: bool,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<String>, NetlistError> {
    let template_props = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();

    if check_ignore
        && is_spice_ignored_with_eval(
            instance_index,
            inst,
            sym,
            &template_props,
            schematic_name,
            hier_path,
            evaluator.as_deref_mut(),
            strict_scripts,
            diagnostics,
        )?
    {
        return Ok(Vec::new());
    }

    let sym_type = sym.props.get("type").map(str::trim);
    let raw_format = if env.lvs_netlist {
        inst.props
            .get("lvs_format")
            .or_else(|| sym.props.get("lvs_format"))
            .or_else(|| inst.props.get("format"))
            .or_else(|| sym.props.get("format"))
    } else {
        inst.props.get("format").or_else(|| sym.props.get("format"))
    }
    .or(if sym_type == Some("subcircuit") {
        Some("@name @pinlist @symname")
    } else {
        None
    });
    let Some(format_str) = raw_format else {
        return Ok(Vec::new());
    };
    if format_str.trim().is_empty() {
        return Ok(Vec::new());
    }

    let raw_name = inst
        .instance_name()
        .or_else(|| template_props.get("name"))
        .unwrap_or("");
    let inst_names = if raw_name.trim().is_empty() {
        vec![String::new()]
    } else {
        match expand_label(raw_name) {
            Ok(exp) if !exp.is_empty() => exp.items,
            Ok(_) | Err(_) => vec![raw_name.to_owned()],
        }
    };
    let elem_count = inst_names.len();

    let mut pin_signals: Vec<Option<Vec<Vec<String>>>> = Vec::with_capacity(sym.pins.len());
    for (pin_index, pin) in sym.pins.iter().enumerate() {
        if is_pin_spice_ignored(pin) {
            pin_signals.push(None);
            continue;
        }
        let raw_net = graph
            .net_for_pin(instance_index, pin_index)
            .unwrap_or("unconn");
        let resolved_pin_name = resolve_symbolic_pin_expr(&pin.name, inst, &template_props, env);
        let per_elem = distribute_pin_nets(
            raw_name,
            &resolved_pin_name,
            raw_net,
            elem_count,
            diagnostics,
        )?;
        pin_signals.push(Some(per_elem));
    }

    let sym_def_raw = inst
        .props
        .get("spice_sym_def")
        .or_else(|| sym.props.get("spice_sym_def"))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let symbol_ref = instance_symbol_ref(inst);
    let model_or_cell = resolve_prop(inst, sym, &template_props, "model")
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| symbol_cell_name(&symbol_ref));
    let ports_of = |text: &str| {
        extract_sym_def_subckt_ports(text, model_or_cell)
            .or_else(|| extract_sym_def_subckt_ports(text, symbol_cell_name(&symbol_ref)))
    };
    let mut sym_def_ports = sym_def_raw.and_then(ports_of);
    if sym_def_ports.is_none()
        && let Some(def) = sym_def_raw
        && def.to_ascii_lowercase().contains(".include")
    {
        // The pins of the instance must follow the order of the file, not of the symbol.
        let expanded = expand_spice_attr_with_eval(
            def,
            instance_index,
            inst,
            sym,
            graph,
            schematic_name,
            spiceprefix_enabled,
            hier_path,
            evaluator.as_deref_mut(),
            strict_scripts,
            diagnostics,
        )?;
        if let Some(file) = included_file(&expanded) {
            sym_def_ports = evaluator
                .as_deref_mut()
                .and_then(|e| e.read_include(file))
                .and_then(|text| ports_of(&text));
            if sym_def_ports.is_none() {
                diagnostics.push(ConnectivityDiagnostic::ScriptEvalError {
                    instance_index,
                    instance_name: inst.instance_name().map(str::to_owned),
                    expr: expanded.trim().to_owned(),
                    message: format!(
                        "no `.subckt {model_or_cell}` could be read there, so the order of the pins is not checked"
                    ),
                });
            }
        }
    }

    let is_netlist_cmd = sym_type == Some("netlist_commands");
    let mut lines = Vec::new();
    for (elem_idx, scalar_name) in inst_names.iter().enumerate() {
        let ctx = FormatContext {
            instance_index,
            inst,
            sym,
            template_props: &template_props,
            graph,
            schematic_name,
            spiceprefix_enabled,
            scalar_name,
            elem_idx,
            pin_signals: &pin_signals,
            env,
            sym_def_ports: sym_def_ports.as_deref(),
        };
        let mut expanded = expand_format_string(format_str, &ctx);
        expanded = eval_inline_if_needed(
            &expanded,
            evaluator.as_deref_mut(),
            instance_index,
            Some(inst),
            Some(sym),
            schematic_name,
            hier_path,
            strict_scripts,
            diagnostics,
        )?;
        if is_netlist_cmd {
            push_raw_nonempty_lines(&expanded, &mut lines);
        } else {
            expanded = eval_expr(&expanded);
            push_normalized_lines(&expanded, elem_idx, &mut lines);
        }
    }

    Ok(lines)
}

/// Expand `@token` references inside an attribute string (such as `device_model`).
#[must_use]
pub fn expand_spice_attr(
    input: &str,
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    spiceprefix_enabled: bool,
) -> String {
    let mut ignored = Vec::new();
    expand_spice_attr_with_eval(
        input,
        instance_index,
        inst,
        sym,
        graph,
        schematic_name,
        spiceprefix_enabled,
        "",
        None,
        false,
        &mut ignored,
    )
    .unwrap_or_else(|_| input.to_owned())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_spice_attr_with_eval<'e>(
    input: &str,
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    spiceprefix_enabled: bool,
    hier_path: &str,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    strict_scripts: bool,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<String, NetlistError> {
    let template_props = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();
    let scalar_name = inst
        .instance_name()
        .or_else(|| template_props.get("name"))
        .unwrap_or("");
    let empty_pins: Vec<Option<Vec<Vec<String>>>> = Vec::new();
    let ctx = FormatContext {
        instance_index,
        inst,
        sym,
        template_props: &template_props,
        graph,
        schematic_name,
        spiceprefix_enabled,
        scalar_name,
        elem_idx: 0,
        pin_signals: &empty_pins,
        env: SpiceFormatEnv::default(),
        sym_def_ports: None,
    };
    let expanded = expand_format_string(input, &ctx);
    let evaluated = eval_inline_if_needed(
        &expanded,
        evaluator,
        instance_index,
        Some(inst),
        Some(sym),
        schematic_name,
        hier_path,
        strict_scripts,
        diagnostics,
    )?;
    Ok(eval_expr(&evaluated))
}

fn resolve_symbolic_pin_expr(
    pin_name: &str,
    inst: &Instance,
    template_props: &Properties,
    env: SpiceFormatEnv<'_>,
) -> String {
    if expand_label(pin_name).is_ok() {
        return pin_name.to_owned();
    }
    let Some(open_idx) = pin_name.find('[') else {
        return pin_name.to_owned();
    };
    let Some(close_rel) = pin_name.get(open_idx + 1..).and_then(|s| s.rfind(']')) else {
        return pin_name.to_owned();
    };
    let close_idx = open_idx + 1 + close_rel;
    let prefix = pin_name.get(..open_idx).unwrap_or("");
    let inner = pin_name.get(open_idx + 1..close_idx).unwrap_or("");
    let suffix = pin_name.get(close_idx + 1..).unwrap_or("");

    let (sep, parts): (&str, Vec<&str>) = if inner.contains("..") {
        ("..", inner.split("..").collect())
    } else if inner.contains(':') {
        (":", inner.split(':').collect())
    } else {
        return pin_name.to_owned();
    };
    if parts.len() != 2 && parts.len() != 3 {
        return pin_name.to_owned();
    }

    let mut evaluated_parts = Vec::with_capacity(parts.len());
    for part in parts {
        let Some(val) = eval_symbolic_bound(part, inst, template_props, env) else {
            return pin_name.to_owned();
        };
        evaluated_parts.push(val.to_string());
    }
    format!("{prefix}[{}]{suffix}", evaluated_parts.join(sep))
}

fn eval_symbolic_bound(
    expr: &str,
    inst: &Instance,
    template_props: &Properties,
    env: SpiceFormatEnv<'_>,
) -> Option<isize> {
    let mut substituted = String::with_capacity(expr.len());
    let mut chars = expr.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if ch.is_ascii_alphabetic() || ch == '_' {
            let mut end = idx + ch.len_utf8();
            while let Some(&(nidx, nch)) = chars.peek() {
                if nch.is_ascii_alphanumeric() || nch == '_' {
                    end = nidx + nch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            let ident = expr.get(idx..end).unwrap_or("");
            let raw_val = inst
                .props
                .get(ident)
                .or_else(|| template_props.get(ident))
                .or_else(|| env.parent_inst_props.and_then(|p| p.get(ident)))
                .or_else(|| env.parent_template_props.and_then(|p| p.get(ident)))?;
            let num = raw_val.trim().parse::<isize>().ok()?;
            substituted.push_str(&num.to_string());
        } else {
            substituted.push(ch);
        }
    }
    parse_bound_add_sub(substituted.trim(), 0)
        .filter(|(_, rest)| rest.trim().is_empty())
        .map(|(v, _)| v)
}

fn parse_bound_add_sub(input: &str, depth: usize) -> Option<(isize, &str)> {
    if depth > 16 {
        return None;
    }
    let (mut lhs, mut rest) = parse_bound_mul_div(input, depth + 1)?;
    loop {
        let trimmed = rest.trim_start();
        if let Some(after) = trimmed.strip_prefix('+') {
            let (rhs, next) = parse_bound_mul_div(after, depth + 1)?;
            lhs = lhs.checked_add(rhs)?;
            rest = next;
        } else if let Some(after) = trimmed.strip_prefix('-') {
            let (rhs, next) = parse_bound_mul_div(after, depth + 1)?;
            lhs = lhs.checked_sub(rhs)?;
            rest = next;
        } else {
            break;
        }
    }
    Some((lhs, rest))
}

fn parse_bound_mul_div(input: &str, depth: usize) -> Option<(isize, &str)> {
    let (mut lhs, mut rest) = parse_bound_atom(input, depth + 1)?;
    loop {
        let trimmed = rest.trim_start();
        if let Some(after) = trimmed.strip_prefix('*') {
            let (rhs, next) = parse_bound_atom(after, depth + 1)?;
            lhs = lhs.checked_mul(rhs)?;
            rest = next;
        } else if let Some(after) = trimmed.strip_prefix('/') {
            let (rhs, next) = parse_bound_atom(after, depth + 1)?;
            if rhs == 0 {
                return None;
            }
            lhs = lhs.checked_div(rhs)?;
            rest = next;
        } else {
            break;
        }
    }
    Some((lhs, rest))
}

fn parse_bound_atom(input: &str, depth: usize) -> Option<(isize, &str)> {
    if depth > 16 {
        return None;
    }
    let trimmed = input.trim_start();
    if let Some(after) = trimmed.strip_prefix('-') {
        let (v, rest) = parse_bound_atom(after, depth + 1)?;
        return Some((v.checked_neg()?, rest));
    }
    if let Some(after) = trimmed.strip_prefix('(') {
        let (v, rest) = parse_bound_add_sub(after, depth + 1)?;
        let close = rest.trim_start().strip_prefix(')')?;
        return Some((v, close));
    }
    let len = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    if len == 0 {
        return None;
    }
    let val = trimmed.get(..len)?.parse::<isize>().ok()?;
    Some((val, trimmed.get(len..).unwrap_or("")))
}

fn distribute_pin_nets(
    inst_name_expr: &str,
    pin_name_expr: &str,
    raw_net: &str,
    elem_count: usize,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<Vec<String>>, NetlistError> {
    let net_items = match expand_label(raw_net) {
        Ok(exp) if !exp.is_empty() => exp.items,
        _ => vec![raw_net.to_owned()],
    };

    match expand_label(pin_name_expr) {
        Ok(pin_exp) if !pin_exp.is_empty() => {
            let pin_width = pin_exp.items.len();
            if elem_count == 1 && pin_width == 1 && net_items.len() > 1 {
                return Ok(vec![net_items]);
            }
            let mapped = map_pin_bus_to_instances(
                if inst_name_expr.trim().is_empty() {
                    "inst"
                } else {
                    inst_name_expr
                },
                pin_name_expr,
                raw_net,
            )?;
            Ok(mapped.into_iter().map(|m| m.signals).collect())
        }
        // Unresolved symbolic pin range (e.g. `A[max:0]`, `DOUT[width-1:0]`): emit a diagnostic
        // and pass connected net bits directly instead of hard-failing, matching HDL netlisters.
        Err(err) => {
            diagnostics.push(ConnectivityDiagnostic::InvalidBusLabel {
                net: pin_name_expr.to_owned(),
                message: err.to_string(),
            });
            if elem_count <= 1 {
                return Ok(vec![net_items]);
            }
            let mut per_elem = Vec::with_capacity(elem_count);
            for idx in 0..elem_count {
                let sig = net_items
                    .get(idx % net_items.len().max(1))
                    .cloned()
                    .unwrap_or_else(|| raw_net.to_owned());
                per_elem.push(vec![sig]);
            }
            Ok(per_elem)
        }
        Ok(_) => Ok(vec![vec![raw_net.to_owned()]; elem_count]),
    }
}

struct FormatContext<'a> {
    instance_index: usize,
    inst: &'a Instance,
    sym: &'a Symbol,
    template_props: &'a Properties,
    graph: &'a ConnectivityGraph,
    schematic_name: &'a str,
    spiceprefix_enabled: bool,
    scalar_name: &'a str,
    elem_idx: usize,
    pin_signals: &'a [Option<Vec<Vec<String>>>],
    env: SpiceFormatEnv<'a>,
    sym_def_ports: Option<&'a [String]>,
}

fn expand_format_string(input: &str, ctx: &FormatContext<'_>) -> String {
    let mut active_tokens = Vec::new();
    expand_format_string_inner(input, ctx, 0, &mut active_tokens)
}

fn expand_format_string_inner(
    input: &str,
    ctx: &FormatContext<'_>,
    depth: usize,
    active_tokens: &mut Vec<String>,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                // A backslash at the end of a line joins it with the next one.
                Some((_, '\n')) => out.push(' '),
                Some((_, next_ch)) => out.push(next_ch),
                None => {}
            }
            continue;
        }
        if ch != '@' && ch != '%' {
            out.push(ch);
            continue;
        }

        let mut token_end = idx + ch.len_utf8();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut consumed_delim = false;
        let is_double_at = ch == '@'
            && input
                .get(idx + 1..)
                .is_some_and(|rest| rest.starts_with('@'));

        while let Some(&(next_idx, next_ch)) = chars.peek() {
            if next_ch == '\\' {
                chars.next();
                consumed_delim = true;
                break;
            }
            if next_ch == '(' {
                paren_depth += 1;
                token_end = next_idx + 1;
                chars.next();
                continue;
            }
            if next_ch == ')' {
                if paren_depth == 0 {
                    break;
                }
                paren_depth -= 1;
                token_end = next_idx + 1;
                chars.next();
                continue;
            }
            if paren_depth == 0 {
                if is_double_at && next_ch == '[' {
                    bracket_depth += 1;
                    token_end = next_idx + 1;
                    chars.next();
                    continue;
                }
                if bracket_depth > 0 {
                    if next_ch == ']' {
                        bracket_depth -= 1;
                        token_end = next_idx + 1;
                        chars.next();
                        if bracket_depth == 0 {
                            break;
                        }
                        continue;
                    }
                    let is_bracket_char = next_ch.is_ascii_alphanumeric()
                        || matches!(next_ch, '_' | ':' | '-' | '+' | '*' | ',' | '.' | ' ');
                    if !is_bracket_char {
                        break;
                    }
                    token_end = next_idx + next_ch.len_utf8();
                    chars.next();
                    continue;
                }
                let is_second_at = token_end == idx + ch.len_utf8() && next_ch == '@';
                let is_token_char =
                    next_ch.is_ascii_alphanumeric() || matches!(next_ch, '_' | '#' | ':');
                if !is_second_at && !is_token_char {
                    break;
                }
            }
            token_end = next_idx + next_ch.len_utf8();
            chars.next();
        }

        let raw_token = input.get(idx..token_end).unwrap_or("");
        if raw_token.len() == 1 && !consumed_delim {
            out.push(ch);
            continue;
        }
        let name = raw_token.get(1..).unwrap_or("");
        if depth > 0 && is_plain_text(ch, name, input == raw_token, ctx) {
            out.push_str(raw_token);
            if consumed_delim {
                out.push('\\');
            }
            continue;
        }
        resolve_spice_token(ch, name, ctx, depth, active_tokens, &mut out);
    }

    out
}

/// Inside a value only the names that this instance or the netlister knows are tokens. The rest
/// is text: `@m1[id]` belongs to the simulator and `600@100` is a ferrite bead. A value that is
/// nothing but an unknown token (`model=@modn`) is a parameter nobody has given, so it is empty.
fn is_plain_text(prefix: char, name: &str, alone: bool, ctx: &FormatContext<'_>) -> bool {
    let is_command = ctx.sym.props.get("type").map(str::trim) == Some("netlist_commands");
    (is_command || (prefix == '@' && !alone))
        && !matches!(
            name,
            "name"
                | "pinlist"
                | "savecurrent"
                | "lvs_ignore"
                | "spiceprefix"
                | "symname"
                | "symname_ext"
                | "schname"
                | "schname_ext"
                | "index"
                | "path"
        )
        && !name.starts_with(['@', '#'])
        && resolve_prop_for_depth(ctx, name, 1).is_none()
}

fn resolve_spice_token(
    prefix: char,
    name: &str,
    ctx: &FormatContext<'_>,
    depth: usize,
    active_tokens: &mut Vec<String>,
    out: &mut String,
) {
    match name {
        "name" => {
            out.push_str(ctx.scalar_name);
            return;
        }
        "pinlist" => {
            emit_pinlist(ctx, out);
            return;
        }
        "savecurrent" => {
            if resolve_prop(ctx.inst, ctx.sym, ctx.template_props, "savecurrent")
                .is_some_and(is_truthy)
                && !ctx.scalar_name.is_empty()
            {
                out.push_str("\n.save i(");
                out.push_str(&ctx.scalar_name.to_ascii_lowercase());
                out.push(')');
            }
            return;
        }
        "lvs_ignore" => {
            out.push(if ctx.env.lvs_ignore { '1' } else { '0' });
            return;
        }
        "spiceprefix" => {
            if ctx.spiceprefix_enabled
                && let Some(prefix_val) =
                    resolve_prop(ctx.inst, ctx.sym, ctx.template_props, "spiceprefix")
            {
                out.push_str(prefix_val);
            }
            return;
        }
        "symname" => {
            out.push_str(symbol_cell_name(&instance_symbol_ref(ctx.inst)));
            return;
        }
        "symname_ext" => {
            out.push_str(basename(&instance_symbol_ref(ctx.inst)));
            return;
        }
        "schname" => {
            out.push_str(symbol_cell_name(ctx.schematic_name));
            return;
        }
        "schname_ext" => {
            out.push_str(basename(ctx.schematic_name));
            return;
        }
        "index" => {
            out.push_str(&ctx.instance_index.to_string());
            return;
        }
        _ => {}
    }

    if let Some(pin_name) = name.strip_prefix('@') {
        if let Some((pin_idx, _)) = ctx
            .sym
            .pins
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == pin_name && !is_pin_spice_ignored(p))
            && let Some(Some(per_elem)) = ctx.pin_signals.get(pin_idx)
            && let Some(signals) = per_elem.get(ctx.elem_idx)
        {
            out.push_str(&signals.join(" "));
        }
        return;
    }

    if let Some(pin_expr) = name.strip_prefix('#') {
        resolve_hash_pin_token(pin_expr, ctx, out);
        return;
    }

    if let Some(val) = resolve_prop_for_depth(ctx, name, depth) {
        if (val.contains('@') || val.contains('%'))
            && depth < MAX_TOKEN_RECURSION
            && !active_tokens.iter().any(|t| t == name)
        {
            active_tokens.push(name.to_owned());
            let nested = expand_format_string_inner(val, ctx, depth + 1, active_tokens);
            active_tokens.pop();
            out.push_str(&nested);
        } else {
            out.push_str(val);
        }
    } else if prefix == '%' {
        out.push_str(name);
    }
}

fn emit_pinlist(ctx: &FormatContext<'_>, out: &mut String) {
    if let Some(reordered) = try_reorder_pinlist_from_sym_def(ctx) {
        out.push_str(&reordered.join(" "));
        return;
    }

    let mut seen_pins = BTreeSet::new();
    let mut first = true;
    for pin_index in sim_pin_order(ctx.sym.pins.iter().map(|p| &p.props)) {
        let Some(pin) = ctx.sym.pins.get(pin_index) else {
            continue;
        };
        if is_pin_spice_ignored(pin) || !seen_pins.insert(pin.name.as_str()) {
            continue;
        }
        if let Some(Some(per_elem)) = ctx.pin_signals.get(pin_index)
            && let Some(signals) = per_elem.get(ctx.elem_idx)
        {
            for sig in signals {
                if !first {
                    out.push(' ');
                }
                out.push_str(sig);
                first = false;
            }
        }
    }
}

fn try_reorder_pinlist_from_sym_def(ctx: &FormatContext<'_>) -> Option<Vec<String>> {
    let target_ports = ctx.sym_def_ports?;
    let mut pin_map: Vec<(String, String)> = Vec::new();
    let mut seen_pins = BTreeSet::new();

    for (pin_index, pin) in ctx.sym.pins.iter().enumerate() {
        if is_pin_spice_ignored(pin) || !seen_pins.insert(pin.name.as_str()) {
            continue;
        }
        let expanded_pins = match expand_label(&pin.name) {
            Ok(exp) if !exp.is_empty() => exp.items,
            _ => vec![pin.name.clone()],
        };
        let signals = ctx
            .pin_signals
            .get(pin_index)
            .and_then(Option::as_ref)
            .and_then(|per_elem| per_elem.get(ctx.elem_idx))?;
        if expanded_pins.len() != signals.len() {
            return None;
        }
        for (pname, sig) in expanded_pins.into_iter().zip(signals.iter()) {
            pin_map.push((pname.to_ascii_lowercase(), sig.clone()));
        }
    }

    // Ports beyond the pins are supplies that the symbol adds by itself (`extra`).
    let target_ports = target_ports.get(..pin_map.len()).unwrap_or(target_ports);
    let mut ordered = Vec::with_capacity(target_ports.len());
    for port in target_ports {
        let lower = port.to_ascii_lowercase();
        let (_, net) = pin_map.iter().find(|(p, _)| *p == lower)?;
        ordered.push(net.clone());
    }
    Some(ordered)
}

fn resolve_prop_for_depth<'a>(
    ctx: &'a FormatContext<'a>,
    key: &str,
    depth: usize,
) -> Option<&'a str> {
    if key == "extra" {
        // On the symbol itself `extra` lists its additional pins. Only a value that the instance
        // or the template gives belongs in the line.
        return ctx
            .inst
            .props
            .get(key)
            .or_else(|| ctx.template_props.get(key));
    }
    if depth == 0 {
        resolve_prop(ctx.inst, ctx.sym, ctx.template_props, key)
    } else {
        ctx.inst
            .props
            .get(key)
            .or_else(|| ctx.env.parent_inst_props.and_then(|p| p.get(key)))
            .or_else(|| ctx.template_props.get(key))
            .or_else(|| ctx.sym.props.get(key))
            .or_else(|| ctx.env.parent_template_props.and_then(|p| p.get(key)))
    }
}

fn resolve_hash_pin_token(pin_expr: &str, ctx: &FormatContext<'_>, out: &mut String) {
    let (pin_ref, attr_opt) = match pin_expr.split_once(':') {
        Some((p, a)) => (p, Some(a)),
        None => (pin_expr, None),
    };

    let pin_idx = if let Ok(idx) = pin_ref.parse::<usize>() {
        pin_at(ctx.sym, idx)
    } else {
        ctx.sym.pins.iter().position(|p| p.name == pin_ref)
    };

    let Some(idx) = pin_idx else {
        return;
    };
    let Some(pin) = ctx.sym.pins.get(idx) else {
        return;
    };

    match attr_opt {
        None => {
            if !is_pin_spice_ignored(pin)
                && let Some(Some(per_elem)) = ctx.pin_signals.get(idx)
                && let Some(signals) = per_elem.get(ctx.elem_idx)
            {
                out.push_str(&signals.join(" "));
            }
        }
        Some("net_name") => {
            let net = ctx
                .graph
                .net_for_pin(ctx.instance_index, idx)
                .unwrap_or("?");
            out.push_str(net);
        }
        Some("name") => {
            out.push_str(&pin.name);
        }
        Some("pinnumber") => {
            let by_name = format!("pinnumber({})", pin.name);
            let by_idx = format!("pinnumber({idx})");
            if let Some(val) = ctx
                .inst
                .props
                .get(&by_name)
                .or_else(|| ctx.inst.props.get(&by_idx))
                .or_else(|| pin.props.get("pinnumber"))
            {
                out.push_str(val);
            }
        }
        Some(attr) => {
            if let Some(val) = pin.props.get(attr) {
                out.push_str(val);
            }
        }
    }
}

pub(crate) fn resolve_prop<'a>(
    inst: &'a Instance,
    sym: &'a Symbol,
    template_props: &'a Properties,
    key: &str,
) -> Option<&'a str> {
    inst.props
        .get(key)
        .or_else(|| template_props.get(key))
        .or_else(|| sym.props.get(key))
}

pub(crate) fn is_truthy(raw: &str) -> bool {
    let t = raw.trim();
    t.eq_ignore_ascii_case("true") || t == "1"
}

pub(crate) fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// `#MA#x14 ...` in a format is the device `MAx14`: a prefix for every name of a vector.
fn join_name_prefix(line: &str) -> Cow<'_, str> {
    if !line.contains('#') || line.starts_with('*') {
        return Cow::Borrowed(line);
    }
    let words: Vec<Cow<'_, str>> = line.split(' ').map(join_word_prefix).collect();
    Cow::Owned(words.join(" "))
}

fn join_word_prefix(line: &str) -> Cow<'_, str> {
    let is_word =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    match line.strip_prefix('#').and_then(|rest| rest.split_once('#')) {
        Some((prefix, name))
            if is_word(prefix)
                && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') =>
        {
            Cow::Owned(format!("{prefix}{name}"))
        }
        _ => Cow::Borrowed(line),
    }
}

/// The number in `?1` or `C=?1`, with the text before it. It says how many entries of the comma
/// separated list that follows belong to each element of a vector instance; `?-1` is all of them.
fn list_count(word: &str) -> Option<(&str, i64)> {
    let (head, count) = word.rsplit_once('?')?;
    if !(head.is_empty() || head.ends_with('=')) {
        return None;
    }
    Some((head, count.parse().ok()?))
}

/// Give element `elem` its entries of every list marked with `?N`, as `spice.awk` of xschem does.
fn share_out_lists(line: &str, elem: usize) -> Cow<'_, str> {
    if !line.contains('?') || line.starts_with('*') {
        return Cow::Borrowed(line);
    }
    let is_probe = line.starts_with('.');
    let mut out: Vec<String> = Vec::new();
    let mut words = line.split(' ');
    while let Some(word) = words.next() {
        let Some((head, count)) = list_count(word) else {
            out.push(word.to_owned());
            continue;
        };
        if is_probe {
            continue;
        }
        let list: Vec<&str> = words.next().unwrap_or("").split(',').collect();
        let count = usize::try_from(count)
            .unwrap_or(list.len())
            .min(MAX_LIST_SHARE);
        let picked: Vec<&str> = (0..count)
            .filter_map(|i| {
                let at = elem.checked_mul(count)?.checked_add(i)?;
                list.get(at % list.len()).copied()
            })
            .collect();
        out.push(format!("{head}{}", picked.join(" ")));
    }
    Cow::Owned(out.join(" "))
}

/// Most entries of a list that one element can take.
const MAX_LIST_SHARE: usize = 4096;

fn push_normalized_lines(expanded: &str, elem: usize, out: &mut Vec<String>) {
    for line in expanded.lines() {
        let mut normalized = String::with_capacity(line.len());
        let mut prev_space = true;
        for ch in line.chars() {
            if ch == ' ' || ch == '\t' {
                if !prev_space {
                    normalized.push(' ');
                    prev_space = true;
                }
            } else {
                normalized.push(ch);
                prev_space = false;
            }
        }
        let prefixed = join_name_prefix(normalized.trim_end());
        let shared = share_out_lists(prefixed.as_ref(), elem);
        let trimmed = shared.as_ref();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(save_lines) = normalize_save_or_print_line(trimmed) {
            out.extend(save_lines);
        } else {
            out.push(trimmed.to_owned());
        }
    }
}

fn normalize_save_or_print_line(line: &str) -> Option<Vec<String>> {
    let mut parts = line.splitn(2, char::is_whitespace);
    let directive = parts.next()?.trim();
    if !directive.eq_ignore_ascii_case(".save") && !directive.eq_ignore_ascii_case(".print") {
        return None;
    }
    let rest = parts.next()?.trim();
    let lower = rest.to_ascii_lowercase();
    if !lower.contains("v(") && !lower.contains("i(") {
        return None;
    }

    // If `.save` only lists `v(...)` / `i(...)` probe expressions, normalize spacing,
    // lowercase, and split any comma-separated bus signals into separate `.save` lines
    // matching `reference/xschem/src/spice.awk:267-285`.
    if directive.eq_ignore_ascii_case(".save")
        && let Some(split_probes) = try_split_save_probes(&lower)
    {
        return Some(split_probes);
    }

    // Fallback (e.g. `.print tran v( OUT )`): lowercase and strip whitespace inside parens.
    Some(vec![format!(
        "{} {}",
        directive.to_ascii_lowercase(),
        compact_paren_whitespace(&lower)
    )])
}

fn try_split_save_probes(lower_rest: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let bytes = lower_rest.as_bytes();
    while pos < bytes.len() {
        while pos < bytes.len() && bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let kind = match bytes.get(pos) {
            Some(b'v') if bytes.get(pos + 1) == Some(&b'(') => 'v',
            Some(b'i') if bytes.get(pos + 1) == Some(&b'(') => 'i',
            _ => return None,
        };
        let open_idx = pos + 1;
        let mut depth = 1usize;
        let mut cursor = open_idx + 1;
        while cursor < bytes.len() && depth > 0 {
            match bytes.get(cursor) {
                Some(b'(') => depth += 1,
                Some(b')') => depth -= 1,
                _ => {}
            }
            cursor += 1;
        }
        if depth != 0 {
            return None;
        }
        let inner = lower_rest.get(open_idx + 1..cursor - 1)?;
        for sig in inner.split(|c: char| c == ',' || c.is_ascii_whitespace()) {
            let clean = sig.trim();
            if !clean.is_empty() {
                out.push(format!(".save {kind}({clean})"));
            }
        }
        pos = cursor;
    }
    (!out.is_empty()).then_some(out)
}

fn compact_paren_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '(' {
            out.push('(');
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
        } else if ch.is_whitespace() {
            let next_is_close = chars.peek().copied() == Some(')');
            if !next_is_close {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn push_raw_nonempty_lines(expanded: &str, out: &mut Vec<String>) {
    let raw_lines: Vec<&str> = expanded.lines().collect();
    let Some(first) = raw_lines.iter().position(|l| !l.trim().is_empty()) else {
        return;
    };
    let Some(last) = raw_lines.iter().rposition(|l| !l.trim().is_empty()) else {
        return;
    };
    if let Some(slice) = raw_lines.get(first..=last) {
        for &line in slice {
            out.push(line.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{MemoryLibrary, PinDirection, Point, Rotation, Schematic, Wire};

    use super::*;
    use crate::connectivity::extract_connectivity;

    fn make_mos_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set("type", "pmos");
        sym.props.set(
            "format",
            "@spiceprefix@name @pinlist @model w=@w l=@l @extra m=@m",
        );
        sym.props.set(
            "template",
            "name=M1 model=pmos w=5u l=0.18u del=0 m=1 spiceprefix=",
        );
        for (idx, name) in ["d", "g", "s", "b"].iter().enumerate() {
            sym.pins.push(Pin::new(
                *name,
                PinDirection::InOut,
                Point::new(0.0, (idx as f64) * 10.0),
            ));
        }
        sym
    }

    fn make_res_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set("type", "resistor");
        sym.props.set("format", "@name @pinlist @value m=@m");
        sym.props.set("template", "name=R1 value=1k m=1");
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
        sym.pins
            .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
        sym
    }

    #[test]
    fn expands_mos_resistor_savecurrent_pin_tokens_and_spice_ignore() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        let mos = make_mos_symbol();
        let res = make_res_symbol();
        let mut amm = Symbol::default();
        amm.props.set("type", "ammeter");
        amm.props.set("format", "@name @pinlist 0 @savecurrent");
        amm.props
            .set("template", "name=Vmeas savecurrent=true spice_ignore=0");
        amm.pins.push(Pin::new(
            "plus",
            PinDirection::InOut,
            Point::new(0.0, -10.0),
        ));
        amm.pins.push(Pin::new(
            "minus",
            PinDirection::InOut,
            Point::new(0.0, 10.0),
        ));

        lib.insert_symbol("devices/pmos4.sym", mos.clone());
        lib.insert_symbol("devices/res.sym", res.clone());
        lib.insert_symbol("devices/ammeter.sym", amm.clone());

        let mut sch = Schematic::default();
        for (y, lab) in [(0.0, "D"), (10.0, "A"), (20.0, "VDD")] {
            let mut wp = Properties::new();
            wp.set("lab", lab);
            sch.wires.push(Wire {
                a: Point::new(0.0, y),
                b: Point::new(40.0, y),
                props: wp,
            });
        }
        let mut vdd_extra = Properties::new();
        vdd_extra.set("lab", "VDD");
        sch.wires.push(Wire {
            a: Point::new(0.0, 30.0),
            b: Point::new(40.0, 30.0),
            props: vdd_extra,
        });

        let mut m_props = Properties::new();
        m_props.set("name", "M2");
        m_props.set("model", "p");
        m_props.set("w", "WP");
        m_props.set("l", "LLP");
        sch.instances.push(Instance {
            symbol: "devices/pmos4.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: m_props,
            raw_text: None,
            embedded_symbol: None,
        });

        let mut a_props = Properties::new();
        a_props.set("name", "Vmeas");
        a_props.set("savecurrent", "true");
        sch.instances.push(Instance {
            symbol: "devices/ammeter.sym".into(),
            pos: Point::new(100.0, 10.0),
            rot: Rotation::Deg0,
            flip: false,
            props: a_props,
            raw_text: None,
            embedded_symbol: None,
        });

        let mut ig_props = Properties::new();
        ig_props.set("name", "Rskip");
        ig_props.set("spice_ignore", "true");
        sch.instances.push(Instance {
            symbol: "devices/res.sym".into(),
            pos: Point::new(200.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: ig_props,
            raw_text: None,
            embedded_symbol: None,
        });

        let graph = extract_connectivity(&sch, &lib)?;
        assert_eq!(
            format_spice_instance(0, &sch.instances[0], &mos, &graph, "top.sch", true)?,
            vec!["M2 D A VDD VDD p w=WP l=LLP m=1"]
        );
        assert_eq!(
            format_spice_instance(1, &sch.instances[1], &amm, &graph, "top.sch", true)?,
            vec!["Vmeas net1 net2 0", ".save i(vmeas)"]
        );
        assert!(
            format_spice_instance(2, &sch.instances[2], &res, &graph, "top.sch", true)?.is_empty()
        );
        Ok(())
    }

    #[test]
    fn expands_vectorized_instance_and_pin_tokens() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        let mut res = make_res_symbol();
        res.props.set("format", "@name @@P @#1:net_name @value");
        lib.insert_symbol("devices/res.sym", res.clone());

        let mut sch = Schematic::default();
        let mut wp1 = Properties::new();
        wp1.set("lab", "DATA[1:0]");
        sch.wires.push(Wire {
            a: Point::new(0.0, -30.0),
            b: Point::new(40.0, -30.0),
            props: wp1,
        });
        let mut wp2 = Properties::new();
        wp2.set("lab", "0");
        sch.wires.push(Wire {
            a: Point::new(0.0, 30.0),
            b: Point::new(40.0, 30.0),
            props: wp2,
        });

        let mut props = Properties::new();
        props.set("name", "R5[1:0]");
        props.set("value", "10k");
        sch.instances.push(Instance {
            symbol: "devices/res.sym".into(),
            pos: Point::new(20.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props,
            raw_text: None,
            embedded_symbol: None,
        });

        let graph = extract_connectivity(&sch, &lib)?;
        let lines = format_spice_instance(0, &sch.instances[0], &res, &graph, "top.sch", true)?;
        assert_eq!(lines, vec!["R5[1] DATA[1] 0 10k", "R5[0] DATA[0] 0 10k"]);
        Ok(())
    }

    #[test]
    fn pin_numbers_couplings_and_odd_names_reach_the_netlist() -> Result<(), NetlistError> {
        let mut clamp = Symbol::default();
        clamp.props.set("type", "diode");
        clamp
            .props
            .set("format", "@name @pinlist \\\n@value\n#D#@name @#0 0 dx");
        for (name, y, number) in [("vss", 0.0, "2"), ("vdd", 10.0, "1")] {
            let mut pin = Pin::new(name, PinDirection::InOut, Point::new(0.0, y));
            pin.props.set("sim_pinnumber", number);
            clamp.pins.push(pin);
        }
        let mut coupling = Symbol::default();
        coupling.props.set("type", "coupler");
        coupling.props.set("format", "@name @L1 @L2 ?1 @K @extra");
        coupling.props.set("extra", "VSSB"); // names a pin of the symbol, not a value for the line
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("clamp.sym", clamp);
        lib.insert_symbol("k.sym", coupling);
        let mut sch = Schematic::default();
        for (net, y) in [("gnd(0v)", 0.0), ("VDD", 10.0)] {
            let mut props = Properties::new();
            props.set("lab", net);
            sch.wires.push(Wire {
                a: Point::new(0.0, y),
                b: Point::new(-50.0, y),
                props,
            });
        }
        for (symbol, x, pairs) in [
            ("clamp.sym", 0.0, vec![("name", "X1"), ("value", "600@100")]),
            (
                "k.sym",
                500.0,
                vec![
                    ("name", "K[1:0]"),
                    ("L1", "La"),
                    ("L2", "Lb"),
                    ("K", "0.9,0.8"),
                ],
            ),
        ] {
            let mut props = Properties::new();
            for (k, v) in pairs {
                props.set(k, v);
            }
            sch.instances.push(Instance {
                symbol: symbol.into(),
                pos: Point::new(x, 0.0),
                rot: Rotation::Deg0,
                flip: false,
                props,
                raw_text: None,
                embedded_symbol: None,
            });
        }
        let text = crate::generate_spice(&sch, &lib, &crate::SpiceOptions::default())?.text;
        assert!(
            text.contains("X1 VDD gnd(0v) 600@100\nDX1 VDD 0 dx\n"),
            "{text}"
        );
        // `?1` hands out one value of the list to each element.
        assert!(text.contains("K[1] La Lb 0.9\nK[0] La Lb 0.8\n"), "{text}");
        Ok(())
    }

    #[test]
    fn pins_follow_the_included_file_and_simulator_names_survive() -> Result<(), NetlistError> {
        struct Files;
        impl InlineEvaluator for Files {
            fn needs_eval(&self, _input: &str) -> bool {
                false
            }
            fn eval_inline(&mut self, i: &str, _c: &EvalContext<'_>) -> Result<String, String> {
                Ok(i.to_owned())
            }
            fn read_include(&mut self, path: &str) -> Option<std::sync::Arc<str>> {
                (path == "/x/inv.spice")
                    .then(|| std::sync::Arc::from(".subckt inv VSS\n+ Y A w=1\n.ends\n"))
            }
        }
        let mut sym = Symbol::default();
        sym.props.set("type", "subcircuit");
        sym.props.set("format", "@name @pinlist @symname");
        for (i, name) in ["A", "Y", "VSS"].iter().enumerate() {
            let at = Point::new(0.0, 10.0 * i as f64);
            sym.pins.push(Pin::new(*name, PinDirection::InOut, at));
        }
        let mut code = Symbol::default();
        code.props.set("type", "netlist_commands");
        code.props.set("format", "@value");
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("inv.sym", sym);
        lib.insert_symbol("code.sym", code);
        let mut sch = Schematic::default();
        for (i, net) in ["in", "out", "gnd"].iter().enumerate() {
            let at = Point::new(0.0, 10.0 * i as f64);
            let mut props = Properties::new();
            props.set("lab", *net);
            let b = Point::new(-50.0, at.y);
            sch.wires.push(Wire { a: at, b, props });
        }
        for (symbol, props) in [
            (
                "inv.sym",
                [
                    ("name", "x1"),
                    ("spice_sym_def", ".include \"/x/inv.spice\""),
                ],
            ),
            (
                "code.sym",
                [("name", "S"), ("value", ".save @m.x1.xm1[gm] @schname")],
            ),
        ] {
            let mut p = Properties::new();
            for (k, v) in props {
                p.set(k, v);
            }
            sch.instances.push(Instance {
                symbol: symbol.into(),
                pos: Point::new(if symbol == "inv.sym" { 0.0 } else { 500.0 }, 0.0),
                rot: Rotation::Deg0,
                flip: false,
                props: p,
                raw_text: None,
                embedded_symbol: None,
            });
        }
        let options = crate::SpiceOptions {
            top_name: "tb.sch".to_owned(),
            ..crate::SpiceOptions::default()
        };
        let out = crate::generate_spice_with_evaluator(&sch, &lib, &options, Some(&mut Files))?;
        assert!(out.text.contains("x1 gnd out in inv\n"), "{}", out.text);
        assert!(
            out.text.contains(".save @m.x1.xm1[gm] tb\n"),
            "{}",
            out.text
        );
        Ok(())
    }

    struct MockInlineEval {
        fail_on: Option<&'static str>,
    }

    impl InlineEvaluator for MockInlineEval {
        fn needs_eval(&self, input: &str) -> bool {
            input.contains("tcleval(")
        }

        fn eval_inline(&mut self, input: &str, _ctx: &EvalContext<'_>) -> Result<String, String> {
            if let Some(needle) = self.fail_on
                && input.contains(needle)
            {
                return Err(format!("boom on {needle}"));
            }
            Ok(input
                .replace("tcleval(2k)", "2000")
                .replace("tcleval(IGNORE)", "true"))
        }
    }

    #[test]
    fn evaluates_inline_format_spice_ignore_and_strict_diagnostics() -> Result<(), NetlistError> {
        let mut res = make_res_symbol();
        res.props.set("format", "@name @pinlist tcleval(@value)");
        let graph = ConnectivityGraph::default();

        let mut p1 = Properties::new();
        p1.set("name", "R1");
        p1.set("value", "2k");
        let inst1 = Instance {
            symbol: "devices/res.sym".into(),
            pos: Point::default(),
            rot: Rotation::Deg0,
            flip: false,
            props: p1,
            raw_text: None,
            embedded_symbol: None,
        };

        let mut p2 = Properties::new();
        p2.set("name", "R2");
        p2.set("spice_ignore", "tcleval(IGNORE)");
        let inst2 = Instance {
            symbol: "devices/res.sym".into(),
            pos: Point::default(),
            rot: Rotation::Deg0,
            flip: false,
            props: p2,
            raw_text: None,
            embedded_symbol: None,
        };

        let mut p3 = Properties::new();
        p3.set("name", "R3");
        p3.set("value", "FAIL_ME");
        let inst3 = Instance {
            symbol: "devices/res.sym".into(),
            pos: Point::default(),
            rot: Rotation::Deg0,
            flip: false,
            props: p3,
            raw_text: None,
            embedded_symbol: None,
        };

        let mut eval = MockInlineEval {
            fail_on: Some("FAIL_ME"),
        };
        let mut diags = Vec::new();

        let l1 = format_spice_instance_with_evaluator(
            0,
            &inst1,
            &res,
            &graph,
            "top.sch",
            true,
            "",
            Some(&mut eval),
            false,
            &mut diags,
        )?;
        assert_eq!(l1, vec!["R1 unconn unconn 2000"]);

        let l2 = format_spice_instance_with_evaluator(
            1,
            &inst2,
            &res,
            &graph,
            "top.sch",
            true,
            "",
            Some(&mut eval),
            false,
            &mut diags,
        )?;
        assert!(l2.is_empty());

        // Non-strict mode records diagnostic and keeps fallback text.
        let l3 = format_spice_instance_with_evaluator(
            2,
            &inst3,
            &res,
            &graph,
            "top.sch",
            true,
            "",
            Some(&mut eval),
            false,
            &mut diags,
        )?;
        assert_eq!(l3, vec!["R3 unconn unconn tcleval(FAIL_ME)"]);
        assert!(matches!(
            diags.as_slice(),
            [ConnectivityDiagnostic::ScriptEvalError {
                instance_index: 2,
                ..
            }]
        ));

        // Strict mode fails hard with NetlistError::ScriptEval.
        let err = format_spice_instance_with_evaluator(
            2,
            &inst3,
            &res,
            &graph,
            "top.sch",
            true,
            "",
            Some(&mut eval),
            true,
            &mut diags,
        );
        assert!(matches!(err, Err(NetlistError::ScriptEval(_))));
        Ok(())
    }

    #[test]
    fn expands_recursive_tokens_expr_save_probes_extra_ports_and_lvs_format()
    -> Result<(), NetlistError> {
        let mut mos = make_mos_symbol();
        mos.props.set(
            "format",
            "@spiceprefix@name @pinlist @model w=@w l=@l nf=@nf ad=@ad",
        );
        mos.props.set(
            "lvs_format",
            "@spiceprefix@name @pinlist @model w=@w l=@l m=@m",
        );
        mos.props.set(
            "template",
            "name=M1 model=nfet w=1 l=0.15 nf=1 ad=\"expr('int((@nf + 1)/2) * @w / @nf * 0.29')\" spiceprefix=X",
        );

        let mut p_inst = Properties::new();
        p_inst.set("name", "M1");
        p_inst.set("w", "W_N");
        p_inst.set("nf", "1");
        let inst = Instance {
            symbol: "nfet.sym".into(),
            pos: Point::default(),
            rot: Rotation::Deg0,
            flip: false,
            props: p_inst,
            raw_text: None,
            embedded_symbol: None,
        };
        let graph = ConnectivityGraph::default();
        let mut diags = Vec::new();

        let sim_lines = format_spice_instance_already_checked(
            0,
            &inst,
            &mos,
            &graph,
            "top.sch",
            true,
            "",
            SpiceFormatEnv::default(),
            None,
            false,
            &mut diags,
        )?;
        assert_eq!(
            sim_lines,
            vec![
                "XM1 unconn unconn unconn unconn nfet w=W_N l=0.15 nf=1 ad='int((1 + 1)/2) * W_N / 1 * 0.29'"
            ]
        );

        let lvs_lines = format_spice_instance_already_checked(
            0,
            &inst,
            &mos,
            &graph,
            "top.sch",
            true,
            "",
            SpiceFormatEnv {
                lvs_netlist: true,
                lvs_ignore: true,
                ..SpiceFormatEnv::default()
            },
            None,
            false,
            &mut diags,
        )?;
        assert_eq!(
            lvs_lines,
            vec!["XM1 unconn unconn unconn unconn nfet w=W_N l=0.15 m="]
        );

        let mut probe = Symbol::default();
        probe.props.set("type", "probe");
        probe.props.set("format", ".save v( @#0:net_name )");
        probe
            .pins
            .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("probe.sym", probe.clone());
        let mut sch = Schematic::default();
        let mut wp = Properties::new();
        wp.set("lab", "DP");
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(20.0, 0.0),
            props: wp,
        });
        sch.instances.push(Instance {
            symbol: "probe.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::new(),
            raw_text: None,
            embedded_symbol: None,
        });
        let probe_graph = extract_connectivity(&sch, &lib)?;
        let probe_lines =
            format_spice_instance(0, &sch.instances[0], &probe, &probe_graph, "top.sch", true)?;
        assert_eq!(probe_lines, vec![".save v(dp)"]);

        let mut sub_sym = Symbol::default();
        sub_sym.props.set("type", "subcircuit");
        sub_sym.props.set(
            "format",
            "@name @pinlist @VCCPIN @VSSPIN @symname W_N=@W_N L_N=@L_N m=@m",
        );
        sub_sym.props.set("extra", "VCCPIN VSSPIN");
        sub_sym.props.set(
            "template",
            "name=x1 W_N=1 L_N=0.15 m=1 VCCPIN=VCC VSSPIN=VSS",
        );
        sub_sym
            .pins
            .push(Pin::new("y", PinDirection::Out, Point::new(20.0, 0.0)));
        sub_sym
            .pins
            .push(Pin::new("a", PinDirection::In, Point::new(-20.0, 0.0)));
        assert_eq!(
            subcircuit_port_names(&sub_sym, false),
            vec!["y", "a", "VCCPIN", "VSSPIN"]
        );
        assert_eq!(
            subcircuit_default_params(&sub_sym),
            vec![
                ("W_N".to_owned(), "1".to_owned()),
                ("L_N".to_owned(), "0.15".to_owned()),
            ]
        );
        Ok(())
    }

    #[test]
    fn splits_space_and_comma_separated_bus_save_probes() -> Result<(), NetlistError> {
        let mut probe = Symbol::default();
        probe.props.set("type", "probe");
        probe.props.set("format", ".save v( @@p )");
        probe
            .pins
            .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("spice_probe.sym", probe.clone());
        let mut sch = Schematic::default();
        let mut wp = Properties::new();
        wp.set("lab", "A[3:0]");
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(20.0, 0.0),
            props: wp,
        });
        sch.instances.push(Instance {
            symbol: "spice_probe.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::new(),
            raw_text: None,
            embedded_symbol: None,
        });
        let graph = extract_connectivity(&sch, &lib)?;
        let lines = format_spice_instance(0, &sch.instances[0], &probe, &graph, "top.sch", true)?;
        assert_eq!(
            lines,
            vec![
                ".save v(a[3])",
                ".save v(a[2])",
                ".save v(a[1])",
                ".save v(a[0])",
            ]
        );
        assert_eq!(
            normalize_save_or_print_line(".save v(a) i(v1)"),
            Some(vec![".save v(a)".to_owned(), ".save i(v1)".to_owned()])
        );
        assert_eq!(normalize_save_or_print_line(".save all"), None);
        Ok(())
    }

    #[test]
    fn handles_symbolic_and_unresolved_parametric_bus_pins_in_spice() -> Result<(), NetlistError> {
        // 1. Unresolved `A[max:0]` with `@@A[max:0]` degrades gracefully with diagnostic.
        let mut nd2 = Symbol::default();
        nd2.props.set("type", "primitive");
        nd2.props
            .set("format", "@name [ @@A[max:0] @@B[max:0] ] @@Y nand");
        nd2.pins.push(Pin::new(
            "A[max:0]",
            PinDirection::In,
            Point::new(-20.0, -10.0),
        ));
        nd2.pins.push(Pin::new(
            "B[max:0]",
            PinDirection::In,
            Point::new(-20.0, 10.0),
        ));
        nd2.pins
            .push(Pin::new("Y", PinDirection::Out, Point::new(20.0, 0.0)));

        // 2. Resolvable `DOUT[width-1:0]` using `width=4` in template/instance props.
        let mut reg = Symbol::default();
        reg.props.set("type", "subcircuit");
        reg.props.set("format", "@name @pinlist @symname");
        reg.props.set("template", "name=xreg width=4");
        reg.pins.push(Pin::new(
            "DOUT[width-1:0]",
            PinDirection::Out,
            Point::new(20.0, 20.0),
        ));

        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("nd2.sym", nd2.clone());
        lib.insert_symbol("reg.sym", reg.clone());

        let mut sch = Schematic::default();
        for (y, lab) in [(-10.0, "A"), (10.0, "B")] {
            let mut wp = Properties::new();
            wp.set("lab", lab);
            sch.wires.push(Wire {
                a: Point::new(-40.0, y),
                b: Point::new(-20.0, y),
                props: wp,
            });
        }
        let mut wy = Properties::new();
        wy.set("lab", "Y_NAND");
        sch.wires.push(Wire {
            a: Point::new(20.0, 0.0),
            b: Point::new(40.0, 0.0),
            props: wy,
        });
        let mut wout = Properties::new();
        wout.set("lab", "DATA[3:0]");
        sch.wires.push(Wire {
            a: Point::new(20.0, 20.0),
            b: Point::new(40.0, 20.0),
            props: wout,
        });

        let mut p_nd2 = Properties::new();
        p_nd2.set("name", "x2");
        sch.instances.push(Instance {
            symbol: "nd2.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: p_nd2,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut p_reg = Properties::new();
        p_reg.set("name", "xreg");
        sch.instances.push(Instance {
            symbol: "reg.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: p_reg,
            raw_text: None,
            embedded_symbol: None,
        });

        let graph = extract_connectivity(&sch, &lib)?;
        let mut diags = Vec::new();
        let nd2_lines = format_spice_instance_already_checked(
            0,
            &sch.instances[0],
            &nd2,
            &graph,
            "top.sch",
            true,
            "",
            SpiceFormatEnv::default(),
            None,
            false,
            &mut diags,
        )?;
        assert_eq!(nd2_lines, vec!["x2 [ A B ] Y_NAND nand"]);
        assert!(
            diags
                .iter()
                .any(|d| matches!(d, ConnectivityDiagnostic::InvalidBusLabel { net, .. } if net == "A[max:0]"))
        );

        let mut reg_diags = Vec::new();
        let reg_lines = format_spice_instance_already_checked(
            1,
            &sch.instances[1],
            &reg,
            &graph,
            "top.sch",
            true,
            "",
            SpiceFormatEnv::default(),
            None,
            false,
            &mut reg_diags,
        )?;
        assert_eq!(reg_lines, vec!["xreg DATA[3] DATA[2] DATA[1] DATA[0] reg"]);
        assert!(reg_diags.is_empty());
        Ok(())
    }
}
