// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Verilog module headers, parameter lists, primitive `verilog_format=` expansion,
//! and structural module instantiations.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ferroschem_core::{
    InlineEvaluator, Instance, Pin, PinDirection, Properties, Symbol, parse_template_props,
};

use crate::NetlistError;
use crate::bus::{expand_label, map_pin_bus_to_instances};
use crate::connectivity::{ConnectivityDiagnostic, ConnectivityGraph};
use crate::expr::eval_expr;
use crate::hdl::{
    collapse_verilog_bus, parse_spice_eng_number, sanitize_hdl_ident, split_bus_name,
    split_verilog_type_and_delay,
};
use crate::spice_format::{
    basename, eval_inline_if_needed, instance_symbol_ref, is_truthy, resolve_prop, symbol_cell_name,
};

const MAX_TOKEN_RECURSION: usize = 8;

/// A single Verilog module port declaration extracted from a schematic port or subcircuit pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerilogPortDecl {
    pub raw_name: String,
    pub base_name: String,
    pub range: Option<String>,
    pub direction: PinDirection,
    pub sig_type: String,
    pub value: Option<String>,
}

/// A single Verilog `parameter` declaration extracted from a symbol template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerilogParamDecl {
    pub name: String,
    pub value: String,
}

/// Return `true` when a symbol [`Pin`] has `verilog_ignore=true` (or `1`).
#[must_use]
pub fn is_pin_verilog_ignored(pin: &Pin) -> bool {
    pin.props.get("verilog_ignore").is_some_and(is_truthy)
}

/// Extract default `parameter` declarations from `sym.props["template"]`,
/// skipping the first token (`name`), any tokens listed in `extra`, and
/// any parameter marked `time` in `generic_type`.
#[must_use]
pub fn extract_verilog_params(sym: &Symbol) -> Vec<VerilogParamDecl> {
    let Some(template_str) = sym.props.get("template") else {
        return Vec::new();
    };
    let template_props = parse_template_props(template_str);
    let generic_types = sym
        .props
        .get("generic_type")
        .map(parse_template_props)
        .unwrap_or_default();
    let extra_keys: BTreeSet<&str> = sym
        .props
        .get("extra")
        .map(|s| s.split_whitespace().collect())
        .unwrap_or_default();

    let mut out = Vec::new();
    for (idx, (k, v)) in template_props.iter().enumerate() {
        if idx == 0 || k == "name" || extra_keys.contains(k) || v.is_empty() {
            continue;
        }
        let gtype = generic_types.get(k).map(str::trim);
        if gtype == Some("time") {
            continue;
        }
        let formatted_val = if gtype == Some("string") {
            format!("\"{v}\"")
        } else {
            parse_spice_eng_number(v).unwrap_or_else(|| v.to_owned())
        };
        out.push(VerilogParamDecl {
            name: k.to_owned(),
            value: formatted_val,
        });
    }
    out
}

