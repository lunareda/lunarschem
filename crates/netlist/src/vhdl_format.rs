// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! VHDL entity/component headers, generic lists, signal declarations, primitive
//! `vhdl_format=` expansion, and structural component instantiations.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ferroschem_core::{
    InlineEvaluator, Instance, Pin, PinDirection, Properties, Schematic, Symbol, SymbolResolver,
    parse_template_props,
};

use crate::NetlistError;
use crate::bus::expand_label;
use crate::connectivity::{ConnectivityDiagnostic, ConnectivityGraph};
use crate::expr::eval_expr;
use crate::hdl::{
    extract_net_hdl_attrs, parse_spice_eng_number, sanitize_hdl_ident, split_bus_name,
};
use crate::spice_format::{
    basename, eval_inline_if_needed, instance_symbol_ref, is_truthy, resolve_prop, symbol_cell_name,
};
use crate::verilog_format::{
    VerilogFormatConfig, distribute_hdl_pin_nets, expand_instance_names, resolve_pin_name_with_eval,
};

const MAX_TOKEN_RECURSION: usize = 8;

/// A single VHDL `generic` declaration extracted from a symbol template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VhdlGenericDecl {
    pub name: String,
    pub gen_type: String,
    pub value: String,
}

/// A single VHDL `entity` or `component` port declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VhdlPortDecl {
    pub raw_name: String,
    pub base_name: String,
    pub range: Option<String>,
    pub direction: PinDirection,
    pub sig_type: String,
    pub value: Option<String>,
}

/// A single VHDL internal architecture `signal` / `constant` / `variable` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VhdlSignalDecl {
    pub class: String,
    pub base_name: String,
    pub sig_type: String,
    pub range: Option<String>,
    pub ascending: bool,
    pub value: Option<String>,
    pub width: usize,
}

/// Return `true` when a symbol [`Pin`] has `vhdl_ignore=true` (or `1`).
#[must_use]
pub fn is_pin_vhdl_ignored(pin: &Pin) -> bool {
    pin.props.get("vhdl_ignore").is_some_and(is_truthy)
}

/// Convert square bracket indexing (`A[3]`) to VHDL round parentheses (`A(3)`),
/// stripping any leading `'#'` from unnamed nets.
#[must_use]
pub fn to_vhdl_round_brackets(sig: &str) -> String {
    let clean = sig.trim().strip_prefix('#').unwrap_or(sig.trim());
    let mut out = String::with_capacity(clean.len());
    for ch in clean.chars() {
        match ch {
            '[' => out.push('('),
            ']' => out.push(')'),
            other => out.push(other),
        }
    }
    out
}

/// Format a VHDL port or signal type with an optional bus range, matching
/// `reference/xschem/src/vhdl.awk:186-195` & `288-328`.
#[must_use]
pub fn format_vhdl_vector_type(
    sig_type: &str,
    range: &str,
    force_ascending: Option<bool>,
) -> String {
    let base_type = sig_type.trim();
    let is_builtin = matches!(
        base_type.to_ascii_lowercase().as_str(),
        "boolean" | "bit" | "real" | "std_logic" | "integer"
    );
    let prefix = if is_builtin {
        format!("{base_type}_vector (")
    } else {
        format!("{base_type} (")
    };

    let Some((hi, lo)) = range.split_once(':') else {
        return format!("{prefix}{range} downto {range})");
    };
    let hi_t = hi.trim();
    let lo_t = lo.trim();

    let dir_kw = if let Some(asc) = force_ascending {
        if asc { "to" } else { "downto" }
    } else if let (Ok(h), Ok(l)) = (hi_t.parse::<i64>(), lo_t.parse::<i64>()) {
        if h >= l { "downto" } else { "to" }
    } else if (lo_t == "0" || lo_t == "1") && hi_t != "0" {
        "downto"
    } else {
        "to"
    };

    format!("{prefix}{hi_t} {dir_kw} {lo_t})")
}

