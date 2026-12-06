// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! SPICE instance `format=` string and `@token` expander (`@name`, `@pinlist`,
//! `@@pin`, `@#n:attr`, `@spiceprefix`, `@savecurrent`, and vectorized instances).

use std::collections::BTreeSet;

use ferroschem_core::{
    EvalContext, InlineEvaluator, Instance, Pin, Properties, Symbol, parse_template_props,
};

use crate::NetlistError;
use crate::bus::{expand_label, map_pin_bus_to_instances};
use crate::connectivity::{ConnectivityDiagnostic, ConnectivityGraph};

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

/// Return default subcircuit parameter `(key, value)` pairs from `sym.props["template"]`,
/// excluding `"name"`, `"model"`, and any parameter names listed in `sym.props["extra"]`.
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
        if k == "name" || k == "model" || extra_keys.contains(k) || v.is_empty() {
            continue;
        }
        out.push((k.to_owned(), v.to_owned()));
    }
    out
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

/// Expand `inst` into zero or more SPICE lines, running any inline expression
/// (such as `tcleval(...)`) through `evaluator` after `@token` substitution.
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
        evaluator,
        strict_scripts,
        diagnostics,
    )
}

/// Same as [`format_spice_instance_with_evaluator`], when the caller has already
/// checked [`is_spice_ignored_with_eval`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_spice_instance_already_checked<'e>(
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
        false,
        instance_index,
        inst,
        sym,
        graph,
        schematic_name,
        spiceprefix_enabled,
        hier_path,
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
    let raw_format = inst
        .props
        .get("format")
        .or_else(|| sym.props.get("format"))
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
        let per_elem = distribute_pin_nets(raw_name, &pin.name, raw_net, elem_count)?;
        pin_signals.push(Some(per_elem));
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
            push_normalized_lines(&expanded, &mut lines);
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
    };
    let expanded = expand_format_string(input, &ctx);
    eval_inline_if_needed(
        &expanded,
        evaluator,
        instance_index,
        Some(inst),
        Some(sym),
        schematic_name,
        hier_path,
        strict_scripts,
        diagnostics,
    )
}

fn distribute_pin_nets(
    inst_name_expr: &str,
    pin_name_expr: &str,
    raw_net: &str,
    elem_count: usize,
) -> Result<Vec<Vec<String>>, NetlistError> {
    let pin_width = expand_label(pin_name_expr).map_or(1, |e| e.items.len().max(1));
    match expand_label(raw_net) {
        Ok(net_exp) if !net_exp.is_empty() => {
            if elem_count == 1 && pin_width == 1 && net_exp.items.len() > 1 {
                return Ok(vec![net_exp.items]);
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
        Ok(_) | Err(_) => Ok(vec![vec![raw_net.to_owned()]; elem_count]),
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
}

fn expand_format_string(input: &str, ctx: &FormatContext<'_>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            if let Some((_, next_ch)) = chars.next() {
                out.push(next_ch);
            }
            continue;
        }
        if ch != '@' && ch != '%' {
            out.push(ch);
            continue;
        }

        let mut token_end = idx + ch.len_utf8();
        let mut paren_depth = 0usize;
        let mut consumed_delim = false;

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
        resolve_spice_token(name, ctx, &mut out);
    }

    out
}

fn resolve_spice_token(name: &str, ctx: &FormatContext<'_>, out: &mut String) {
    match name {
        "name" => {
            out.push_str(ctx.scalar_name);
            return;
        }
        "pinlist" => {
            let mut seen_pins = BTreeSet::new();
            let mut first = true;
            for (pin_index, pin) in ctx.sym.pins.iter().enumerate() {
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
            return;
        }
        "savecurrent" => {
            if resolve_prop(ctx.inst, ctx.sym, ctx.template_props, "savecurrent")
                .is_some_and(is_truthy)
                && !ctx.scalar_name.is_empty()
            {
                out.push_str("\n.save I(");
                out.push_str(ctx.scalar_name);
                out.push(')');
            }
            return;
        }
        "spiceprefix" => {
            if ctx.spiceprefix_enabled
                && let Some(prefix) =
                    resolve_prop(ctx.inst, ctx.sym, ctx.template_props, "spiceprefix")
            {
                out.push_str(prefix);
            }
            return;
        }
        "symname" => {
            out.push_str(symbol_cell_name(&ctx.inst.symbol));
            return;
        }
        "symname_ext" => {
            out.push_str(basename(&ctx.inst.symbol));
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

    if let Some(val) = resolve_prop(ctx.inst, ctx.sym, ctx.template_props, name) {
        out.push_str(val);
    }
}

fn resolve_hash_pin_token(pin_expr: &str, ctx: &FormatContext<'_>, out: &mut String) {
    let (pin_ref, attr_opt) = match pin_expr.split_once(':') {
        Some((p, a)) => (p, Some(a)),
        None => (pin_expr, None),
    };

    let pin_idx = if let Ok(idx) = pin_ref.parse::<usize>() {
        if idx < ctx.sym.pins.len() {
            Some(idx)
        } else {
            None
        }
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

fn resolve_prop<'a>(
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

fn is_truthy(raw: &str) -> bool {
    let t = raw.trim();
    t.eq_ignore_ascii_case("true") || t == "1"
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn push_normalized_lines(expanded: &str, out: &mut Vec<String>) {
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
        let trimmed = normalized.trim_end();
        if !trimmed.is_empty() {
            out.push(trimmed.to_owned());
        }
    }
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
            embedded_symbol: None,
        });

        let graph = extract_connectivity(&sch, &lib)?;
        assert_eq!(
            format_spice_instance(0, &sch.instances[0], &mos, &graph, "top.sch", true)?,
            vec!["M2 D A VDD VDD p w=WP l=LLP m=1"]
        );
        assert_eq!(
            format_spice_instance(1, &sch.instances[1], &amm, &graph, "top.sch", true)?,
            vec!["Vmeas net1 net2 0", ".save I(Vmeas)"]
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
            embedded_symbol: None,
        });

        let graph = extract_connectivity(&sch, &lib)?;
        let lines = format_spice_instance(0, &sch.instances[0], &res, &graph, "top.sch", true)?;
        assert_eq!(lines, vec!["R5[1] DATA[1] 0 10k", "R5[0] DATA[0] 0 10k"]);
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
}