/// Format a Verilog module header (`module <name> ... ( ... );`) in either
/// Verilog-1995 (default) or ANSI Verilog-2001 style.
pub fn emit_verilog_module_header(
    out: &mut String,
    module_name: &str,
    ports: &[VerilogPortDecl],
    params: &[VerilogParamDecl],
    verilog_2001: bool,
) {
    if verilog_2001 {
        let _ = writeln!(out, "module {module_name}");
        if !params.is_empty() {
            let _ = writeln!(out, "#(");
            for (idx, param) in params.iter().enumerate() {
                let comma = if idx + 1 < params.len() { "," } else { "" };
                let _ = writeln!(out, "  parameter {} = {}{comma}", param.name, param.value);
            }
            let _ = writeln!(out, ")");
        }
        let _ = writeln!(out, "(");
        for (idx, port) in ports.iter().enumerate() {
            let comma = if idx + 1 < ports.len() { "," } else { "" };
            let dir = verilog_dir_kw(&port.direction);
            let decl =
                format_port_type_and_name(&port.sig_type, &port.base_name, port.range.as_deref());
            if let Some(val) = port.value.as_deref().filter(|v| !v.trim().is_empty()) {
                let _ = writeln!(out, "  {dir} {decl} = {val}{comma}");
            } else {
                let _ = writeln!(out, "  {dir} {decl}{comma}");
            }
        }
        let _ = writeln!(out, ");");
        return;
    }

    // Verilog-1995 header
    let _ = writeln!(out, "module {module_name} (");
    for (idx, port) in ports.iter().enumerate() {
        let comma = if idx + 1 < ports.len() { " ," } else { "" };
        let _ = writeln!(out, "  {}{comma}", port.base_name);
    }
    let _ = writeln!(out, ");");

    for param in params {
        let _ = writeln!(out, "  parameter   {} = {} ;", param.name, param.value);
    }

    for port in ports {
        let dir = verilog_dir_kw(&port.direction);
        if let Some(range) = port.range.as_deref() {
            let _ = writeln!(out, "  {dir} [{range}] {} ;", port.base_name);
        } else {
            let _ = writeln!(out, "  {dir} {} ;", port.base_name);
        }
        let decl =
            format_port_type_and_name(&port.sig_type, &port.base_name, port.range.as_deref());
        if let Some(val) = port.value.as_deref().filter(|v| !v.trim().is_empty()) {
            let _ = writeln!(out, "  {decl} = {val} ;");
        } else {
            let _ = writeln!(out, "  {decl} ;");
        }
    }
}

fn verilog_dir_kw(dir: &PinDirection) -> &'static str {
    match dir {
        PinDirection::In => "input",
        PinDirection::Out => "output",
        PinDirection::InOut | PinDirection::Custom(_) => "inout",
    }
}

fn format_port_type_and_name(sig_type: &str, base_name: &str, range: Option<&str>) -> String {
    let (clean_type, _) = split_verilog_type_and_delay(sig_type);
    let first_word = clean_type.split_whitespace().next().unwrap_or("wire");
    match range {
        Some(r) if matches!(first_word, "integer" | "real") => {
            format!("{clean_type} {base_name}[{r}]")
        }
        Some(r) => format!("{clean_type} [{r}] {base_name}"),
        None => format!("{clean_type} {base_name}"),
    }
}

/// Options controlling Verilog instance formatting.
#[derive(Debug, Clone, Copy, Default)]
pub struct VerilogFormatConfig<'a> {
    pub bitblast: bool,
    pub strict_scripts: bool,
    pub parent_inst_props: Option<&'a Properties>,
    pub parent_template_props: Option<&'a Properties>,
}

/// Expand a single Verilog device or subcircuit instance into netlist lines.
///
/// Handles both primitive `verilog_format=` templates (`assign`, `nand`, `tran`,
/// `timescale`, `verilog_preprocessor`) and structural module instantiations
/// (`#(...)` parameters + `.pin( net )` port maps, including vectorized instances).
#[allow(clippy::too_many_arguments)]
pub fn format_verilog_instance<'e>(
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    hier_path: &str,
    declared_widths: &BTreeMap<String, usize>,
    cfg: VerilogFormatConfig<'_>,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<String>, NetlistError> {
    let template_props = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();

    let raw_fmt = inst
        .props
        .get("verilog_format")
        .or_else(|| sym.props.get("verilog_format"))
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(format_str) = raw_fmt {
        return format_verilog_primitive(
            format_str,
            instance_index,
            inst,
            sym,
            &template_props,
            graph,
            schematic_name,
            hier_path,
            declared_widths,
            cfg,
            evaluator,
            diagnostics,
        );
    }

    format_verilog_module_inst(
        instance_index,
        inst,
        sym,
        &template_props,
        graph,
        schematic_name,
        hier_path,
        declared_widths,
        cfg,
        evaluator,
        diagnostics,
    )
}