/// Collapse a list of scalar signal names into a VHDL port-map expression,
/// matching `reference/xschem/src/vhdl.awk:412-468`.
#[must_use]
pub fn collapse_vhdl_bus(bits: &[String], declared_widths: &BTreeMap<String, usize>) -> String {
    if bits.is_empty() {
        return String::new();
    }
    if bits.len() == 1 {
        let single = bits.first().map(String::as_str).unwrap_or("");
        return to_vhdl_round_brackets(single);
    }

    let parsed: Vec<(&str, Option<i64>)> = bits
        .iter()
        .map(|b| {
            let clean = b.strip_prefix('#').unwrap_or(b);
            let (base, idx) = split_bus_name(clean);
            (base, idx.and_then(|s| s.parse::<i64>().ok()))
        })
        .collect();

    if let Some(&(first_base, Some(first_idx))) = parsed.first() {
        let mut desc = true;
        let mut asc = true;
        let mut exp_desc = first_idx;
        let mut exp_asc = first_idx;
        for &(base, idx_opt) in parsed.iter().skip(1) {
            exp_desc -= 1;
            exp_asc += 1;
            if base != first_base || idx_opt != Some(exp_desc) {
                desc = false;
            }
            if base != first_base || idx_opt != Some(exp_asc) {
                asc = false;
            }
        }
        if desc || asc {
            if declared_widths.get(first_base).copied() == Some(bits.len()) {
                return first_base.to_owned();
            }
            let last_idx = parsed.last().and_then(|(_, idx)| *idx).unwrap_or(first_idx);
            let kw = if desc { "downto" } else { "to" };
            return format!("{first_base}({first_idx} {kw} {last_idx})");
        }
    }

    let joined: Vec<String> = bits.iter().map(|b| to_vhdl_round_brackets(b)).collect();
    format!("( {} )", joined.join(" & "))
}