#[allow(clippy::too_many_arguments)]
fn format_verilog_primitive<'e>(
    format_str: &str,
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    template_props: &Properties,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    hier_path: &str,
    declared_widths: &BTreeMap<String, usize>,
    cfg: VerilogFormatConfig<'_>,
    mut evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<String>, NetlistError> {
    let raw_name = inst
        .instance_name()
        .or_else(|| template_props.get("name"))
        .unwrap_or("");
    let inst_names = expand_instance_names(raw_name);
    let elem_count = inst_names.len();

    let mut pin_signals: Vec<Option<Vec<Vec<String>>>> = Vec::with_capacity(sym.pins.len());
    for (pin_idx, pin) in sym.pins.iter().enumerate() {
        if is_pin_verilog_ignored(pin) {
            pin_signals.push(None);
            continue;
        }
        let raw_net = graph
            .net_for_pin(instance_index, pin_idx)
            .unwrap_or("unconn");
        let resolved_pin = resolve_pin_name_with_eval(
            &pin.name,
            instance_index,
            inst,
            sym,
            schematic_name,
            hier_path,
            cfg,
            evaluator.as_deref_mut(),
            diagnostics,
        )?;
        let per_elem = distribute_hdl_pin_nets(raw_name, &resolved_pin, raw_net, elem_count)?;
        pin_signals.push(Some(per_elem));
    }

    let mut out_lines = Vec::new();
    for (elem_idx, scalar_name) in inst_names.iter().enumerate() {
        let ctx = VerilogFormatContext {
            instance_index,
            inst,
            sym,
            template_props,
            graph,
            schematic_name,
            scalar_name,
            elem_idx,
            elem_count,
            pin_signals: &pin_signals,
            declared_widths,
            cfg,
        };
        let mut active_tokens = Vec::new();
        let mut expanded = expand_verilog_format(format_str, &ctx, 0, &mut active_tokens);
        expanded = eval_inline_if_needed(
            &expanded,
            evaluator.as_deref_mut(),
            instance_index,
            Some(inst),
            Some(sym),
            schematic_name,
            hier_path,
            cfg.strict_scripts,
            diagnostics,
        )?;
        expanded = eval_expr(&expanded);
        for line in expanded.lines() {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                out_lines.push(trimmed.to_owned());
            }
        }
    }

    Ok(out_lines)
}

#[allow(clippy::too_many_arguments)]
fn format_verilog_module_inst<'e>(
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    template_props: &Properties,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    hier_path: &str,
    declared_widths: &BTreeMap<String, usize>,
    cfg: VerilogFormatConfig<'_>,
    mut evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<String>, NetlistError> {
    let Some(raw_name) = inst.instance_name().or_else(|| template_props.get("name")) else {
        return Ok(Vec::new());
    };
    if raw_name.trim().is_empty() {
        return Ok(Vec::new());
    }

    let verilog_prefix = sym.props.get("verilogprefix").map(str::trim).unwrap_or("");
    let symbol_ref = instance_symbol_ref(inst);
    let cell = symbol_cell_name(&symbol_ref);
    let mod_name = sanitize_hdl_ident(&format!("{verilog_prefix}{cell}"));

    // Collect parameter overrides: instance properties that exist in symbol `template=`,
    // excluding `name`, `extra`, `*_ignore`, and `generic_type == "time"`.
    let generic_types = sym
        .props
        .get("generic_type")
        .map(parse_template_props)
        .unwrap_or_default();
    let extra_keys: BTreeSet<&str> = sym
        .props
        .get("extra")
        .map(|s| s.split_whitespace().collect())
        .unwrap_or_default();

    let mut inst_params: Vec<(String, String)> = Vec::new();
    for (k, v) in inst.props.iter() {
        if k == "name"
            || v.is_empty()
            || template_props.get(k).is_none()
            || extra_keys.contains(k)
            || matches!(
                k,
                "spice_ignore"
                    | "vhdl_ignore"
                    | "tedax_ignore"
                    | "spectre_ignore" // brand-check: allow (xschem format key)
                    | "verilog_ignore"
            )
        {
            continue;
        }
        let gtype = generic_types.get(k).map(str::trim);
        if gtype == Some("time") {
            continue;
        }
        let evaluated = eval_inline_if_needed(
            v,
            evaluator.as_deref_mut(),
            instance_index,
            Some(inst),
            Some(sym),
            schematic_name,
            hier_path,
            cfg.strict_scripts,
            diagnostics,
        )?;
        let formatted_val = if gtype == Some("string") {
            format!("\"{evaluated}\"")
        } else {
            parse_spice_eng_number(&evaluated).unwrap_or(evaluated)
        };
        inst_params.push((k.to_owned(), formatted_val));
    }

    // Expand vectorized instance names (e.g. `X[3:0]` -> `X_3`, `X_2`, `X_1`, `X_0`).
    let expanded_name = eval_inline_if_needed(
        raw_name,
        evaluator.as_deref_mut(),
        instance_index,
        Some(inst),
        Some(sym),
        schematic_name,
        hier_path,
        cfg.strict_scripts,
        diagnostics,
    )?;
    let expanded_name = eval_expr(&expanded_name);
    let inst_names = expand_instance_names(&expanded_name);
    let elem_count = inst_names.len();

    // Prepare deduplicated ordered port mappings across all symbol pins.
    let mut seen_pins = BTreeSet::new();
    let mut port_bindings: Vec<(String, Vec<Vec<String>>)> = Vec::new();
    for (pin_idx, pin) in sym.pins.iter().enumerate() {
        if is_pin_verilog_ignored(pin) {
            continue;
        }
        let resolved_pin = resolve_pin_name_with_eval(
            &pin.name,
            instance_index,
            inst,
            sym,
            schematic_name,
            hier_path,
            cfg,
            evaluator.as_deref_mut(),
            diagnostics,
        )?;
        if !seen_pins.insert(resolved_pin.clone()) {
            continue;
        }
        let raw_net = graph
            .net_for_pin(instance_index, pin_idx)
            .unwrap_or("unconn");

        if resolved_pin.contains(',') && !resolved_pin.contains('[') {
            let pin_items: Vec<&str> = resolved_pin
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            let net_items = match expand_label(raw_net) {
                Ok(exp) if !exp.is_empty() => exp.items,
                _ => vec![raw_net.to_owned()],
            };
            for (k, sub_pin) in pin_items.into_iter().enumerate() {
                let net_sig = net_items
                    .get(k % net_items.len().max(1))
                    .cloned()
                    .unwrap_or_else(|| raw_net.to_owned());
                port_bindings.push((sub_pin.to_owned(), vec![vec![net_sig]; elem_count]));
            }
        } else {
            let per_elem = distribute_hdl_pin_nets(raw_name, &resolved_pin, raw_net, elem_count)?;
            port_bindings.push((resolved_pin, per_elem));
        }
    }

    // Append `verilog_extra` ports if declared on symbol.
    if let Some(v_extra) = sym.props.get("verilog_extra") {
        for tok in v_extra.split_whitespace() {
            let val = inst
                .props
                .get(tok)
                .or_else(|| template_props.get(tok))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(tok);
            port_bindings.push((tok.to_owned(), vec![vec![val.to_owned()]; elem_count]));
        }
    }

    let mut out = String::new();
    for (elem_idx, scalar_name) in inst_names.iter().enumerate() {
        let _ = writeln!(out, "{mod_name}");
        if !inst_params.is_empty() {
            let _ = writeln!(out, "#(");
            for (p_idx, (pk, pv)) in inst_params.iter().enumerate() {
                let comma = if p_idx + 1 < inst_params.len() {
                    " ,"
                } else {
                    ""
                };
                let _ = writeln!(out, ".{pk} ( {pv} ){comma}");
            }
            let _ = writeln!(out, ")");
        }
        let ident = sanitize_hdl_ident(scalar_name);
        let _ = writeln!(out, "{ident} (");
        for (b_idx, (pin_name, per_elem)) in port_bindings.iter().enumerate() {
            let (pin_base, _) = split_bus_name(pin_name);
            let bits = per_elem.get(elem_idx).map(Vec::as_slice).unwrap_or(&[]);
            let net_expr = collapse_verilog_bus(bits, declared_widths, cfg.bitblast);
            let comma = if b_idx + 1 < port_bindings.len() {
                ","
            } else {
                ""
            };
            let _ = writeln!(out, " .{pin_base}( {net_expr} ){comma}");
        }
        let _ = writeln!(out, ");");
        if elem_idx + 1 < elem_count {
            let _ = writeln!(out);
        }
    }

    Ok(out.lines().map(str::to_owned).collect::<Vec<String>>())
}