/// Collect VHDL internal architecture signal declarations from `graph` and `sch`,
/// omitting sheet interface ports (`net.is_port` or names in `port_bases`) and
/// VHDL record field expressions containing `'.'`.
#[must_use]
pub fn collect_vhdl_signals(
    graph: &ConnectivityGraph,
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    port_bases: &BTreeSet<String>,
) -> (Vec<VhdlSignalDecl>, BTreeMap<String, usize>) {
    struct SignalGroup {
        class: String,
        base_name: String,
        sig_type: String,
        indices: Vec<i64>,
        raw_range: Option<String>,
        ascending: bool,
        value: Option<String>,
        bit_count: usize,
    }

    let mut groups: Vec<SignalGroup> = Vec::new();
    let mut group_index: BTreeMap<String, usize> = BTreeMap::new();

    for net in graph.nets.values() {
        if net.is_port || net.name.contains('.') {
            continue;
        }
        if net.is_unnamed
            && net.is_noconn
            && net.device_pins.is_empty()
            && net.wire_indices.is_empty()
        {
            continue;
        }

        let attrs = extract_net_hdl_attrs(net, sch, resolver);
        let class = attrs.class.unwrap_or_else(|| "signal".to_owned());
        let sig_type = attrs.sig_type.unwrap_or_else(|| "std_logic".to_owned());
        let clean_value = attrs.value.filter(|v| !v.trim().is_empty());

        if net.is_unnamed {
            let base = net.name.strip_prefix('#').unwrap_or(&net.name).to_owned();
            if port_bases.contains(&base) {
                continue;
            }
            let width = net.bus_width.max(1);
            let indices = if width > 1 {
                (0..i64::try_from(width).unwrap_or(1)).rev().collect()
            } else {
                Vec::new()
            };
            let pos = *group_index.entry(base.clone()).or_insert_with(|| {
                let idx = groups.len();
                groups.push(SignalGroup {
                    class: class.clone(),
                    base_name: base,
                    sig_type: sig_type.clone(),
                    indices: Vec::new(),
                    raw_range: None,
                    ascending: false,
                    value: clean_value.clone(),
                    bit_count: 0,
                });
                idx
            });
            if let Some(g) = groups.get_mut(pos) {
                g.indices.extend(indices);
                g.bit_count = g.bit_count.saturating_add(width);
            }
            continue;
        }

        let (_, net_raw_range) = split_bus_name(&net.name);
        let net_ascending = net_raw_range.is_some_and(|r| {
            r.split_once(':').is_some_and(|(a, b)| {
                a.trim()
                    .parse::<i64>()
                    .ok()
                    .zip(b.trim().parse::<i64>().ok())
                    .is_some_and(|(x, y)| x < y)
            })
        });

        let bits = match expand_label(&net.name) {
            Ok(exp) if !exp.is_empty() => exp.items,
            _ => vec![net.name.clone()],
        };

        for bit in bits {
            let clean_bit = bit.strip_prefix('#').unwrap_or(&bit);
            let (base, opt_idx) = split_bus_name(clean_bit);
            if base.is_empty() || port_bases.contains(base) {
                continue;
            }

            let pos = if let Some(&existing) = group_index.get(base) {
                existing
            } else {
                let p = groups.len();
                group_index.insert(base.to_owned(), p);
                groups.push(SignalGroup {
                    class: class.clone(),
                    base_name: base.to_owned(),
                    sig_type: sig_type.clone(),
                    indices: Vec::new(),
                    raw_range: None,
                    ascending: net_ascending,
                    value: clean_value.clone(),
                    bit_count: 0,
                });
                p
            };

            let Some(g) = groups.get_mut(pos) else {
                continue;
            };
            if g.sig_type == "std_logic" && sig_type != "std_logic" {
                g.sig_type = sig_type.clone();
            }
            if g.class == "signal" && class != "signal" {
                g.class = class.clone();
            }
            if g.value.is_none() && clean_value.is_some() {
                g.value = clean_value.clone();
            }
            g.bit_count = g.bit_count.saturating_add(1);

            if let Some(idx_str) = opt_idx {
                if let Ok(parsed) = idx_str.parse::<i64>() {
                    g.indices.push(parsed);
                } else {
                    g.raw_range = Some(idx_str.to_owned());
                }
            }
        }
    }

    let mut decls = Vec::with_capacity(groups.len());
    let mut widths = BTreeMap::new();
    for mut g in groups {
        let range = if let Some(raw_r) = g.raw_range {
            Some(raw_r)
        } else if !g.indices.is_empty() {
            g.indices.sort_unstable();
            g.indices.dedup();
            let lo = g.indices.first().copied().unwrap_or(0);
            let hi = g.indices.last().copied().unwrap_or(lo);
            if g.ascending {
                Some(format!("{lo}:{hi}"))
            } else {
                Some(format!("{hi}:{lo}"))
            }
        } else {
            None
        };
        let width = if !g.indices.is_empty() {
            g.indices.len()
        } else {
            g.bit_count.max(1)
        };
        let formatted_val = g
            .value
            .map(|v| format_vhdl_signal_value(&v, &g.sig_type, range.is_some()));

        widths.insert(g.base_name.clone(), width);
        decls.push(VhdlSignalDecl {
            class: g.class,
            base_name: g.base_name,
            sig_type: g.sig_type,
            range,
            ascending: g.ascending,
            value: formatted_val,
            width,
        });
    }

    (decls, widths)
}

fn format_vhdl_signal_value(raw: &str, sig_type: &str, is_vector: bool) -> String {
    let lower = sig_type.to_ascii_lowercase();
    if !lower.contains("std_logic") && !lower.contains("bit") {
        return raw.to_owned();
    }
    let sep = if is_vector { '"' } else { '\'' };
    if raw.contains(sep) {
        raw.to_owned()
    } else {
        format!("{sep}{raw}{sep}")
    }
}

/// Extract VHDL `generic (...)` declarations from `sym.props["template"]` and `generic_type=`,
/// matching `reference/xschem/src/token.c::print_generic`.
#[must_use]
pub fn extract_vhdl_generics(sym: &Symbol) -> Vec<VhdlGenericDecl> {
    let Some(template_str) = sym.props.get("template") else {
        return Vec::new();
    };
    let template_props = parse_template_props(template_str);
    let generic_types = sym
        .props
        .get("generic_type")
        .map(parse_template_props)
        .unwrap_or_default();

    let mut out = Vec::new();
    for (idx, (k, v)) in template_props.iter().enumerate() {
        if idx == 0 || k == "name" || v.is_empty() {
            continue;
        }
        let gen_type = generic_types
            .get(k)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("integer");
        let value = if gen_type == "string" {
            format!("\"{v}\"")
        } else if gen_type == "time" {
            v.to_owned()
        } else {
            parse_spice_eng_number(v).unwrap_or_else(|| v.to_owned())
        };
        out.push(VhdlGenericDecl {
            name: k.to_owned(),
            gen_type: gen_type.to_owned(),
            value,
        });
    }
    out
}