pub(crate) fn expand_instance_names(raw_name: &str) -> Vec<String> {
    if raw_name.trim().is_empty() {
        vec![String::new()]
    } else {
        match expand_label(raw_name) {
            Ok(exp) if !exp.is_empty() => exp.items,
            Ok(_) | Err(_) => vec![raw_name.to_owned()],
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_pin_name_with_eval<'e>(
    raw_pin: &str,
    instance_index: usize,
    inst: &Instance,
    sym: &Symbol,
    schematic_name: &str,
    hier_path: &str,
    cfg: VerilogFormatConfig<'_>,
    evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<String, NetlistError> {
    if !raw_pin.contains('@') && !raw_pin.contains('%') && !raw_pin.contains("expr(") {
        return Ok(raw_pin.to_owned());
    }
    let mut out = String::with_capacity(raw_pin.len());
    let mut chars = raw_pin.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if ch != '@' && ch != '%' {
            out.push(ch);
            continue;
        }
        let start = idx + ch.len_utf8();
        let mut end = start;
        while let Some(&(nidx, nch)) = chars.peek() {
            if !nch.is_ascii_alphanumeric() && nch != '_' {
                break;
            }
            end = nidx + nch.len_utf8();
            chars.next();
        }
        let key = raw_pin.get(start..end).unwrap_or("");
        if let Some(v) = inst
            .props
            .get(key)
            .or_else(|| cfg.parent_inst_props.and_then(|p| p.get(key)))
            .or_else(|| cfg.parent_template_props.and_then(|p| p.get(key)))
        {
            out.push_str(v);
        } else if ch == '%' {
            out.push_str(key);
        }
    }
    let evaluated = eval_inline_if_needed(
        &out,
        evaluator,
        instance_index,
        Some(inst),
        Some(sym),
        schematic_name,
        hier_path,
        cfg.strict_scripts,
        diagnostics,
    )?;
    Ok(eval_expr(&evaluated))
}

pub(crate) fn distribute_hdl_pin_nets(
    inst_name_expr: &str,
    pin_name_expr: &str,
    raw_net: &str,
    elem_count: usize,
) -> Result<Vec<Vec<String>>, NetlistError> {
    let clean_net = raw_net.strip_prefix('#').unwrap_or(raw_net);
    let net_items = match expand_label(clean_net) {
        Ok(exp) if !exp.is_empty() => exp.items,
        _ => vec![clean_net.to_owned()],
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
                clean_net,
            )?;
            Ok(mapped.into_iter().map(|m| m.signals).collect())
        }
        // Symbolic pin range such as `DATA_OUT[width-1:0]` or `A[max:0]`:
        // mirrors xschem's `multip == -1` by binding the connected net bits directly.
        _ => {
            if elem_count <= 1 {
                return Ok(vec![net_items]);
            }
            let mut per_elem = Vec::with_capacity(elem_count);
            for idx in 0..elem_count {
                let sig = net_items
                    .get(idx % net_items.len().max(1))
                    .cloned()
                    .unwrap_or_else(|| clean_net.to_owned());
                per_elem.push(vec![sig]);
            }
            Ok(per_elem)
        }
    }
}

struct VerilogFormatContext<'a> {
    instance_index: usize,
    inst: &'a Instance,
    sym: &'a Symbol,
    template_props: &'a Properties,
    graph: &'a ConnectivityGraph,
    schematic_name: &'a str,
    scalar_name: &'a str,
    elem_idx: usize,
    elem_count: usize,
    pin_signals: &'a [Option<Vec<Vec<String>>>],
    declared_widths: &'a BTreeMap<String, usize>,
    cfg: VerilogFormatConfig<'a>,
}

fn expand_verilog_format(
    input: &str,
    ctx: &VerilogFormatContext<'_>,
    depth: usize,
    active_tokens: &mut Vec<String>,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            if let Some((_, next_ch)) = chars.next() {
                if next_ch != '\n' {
                    out.push(next_ch);
                }
            }
            continue;
        }
        // Support `#prefix#@name` from `xschem`'s `verilog.awk` (e.g. `#aa#@name`).
        if ch == '#'
            && let Some(rest) = input.get(idx + 1..)
            && let Some(hash_end) = rest.find('#')
        {
            let prefix = rest.get(..hash_end).unwrap_or("");
            if !prefix.is_empty()
                && prefix.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
                && rest
                    .get(hash_end + 1..)
                    .is_some_and(|r| r.starts_with("@name"))
            {
                for _ in 0..(hash_end + 1 + "@name".len()) {
                    chars.next();
                }
                out.push_str(prefix);
                out.push_str(&sanitize_hdl_ident(ctx.scalar_name));
                continue;
            }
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
                let is_token_char = next_ch.is_ascii_alphanumeric()
                    || matches!(next_ch, '_' | '#' | ':' | '[' | ']' | '-' | '+');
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
        resolve_verilog_token(ch, name, ctx, depth, active_tokens, &mut out);
    }

    out
}

fn resolve_verilog_token(
    prefix: char,
    name: &str,
    ctx: &VerilogFormatContext<'_>,
    depth: usize,
    active_tokens: &mut Vec<String>,
    out: &mut String,
) {
    match name {
        "name" => {
            out.push_str(&sanitize_hdl_ident(ctx.scalar_name));
            return;
        }
        "symname" => {
            out.push_str(&sanitize_hdl_ident(symbol_cell_name(&instance_symbol_ref(
                ctx.inst,
            ))));
            return;
        }
        "symname_ext" => {
            out.push_str(&sanitize_hdl_ident(basename(&instance_symbol_ref(
                ctx.inst,
            ))));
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
        "pinlist" => {
            let mut seen = BTreeSet::new();
            let mut first = true;
            for (pin_idx, pin) in ctx.sym.pins.iter().enumerate() {
                if is_pin_verilog_ignored(pin) || !seen.insert(pin.name.as_str()) {
                    continue;
                }
                if let Some(expr) = format_pin_bits(pin_idx, ctx) {
                    if !first {
                        out.push_str(" , ");
                    }
                    out.push_str(&expr);
                    first = false;
                }
            }
            return;
        }
        _ => {}
    }

    if let Some(pin_name) = name.strip_prefix('@') {
        if let Some(pin_idx) = ctx
            .sym
            .pins
            .iter()
            .position(|p| p.name == pin_name && !is_pin_verilog_ignored(p))
            && let Some(expr) = format_pin_bits(pin_idx, ctx)
        {
            out.push_str(&expr);
        }
        return;
    }

    if let Some(pin_expr) = name.strip_prefix('#') {
        resolve_verilog_hash_pin(pin_expr, ctx, out);
        return;
    }

    let val = if depth == 0 {
        resolve_prop(ctx.inst, ctx.sym, ctx.template_props, name)
    } else {
        ctx.inst
            .props
            .get(name)
            .or_else(|| ctx.cfg.parent_inst_props.and_then(|p| p.get(name)))
            .or_else(|| ctx.template_props.get(name))
            .or_else(|| ctx.sym.props.get(name))
            .or_else(|| ctx.cfg.parent_template_props.and_then(|p| p.get(name)))
    };

    if let Some(v) = val {
        if (v.contains('@') || v.contains('%'))
            && depth < MAX_TOKEN_RECURSION
            && !active_tokens.iter().any(|t| t == name)
        {
            active_tokens.push(name.to_owned());
            let nested = expand_verilog_format(v, ctx, depth + 1, active_tokens);
            active_tokens.pop();
            out.push_str(&nested);
        } else {
            out.push_str(v);
        }
    } else if prefix == '%' {
        out.push_str(name);
    }
}

fn resolve_verilog_hash_pin(pin_expr: &str, ctx: &VerilogFormatContext<'_>, out: &mut String) {
    let (pin_ref, attr_opt) = match pin_expr.split_once(':') {
        Some((p, a)) => (p, Some(a)),
        None => (pin_expr, None),
    };
    let pin_idx = if let Ok(idx) = pin_ref.parse::<usize>() {
        (idx < ctx.sym.pins.len()).then_some(idx)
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
            if !is_pin_verilog_ignored(pin)
                && let Some(expr) = format_pin_bits(idx, ctx)
            {
                out.push_str(&expr);
            }
        }
        Some("net_name") => {
            let net = ctx
                .graph
                .net_for_pin(ctx.instance_index, idx)
                .unwrap_or("?");
            out.push_str(net.strip_prefix('#').unwrap_or(net));
        }
        Some("name") => out.push_str(&pin.name),
        Some(attr) => {
            if let Some(v) = pin.props.get(attr) {
                out.push_str(v);
            }
        }
    }
}