/// Emit a VHDL `entity <name> is` or `component <name>` header with optional `generic (...)`,
/// `port (...)`, and `port_attributes` blocks.
pub fn emit_vhdl_header(
    out: &mut String,
    keyword: &str,
    name: &str,
    generics: &[VhdlGenericDecl],
    ports: &[VhdlPortDecl],
    port_attributes: &[String],
) {
    if keyword == "entity" {
        let _ = writeln!(out, "entity {name} is");
    } else {
        let _ = writeln!(out, "component {name}");
    }

    if !generics.is_empty() {
        let _ = writeln!(out, "generic (");
        for (idx, generic) in generics.iter().enumerate() {
            let semi = if idx + 1 < generics.len() { " ;" } else { "" };
            let _ = writeln!(
                out,
                "  {} : {} := {}{semi}",
                generic.name, generic.gen_type, generic.value
            );
        }
        let _ = writeln!(out, ");");
    }

    if !ports.is_empty() {
        let _ = writeln!(out, "port (");
        for (idx, port) in ports.iter().enumerate() {
            let semi = if idx + 1 < ports.len() { " ;" } else { "" };
            let dir = match port.direction {
                PinDirection::In => "in",
                PinDirection::Out => "out",
                PinDirection::InOut | PinDirection::Custom(_) => "inout",
            };
            let ty = match port.range.as_deref() {
                Some(r) => format_vhdl_vector_type(&port.sig_type, r, None),
                None => port.sig_type.clone(),
            };
            if let Some(val) = port.value.as_deref().filter(|v| !v.trim().is_empty()) {
                let _ = writeln!(out, "  {} : {dir} {ty} := {val}{semi}", port.base_name);
            } else {
                let _ = writeln!(out, "  {} : {dir} {ty}{semi}", port.base_name);
            }
        }
        let _ = writeln!(out, ");");
    }

    for attr in port_attributes {
        let _ = writeln!(out, "{attr}");
    }

    if keyword == "entity" {
        let _ = writeln!(out, "end {name} ;");
    } else {
        let _ = writeln!(out, "end component ;");
    }
}