fn format_pin_bits(pin_idx: usize, ctx: &VerilogFormatContext<'_>) -> Option<String> {
    let per_elem = ctx.pin_signals.get(pin_idx)?.as_ref()?;
    let bits = per_elem.get(ctx.elem_idx)?;
    if ctx.elem_count == 1 && bits.len() > 1 {
        Some(collapse_verilog_bus(
            bits,
            ctx.declared_widths,
            ctx.cfg.bitblast,
        ))
    } else {
        bits.first()
            .map(|s| s.strip_prefix('#').unwrap_or(s).to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferroschem_core::{MemoryLibrary, Point, Rotation, Schematic, SymbolResolver, Wire};

    #[test]
    fn emits_verilog_1995_and_2001_module_headers() {
        let ports = vec![
            VerilogPortDecl {
                raw_name: "oseg[6:0]".into(),
                base_name: "oseg".into(),
                range: Some("6:0".into()),
                direction: PinDirection::Out,
                sig_type: "reg".into(),
                value: None,
            },
            VerilogPortDecl {
                raw_name: "en".into(),
                base_name: "en".into(),
                range: None,
                direction: PinDirection::In,
                sig_type: "wire".into(),
                value: None,
            },
        ];
        let params = vec![
            VerilogParamDecl {
                name: "width".into(),
                value: "8".into(),
            },
            VerilogParamDecl {
                name: "datafile".into(),
                value: "\"ram.list\"".into(),
            },
        ];

        let mut v1995 = String::new();
        emit_verilog_module_header(&mut v1995, "top", &ports, &params, false);
        assert!(v1995.contains("module top (\n  oseg ,\n  en\n);"));
        assert!(v1995.contains("  parameter   width = 8 ;"));
        assert!(v1995.contains("  output [6:0] oseg ;\n  reg [6:0] oseg ;"));

        let mut v2001 = String::new();
        emit_verilog_module_header(&mut v2001, "top", &ports, &params, true);
        assert!(
            v2001.contains("#(\n  parameter width = 8,\n  parameter datafile = \"ram.list\"\n)")
        );
        assert!(v2001.contains("(\n  output reg [6:0] oseg,\n  input wire en\n);"));
    }

    #[test]
    fn formats_verilog_primitive_with_symbolic_pin_bus_and_escaped_comma()
    -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::default();
        let mut nd2 = Symbol::default();
        nd2.props.set("type", "gate");
        nd2.props.set(
            "verilog_format",
            "assign #@del @@Y = ~( @@A[max:0] & @@B[max:0] );",
        );
        nd2.props.set("template", "name=a1 del=120");
        nd2.pins
            .push(Pin::new("Y", PinDirection::Out, Point::new(40.0, 0.0)));
        nd2.pins.push(Pin::new(
            "A[max:0]",
            PinDirection::In,
            Point::new(-40.0, -20.0),
        ));
        nd2.pins.push(Pin::new(
            "B[max:0]",
            PinDirection::In,
            Point::new(-40.0, 20.0),
        ));
        lib.insert_symbol("nd2.sym", nd2);

        let mut sch = Schematic::default();
        let mut props = Properties::default();
        props.set("name", "x2");
        sch.instances.push(Instance {
            symbol: "nd2.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props,
            raw_text: None,
            embedded_symbol: None,
        });
        for (y, lab) in [(0.0, "Y_NAND"), (-20.0, "A"), (20.0, "B")] {
            let mut wp = Properties::default();
            wp.set("lab", lab);
            sch.wires.push(Wire {
                a: Point::new(if y == 0.0 { 40.0 } else { -40.0 }, y),
                b: Point::new(if y == 0.0 { 80.0 } else { -80.0 }, y),
                props: wp,
            });
        }

        let graph = crate::extract_connectivity(&sch, &lib)?;
        let sym = lib
            .resolve_symbol("nd2.sym")
            .ok_or_else(|| NetlistError::Unsupported("missing symbol".into()))?;
        let mut diags = Vec::new();
        let lines = format_verilog_instance(
            0,
            &sch.instances[0],
            sym,
            &graph,
            "top",
            "",
            &BTreeMap::new(),
            VerilogFormatConfig::default(),
            None,
            &mut diags,
        )?;
        assert_eq!(lines, vec!["assign #120 Y_NAND = ~( A & B );"]);
        Ok(())
    }

    #[test]
    fn formats_vectorized_structural_module_instantiation() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::default();
        let mut inv = Symbol::default();
        inv.props.set("type", "subcircuit");
        inv.props
            .set("template", "name=x1 del=200 delay=\"200 ps\"");
        inv.props.set("generic_type", "delay=time");
        inv.pins
            .push(Pin::new("A", PinDirection::In, Point::new(-20.0, 0.0)));
        inv.pins
            .push(Pin::new("Y", PinDirection::Out, Point::new(20.0, 0.0)));
        lib.insert_symbol("inv.sym", inv);

        let mut sch = Schematic::default();
        let mut props = Properties::default();
        props.set("name", "X[1:0]");
        props.set("del", "10k");
        props.set("delay", "500 ps");
        sch.instances.push(Instance {
            symbol: "inv.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut wa = Properties::default();
        wa.set("lab", "IN[1:0]");
        sch.wires.push(Wire {
            a: Point::new(-20.0, 0.0),
            b: Point::new(-60.0, 0.0),
            props: wa,
        });
        let mut wy = Properties::default();
        wy.set("lab", "OUT[1:0]");
        sch.wires.push(Wire {
            a: Point::new(20.0, 0.0),
            b: Point::new(60.0, 0.0),
            props: wy,
        });

        let graph = crate::extract_connectivity(&sch, &lib)?;
        let sym = lib
            .resolve_symbol("inv.sym")
            .ok_or_else(|| NetlistError::Unsupported("missing symbol".into()))?;
        let mut diags = Vec::new();
        let lines = format_verilog_instance(
            0,
            &sch.instances[0],
            sym,
            &graph,
            "top",
            "",
            &BTreeMap::new(),
            VerilogFormatConfig::default(),
            None,
            &mut diags,
        )?;
        let joined = lines.join("\n");
        assert!(joined.contains(".del ( 10000 )"));
        assert!(!joined.contains("delay"));
        assert!(joined.contains("X_1 (\n .A( IN[1] ),\n .Y( OUT[1] )\n);"));
        assert!(joined.contains("X_0 (\n .A( IN[0] ),\n .Y( OUT[0] )\n);"));
        Ok(())
    }
}