/// Expand a single VHDL primitive (`vhdl_format=`) or structural component instantiation.
#[allow(clippy::too_many_arguments)]
pub fn format_vhdl_instance<'e>(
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
        .get("vhdl_format")
        .or_else(|| sym.props.get("vhdl_format"))
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(format_str) = raw_fmt {
        return format_vhdl_primitive(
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

    format_vhdl_component_inst(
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
fn format_vhdl_primitive<'e>(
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
        if is_pin_vhdl_ignored(pin) {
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
        let ctx = VhdlFormatContext {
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
        let mut expanded = expand_vhdl_format(format_str, &ctx, 0, &mut active_tokens);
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
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                out_lines.push(trimmed.to_owned());
            }
        }
    }

    Ok(out_lines)
}

#[allow(clippy::too_many_arguments)]
fn format_vhdl_component_inst<'e>(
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

    let comp_name = sanitize_hdl_ident(symbol_cell_name(&instance_symbol_ref(inst)));
    let generic_types = sym
        .props
        .get("generic_type")
        .map(parse_template_props)
        .unwrap_or_default();

    let mut inst_generics: Vec<(String, String)> = Vec::new();
    for (k, v) in inst.props.iter() {
        if k == "name"
            || v.is_empty()
            || template_props.get(k).is_none()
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
        } else if gtype == Some("time") {
            evaluated
        } else {
            parse_spice_eng_number(&evaluated).unwrap_or(evaluated)
        };
        inst_generics.push((k.to_owned(), formatted_val));
    }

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

    let mut seen_pins = BTreeSet::new();
    let mut port_bindings: Vec<(String, Vec<Vec<String>>)> = Vec::new();
    for (pin_idx, pin) in sym.pins.iter().enumerate() {
        if is_pin_vhdl_ignored(pin) {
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
        let per_elem = distribute_hdl_pin_nets(raw_name, &resolved_pin, raw_net, elem_count)?;
        port_bindings.push((resolved_pin, per_elem));
    }

    let mut out = String::new();
    for (elem_idx, scalar_name) in inst_names.iter().enumerate() {
        let inst_ident = sanitize_vhdl_inst_name(scalar_name);
        let _ = writeln!(out, "{inst_ident} : {comp_name}");
        if !inst_generics.is_empty() {
            let _ = writeln!(out, "generic map (");
            for (g_idx, (gk, gv)) in inst_generics.iter().enumerate() {
                let comma = if g_idx + 1 < inst_generics.len() {
                    " ,"
                } else {
                    ""
                };
                let _ = writeln!(out, "   {gk} => {gv}{comma}");
            }
            let _ = writeln!(out, ")");
        }
        let _ = writeln!(out, "port map (");
        for (p_idx, (pin_name, per_elem)) in port_bindings.iter().enumerate() {
            let formal = format_vhdl_formal_port(pin_name);
            let bits = per_elem.get(elem_idx).map(Vec::as_slice).unwrap_or(&[]);
            let net_expr = collapse_vhdl_bus(bits, declared_widths);
            let comma = if p_idx + 1 < port_bindings.len() {
                " ,"
            } else {
                ""
            };
            let _ = writeln!(out, "   {formal} => {net_expr}{comma}");
        }
        let _ = writeln!(out, ");");
        if elem_idx + 1 < elem_count {
            let _ = writeln!(out);
        }
    }

    Ok(out.lines().map(str::to_owned).collect())
}

fn sanitize_vhdl_inst_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        match ch {
            '[' => out.push_str("_X_"),
            ']' => {}
            other => out.push(other),
        }
    }
    out
}

fn format_vhdl_formal_port(pin_name: &str) -> String {
    let (base, opt_range) = split_bus_name(pin_name);
    if let Some(range) = opt_range
        && let Some((hi, lo)) = range.split_once(':')
        && hi.trim() == lo.trim()
    {
        return format!("{base}({})", hi.trim());
    }
    base.to_owned()
}

struct VhdlFormatContext<'a> {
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

fn expand_vhdl_format(
    input: &str,
    ctx: &VhdlFormatContext<'_>,
    depth: usize,
    active_tokens: &mut Vec<String>,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            if let Some((_, next_ch)) = chars.next()
                && next_ch != '\n'
            {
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
        resolve_vhdl_token(ch, name, ctx, depth, active_tokens, &mut out);
    }

    out
}

fn resolve_vhdl_token(
    prefix: char,
    name: &str,
    ctx: &VhdlFormatContext<'_>,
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
                if is_pin_vhdl_ignored(pin) || !seen.insert(pin.name.as_str()) {
                    continue;
                }
                if let Some(expr) = format_vhdl_pin_bits(pin_idx, ctx) {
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
            .position(|p| p.name == pin_name && !is_pin_vhdl_ignored(p))
            && let Some(expr) = format_vhdl_pin_bits(pin_idx, ctx)
        {
            out.push_str(&expr);
        }
        return;
    }

    if let Some(pin_expr) = name.strip_prefix('#') {
        resolve_vhdl_hash_pin(pin_expr, ctx, out);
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
            let nested = expand_vhdl_format(v, ctx, depth + 1, active_tokens);
            active_tokens.pop();
            out.push_str(&nested);
        } else {
            out.push_str(v);
        }
    } else if prefix == '%' {
        out.push_str(name);
    }
}

fn resolve_vhdl_hash_pin(pin_expr: &str, ctx: &VhdlFormatContext<'_>, out: &mut String) {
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
            if !is_pin_vhdl_ignored(pin)
                && let Some(expr) = format_vhdl_pin_bits(idx, ctx)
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

fn format_vhdl_pin_bits(pin_idx: usize, ctx: &VhdlFormatContext<'_>) -> Option<String> {
    let per_elem = ctx.pin_signals.get(pin_idx)?.as_ref()?;
    let bits = per_elem.get(ctx.elem_idx)?;
    if ctx.elem_count == 1 && bits.len() > 1 {
        Some(collapse_vhdl_bus(bits, ctx.declared_widths))
    } else {
        bits.first().map(|s| to_vhdl_round_brackets(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferroschem_core::{MemoryLibrary, Point, Rotation, Schematic, SymbolResolver, Wire};

    #[test]
    fn formats_vhdl_vector_types_and_collapses_buses() {
        assert_eq!(
            format_vhdl_vector_type("std_logic", "7:0", None),
            "std_logic_vector (7 downto 0)"
        );
        assert_eq!(
            format_vhdl_vector_type("std_logic", "0:7", None),
            "std_logic_vector (0 to 7)"
        );
        assert_eq!(
            format_vhdl_vector_type("std_logic", "width-1:0", None),
            "std_logic_vector (width-1 downto 0)"
        );
        assert_eq!(
            format_vhdl_vector_type("my_array", "3:0", None),
            "my_array (3 downto 0)"
        );

        let mut widths = BTreeMap::new();
        widths.insert("DIN".to_owned(), 4);
        let full: Vec<String> = (0..4).rev().map(|i| format!("DIN[{i}]")).collect();
        assert_eq!(collapse_vhdl_bus(&full, &widths), "DIN");

        let slice = vec!["DIN[3]".to_owned(), "DIN[2]".to_owned()];
        assert_eq!(collapse_vhdl_bus(&slice, &widths), "DIN(3 downto 2)");

        let concat = vec!["A[1]".to_owned(), "B".to_owned()];
        assert_eq!(collapse_vhdl_bus(&concat, &widths), "( A(1) & B )");
    }

    #[test]
    fn emits_vhdl_headers_primitives_and_component_instantiations() -> Result<(), NetlistError> {
        let mut sym = Symbol::default();
        sym.props.set(
            "template",
            "name=x1 width=8 delay=\"400 ps\" datafile=ram.list",
        );
        sym.props.set("generic_type", "delay=time datafile=string");
        let gens = extract_vhdl_generics(&sym);
        let ports = vec![VhdlPortDecl {
            raw_name: "DATA_OUT[width-1:0]".into(),
            base_name: "DATA_OUT".into(),
            range: Some("width-1:0".into()),
            direction: PinDirection::Out,
            sig_type: "std_logic".into(),
            value: None,
        }];
        let mut header = String::new();
        emit_vhdl_header(&mut header, "component", "sync_reg", &gens, &ports, &[]);
        assert!(header.contains("component sync_reg\ngeneric ("));
        assert!(header.contains("  width : integer := 8 ;"));
        assert!(header.contains("  delay : time := 400 ps ;"));
        assert!(header.contains("  datafile : string := \"ram.list\""));
        assert!(header.contains("  DATA_OUT : out std_logic_vector (width-1 downto 0)"));
        assert!(header.contains("end component ;"));

        let mut lib = MemoryLibrary::default();
        let mut nd2 = Symbol::default();
        nd2.props.set("type", "gate");
        nd2.props.set(
            "vhdl_format",
            "@@Y <= @@A[max:0] nand @@B[max:0] after @del ps;",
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
        let nd2_sym = lib
            .resolve_symbol("nd2.sym")
            .ok_or_else(|| NetlistError::Unsupported("missing nd2".into()))?;
        let mut diags = Vec::new();
        let lines = format_vhdl_instance(
            0,
            &sch.instances[0],
            nd2_sym,
            &graph,
            "top",
            "",
            &BTreeMap::new(),
            VerilogFormatConfig::default(),
            None,
            &mut diags,
        )?;
        assert_eq!(lines, vec!["Y_NAND <= A nand B after 120 ps;"]);
        Ok(())
    }
}
