// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Shared HDL (Verilog & VHDL) bus collapsing, identifier sanitization, signal collection,
//! SPICE engineering number normalization, and instance ignore classification.

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_core::{InlineEvaluator, Schematic, Symbol, SymbolResolver, parse_template_props};

use crate::NetlistError;
use crate::bus::expand_label;
use crate::connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, InstanceIgnoreMode, SymbolRole,
};
use crate::spice_format::{eval_inline_if_needed, is_truthy};

/// Structured internal signal declaration extracted from a schematic [`ConnectivityGraph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalDecl {
    pub base_name: String,
    pub sig_type: String,
    pub delay: Option<String>,
    pub range: Option<String>,
    pub value: Option<String>,
    pub width: usize,
}

/// Classification of a collapsed bus expression for HDL port mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BusExprKind {
    Scalar(String),
    FullBus(String),
    Slice { base: String, msb: i64, lsb: i64 },
    Concat(Vec<String>),
}

/// Target HDL dialect for [`resolve_hdl_ignore_mode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdlIgnoreTarget {
    Verilog,
    Vhdl,
}

/// Split a bus or indexed signal name into `(base_name, bracket_range)`.
///
/// Examples:
/// - `"A[3:0]"` -> `("A", Some("3:0"))`
/// - `"A[2]"` -> `("A", Some("2"))`
/// - `"LDY1[7:0][1:0]"` -> `("LDY1", Some("7:0][1:0"))`
/// - `"CLK"` -> `("CLK", None)`
#[must_use]
pub fn split_bus_name(name: &str) -> (&str, Option<&str>) {
    let trimmed = name.trim();
    let Some(open_idx) = trimmed.find('[') else {
        return (trimmed, None);
    };
    let Some(close_idx) = trimmed.rfind(']') else {
        return (trimmed, None);
    };
    if close_idx <= open_idx {
        return (trimmed, None);
    }
    let base = trimmed.get(..open_idx).unwrap_or(trimmed).trim();
    let range = trimmed.get(open_idx + 1..close_idx).unwrap_or("").trim();
    if range.is_empty() {
        (base, None)
    } else {
        (base, Some(range))
    }
}

/// Sanitize a schematic/symbol/instance identifier for HDL output.
///
/// - Strips a leading `'#'` (unnamed SPICE/xschem nets like `#net1` -> `net1`).
/// - Converts scalarized array brackets (`X[0]` -> `X_0`).
/// - Normalizes generator-style names (`gen(a,b)` -> `gen_a_b`, stripping trailing `_`).
#[must_use]
pub fn sanitize_hdl_ident(raw: &str) -> String {
    let trimmed = raw.trim();
    let no_hash = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !no_hash.contains('(') && !no_hash.contains('.') && !no_hash.contains(',') {
        let mut out = String::with_capacity(no_hash.len());
        for ch in no_hash.chars() {
            match ch {
                '[' => out.push('_'),
                ']' => {}
                ':' => out.push_str("_slot_"),
                other => out.push(other),
            }
        }
        return out;
    }

    let mut out = String::with_capacity(no_hash.len());
    let mut prev_underscore = false;
    for ch in no_hash.chars() {
        match ch {
            '[' => {
                out.push('_');
                prev_underscore = true;
            }
            ']' => {}
            '(' | ')' | ',' | '.' => {
                if !prev_underscore {
                    out.push('_');
                    prev_underscore = true;
                }
            }
            ' ' | '\t' if prev_underscore => {}
            other => {
                out.push(other);
                prev_underscore = other == '_';
            }
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// Convert a SPICE engineering-suffixed numeric literal (e.g. `"10k"`, `"1.5u"`, `"100p"`)
/// into a plain numeric literal string suitable for Verilog/VHDL parameters.
///
/// Returns `None` for non-numeric identifiers, expressions, or sized HDL literals (e.g. `"4'b1010"`).
#[must_use]
pub fn parse_spice_eng_number(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.contains('\'') {
        return None;
    }
    let first = s.as_bytes().first().copied()?;
    if !matches!(first, b'0'..=b'9' | b'+' | b'-' | b'.') {
        return None;
    }

    let mut idx = 0usize;
    let bytes = s.as_bytes();
    if matches!(bytes.get(idx), Some(b'+' | b'-')) {
        idx += 1;
    }
    let mut saw_digit = false;
    while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
        saw_digit = true;
        idx += 1;
    }
    if bytes.get(idx) == Some(&b'.') {
        idx += 1;
        while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
            saw_digit = true;
            idx += 1;
        }
    }
    if !saw_digit {
        return None;
    }

    // Optional scientific exponent (`e+3`, `E-6`).
    let after_mantissa = idx;
    if matches!(bytes.get(idx), Some(b'e' | b'E')) {
        let mut e_idx = idx + 1;
        if matches!(bytes.get(e_idx), Some(b'+' | b'-')) {
            e_idx += 1;
        }
        let exp_start = e_idx;
        while bytes.get(e_idx).is_some_and(u8::is_ascii_digit) {
            e_idx += 1;
        }
        if e_idx > exp_start {
            idx = e_idx;
        } else {
            idx = after_mantissa;
        }
    }

    let num_part = s.get(..idx)?;
    let suffix = s.get(idx..)?.trim();
    if suffix.is_empty() {
        return None;
    }

    let base_val: f64 = num_part.parse().ok()?;
    let lower = suffix.to_ascii_lowercase();
    let mult = if lower.starts_with("meg") {
        1e6
    } else if lower.starts_with('a') {
        1e-18
    } else if lower.starts_with('f') {
        1e-15
    } else if lower.starts_with('p') {
        1e-12
    } else if lower.starts_with('n') {
        1e-9
    } else if lower.starts_with('u') {
        1e-6
    } else if lower.starts_with('m') {
        1e-3
    } else if lower.starts_with('k') {
        1e3
    } else if lower.starts_with('g') {
        1e9
    } else if lower.starts_with('t') {
        1e12
    } else {
        return None;
    };

    let scaled = base_val * mult;
    if !scaled.is_finite() {
        return None;
    }
    Some(format_clean_hdl_float(scaled))
}

fn format_clean_hdl_float(val: f64) -> String {
    if val == 0.0 {
        return "0".to_owned();
    }
    let sci = format!("{val:.11e}");
    let rounded: f64 = sci.parse().unwrap_or(val);
    if rounded == 0.0 {
        return "0".to_owned();
    }
    let abs = rounded.abs();
    if (1e-4..1e9).contains(&abs) {
        if (rounded - rounded.trunc()).abs() < 1e-12 * abs.max(1.0) {
            return format!("{rounded:.0}");
        }
        return format!("{rounded}");
    }
    if let Some((mantissa, exp)) = sci.split_once('e') {
        let trimmed = mantissa.trim_end_matches('0').trim_end_matches('.');
        format!("{trimmed}e{exp}")
    } else {
        sci
    }
}

/// Separate an optional leading `#delay` token from a `verilog_type` declaration
/// (e.g. `"wire #20"` -> `("wire", Some("#20"))`, `"reg real"` -> `("reg real", None)`).
#[must_use]
pub fn split_verilog_type_and_delay(raw: &str) -> (String, Option<String>) {
    let mut type_parts = Vec::new();
    let mut delay: Option<String> = None;
    for tok in raw.split_whitespace() {
        if delay.is_none() && tok.starts_with('#') {
            delay = Some(tok.to_owned());
        } else {
            type_parts.push(tok);
        }
    }
    let sig_type = if type_parts.is_empty() {
        "wire".to_owned()
    } else {
        type_parts.join(" ")
    };
    (sig_type, delay)
}

/// Collect Verilog internal signal declarations from `graph` and `sch`.
///
/// Mirrors `reference/xschem/src/node_hash.c::print_verilog_signals` and
/// `reference/xschem/src/verilog.awk`:
/// - Skips sheet interface ports (`net.is_port`).
/// - Strips leading `'#'` on unnamed nets (`#net1` -> `net1`), emitting `[width-1:0]` when multi-bit.
/// - Groups expanded scalar bits (e.g. `A[0]..A[7]`) into one [`SignalDecl`] per base signal.
/// - Returns `(declarations, declared_internal_widths)` where `declared_internal_widths` maps
///   each internal base signal name to its total bit width (used by [`collapse_verilog_bus`]).
#[must_use]
pub fn collect_verilog_signals(
    graph: &ConnectivityGraph,
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
) -> (Vec<SignalDecl>, BTreeMap<String, usize>) {
    struct SignalGroup {
        base_name: String,
        sig_type: String,
        delay: Option<String>,
        value: Option<String>,
        indices: Vec<i64>,
        raw_2d_range: Option<String>,
        bit_count: usize,
    }

    let mut groups: Vec<SignalGroup> = Vec::new();
    let mut group_index: BTreeMap<String, usize> = BTreeMap::new();

    for net in graph.nets.values() {
        if net.is_port {
            continue;
        }
        // Skip isolated unnamed noconn markers that attach to no wire or device pin.
        if net.is_unnamed
            && net.is_noconn
            && net.device_pins.is_empty()
            && net.wire_indices.is_empty()
        {
            continue;
        }

        let attrs = extract_net_hdl_attrs(net, sch, resolver);
        let (sig_type, delay) =
            split_verilog_type_and_delay(attrs.verilog_type.as_deref().unwrap_or("wire"));
        let clean_value = attrs.value.filter(|v| !v.trim().is_empty());

        if net.is_unnamed {
            let base = net.name.strip_prefix('#').unwrap_or(&net.name).to_owned();
            let width = net.bus_width.max(1);
            let indices = if width > 1 {
                (0..i64::try_from(width).unwrap_or(1)).rev().collect()
            } else {
                Vec::new()
            };
            let idx = *group_index.entry(base.clone()).or_insert_with(|| {
                let pos = groups.len();
                groups.push(SignalGroup {
                    base_name: base,
                    sig_type: sig_type.clone(),
                    delay: delay.clone(),
                    value: clean_value.clone(),
                    indices: Vec::new(),
                    raw_2d_range: None,
                    bit_count: 0,
                });
                pos
            });
            if let Some(g) = groups.get_mut(idx) {
                g.indices.extend(indices);
                g.bit_count = g.bit_count.saturating_add(width);
            }
            continue;
        }

        let (_, net_raw_range) = split_bus_name(&net.name);
        let is_2d = net_raw_range.is_some_and(|r| r.contains("]["));
        let bits = match expand_label(&net.name) {
            Ok(exp) if !exp.is_empty() => exp.items,
            _ => vec![net.name.clone()],
        };

        for bit in bits {
            let clean_bit = bit.strip_prefix('#').unwrap_or(&bit);
            let (base, opt_idx) = split_bus_name(clean_bit);
            if base.is_empty() {
                continue;
            }
            let pos = if let Some(&existing) = group_index.get(base) {
                existing
            } else {
                let p = groups.len();
                group_index.insert(base.to_owned(), p);
                groups.push(SignalGroup {
                    base_name: base.to_owned(),
                    sig_type: sig_type.clone(),
                    delay: delay.clone(),
                    value: clean_value.clone(),
                    indices: Vec::new(),
                    raw_2d_range: None,
                    bit_count: 0,
                });
                p
            };

            let Some(g) = groups.get_mut(pos) else {
                continue;
            };
            if g.sig_type == "wire" && sig_type != "wire" {
                g.sig_type = sig_type.clone();
            }
            if g.delay.is_none() && delay.is_some() {
                g.delay = delay.clone();
            }
            if g.value.is_none() && clean_value.is_some() {
                g.value = clean_value.clone();
            }
            g.bit_count = g.bit_count.saturating_add(1);

            if is_2d {
                if let Some(r2d) = net_raw_range {
                    g.raw_2d_range = Some(r2d.to_owned());
                }
            } else if let Some(idx_str) = opt_idx {
                if let Ok(parsed) = idx_str.parse::<i64>() {
                    g.indices.push(parsed);
                } else {
                    // Symbolic range like `bus[width-1:0]`
                    g.raw_2d_range = Some(idx_str.to_owned());
                }
            }
        }
    }

    let mut decls = Vec::with_capacity(groups.len());
    let mut widths = BTreeMap::new();
    for mut g in groups {
        let range = if let Some(raw_r) = g.raw_2d_range {
            Some(raw_r)
        } else if !g.indices.is_empty() {
            g.indices.sort_unstable();
            g.indices.dedup();
            let lo = g.indices.first().copied().unwrap_or(0);
            let hi = g.indices.last().copied().unwrap_or(lo);
            Some(format!("{hi}:{lo}"))
        } else {
            None
        };
        let width = if !g.indices.is_empty() {
            g.indices.len()
        } else {
            g.bit_count.max(1)
        };
        widths.insert(g.base_name.clone(), width);
        decls.push(SignalDecl {
            base_name: g.base_name,
            sig_type: g.sig_type,
            delay: g.delay,
            range,
            value: g.value,
            width,
        });
    }

    (decls, widths)
}

pub(crate) struct NetHdlAttrs {
    pub(crate) verilog_type: Option<String>,
    pub(crate) sig_type: Option<String>,
    pub(crate) class: Option<String>,
    pub(crate) value: Option<String>,
}

pub(crate) fn extract_net_hdl_attrs(
    net: &crate::connectivity::Net,
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
) -> NetHdlAttrs {
    let mut verilog_type: Option<String> = None;
    let mut sig_type: Option<String> = None;
    let mut class: Option<String> = None;
    let mut value: Option<String> = None;

    for &inst_idx in &net.label_instances {
        let Some(inst) = sch.instances.get(inst_idx) else {
            continue;
        };
        let sym = ferroschem_core::resolve_instance_symbol(inst, resolver);
        let tmpl = sym
            .and_then(|s| s.props.get("template"))
            .map(parse_template_props)
            .unwrap_or_default();

        if verilog_type.is_none() {
            verilog_type = inst
                .props
                .get("verilog_type")
                .or_else(|| tmpl.get("verilog_type"))
                .or_else(|| sym.and_then(|s| s.props.get("verilog_type")))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if sig_type.is_none() {
            sig_type = inst
                .props
                .get("sig_type")
                .or_else(|| tmpl.get("sig_type"))
                .or_else(|| sym.and_then(|s| s.props.get("sig_type")))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if class.is_none() {
            class = inst
                .props
                .get("class")
                .or_else(|| tmpl.get("class"))
                .or_else(|| sym.and_then(|s| s.props.get("class")))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if value.is_none() {
            value = inst
                .props
                .get("value")
                .or_else(|| tmpl.get("value"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
    }

    for &wire_idx in &net.wire_indices {
        let Some(wire) = sch.wires.get(wire_idx) else {
            continue;
        };
        if verilog_type.is_none() {
            verilog_type = wire
                .props
                .get("verilog_type")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if sig_type.is_none() {
            sig_type = wire
                .props
                .get("sig_type")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if class.is_none() {
            class = wire
                .props
                .get("class")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if value.is_none() {
            value = wire
                .props
                .get("value")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
    }

    NetHdlAttrs {
        verilog_type,
        sig_type,
        class,
        value,
    }
}

/// Analyze and collapse a list of scalar signal names into a structured [`BusExprKind`],
/// matching `reference/xschem/src/verilog.awk` (`check2` + `compact_label`).
#[must_use]
pub fn classify_verilog_bus(
    bits: &[String],
    declared_widths: &BTreeMap<String, usize>,
) -> BusExprKind {
    if bits.is_empty() {
        return BusExprKind::Scalar(String::new());
    }
    if bits.len() == 1 {
        let single = bits.first().map(String::as_str).unwrap_or("");
        return BusExprKind::Scalar(single.strip_prefix('#').unwrap_or(single).to_owned());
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
        let mut is_contiguous_desc = true;
        let mut expected = first_idx;
        for &(base, idx_opt) in parsed.iter().skip(1) {
            expected -= 1;
            if base != first_base || idx_opt != Some(expected) {
                is_contiguous_desc = false;
                break;
            }
        }
        if is_contiguous_desc {
            let last_idx = expected;
            if declared_widths.get(first_base).copied() == Some(bits.len()) {
                return BusExprKind::FullBus(first_base.to_owned());
            }
            return BusExprKind::Slice {
                base: first_base.to_owned(),
                msb: first_idx,
                lsb: last_idx,
            };
        }
    }

    let cleaned = bits
        .iter()
        .map(|b| b.strip_prefix('#').unwrap_or(b).to_owned())
        .collect();
    BusExprKind::Concat(cleaned)
}

/// Format a list of scalar net bits as a Verilog signal/port expression, honoring
/// `declared_widths` (to collapse full internal buses to `base`) and `bitblast`
/// (mirroring `verilog.awk`'s `compact_label`).
#[must_use]
pub fn collapse_verilog_bus(
    bits: &[String],
    declared_widths: &BTreeMap<String, usize>,
    bitblast: bool,
) -> String {
    if bitblast {
        return compact_bitblast_verilog(bits);
    }
    match classify_verilog_bus(bits, declared_widths) {
        BusExprKind::Scalar(s) | BusExprKind::FullBus(s) => s,
        BusExprKind::Slice { base, msb, lsb } => format!("{base}[{msb}:{lsb}]"),
        BusExprKind::Concat(items) => format!("{{{}}}", items.join(",")),
    }
}

fn compact_bitblast_verilog(bits: &[String]) -> String {
    if bits.is_empty() {
        return String::new();
    }
    if bits.len() == 1 {
        let s = bits.first().map(String::as_str).unwrap_or("");
        return s.strip_prefix('#').unwrap_or(s).to_owned();
    }

    let mut runs: Vec<String> = Vec::new();
    let mut run_base: Option<&str> = None;
    let mut run_start: i64 = 0;
    let mut run_last: i64 = 0;

    let flush_run = |runs: &mut Vec<String>, base_opt: &mut Option<&str>, start: i64, last: i64| {
        if let Some(base) = base_opt.take() {
            if start == last {
                runs.push(format!("{base}[{start}]"));
            } else {
                runs.push(format!("{base}[{start}:{last}]"));
            }
        }
    };

    for raw in bits {
        let clean = raw.strip_prefix('#').unwrap_or(raw);
        let (base, idx_opt) = split_bus_name(clean);
        if let Some(idx) = idx_opt.and_then(|s| s.parse::<i64>().ok()) {
            match run_base {
                Some(cur_base)
                    if cur_base == base && (idx + 1 == run_last || idx - 1 == run_last) =>
                {
                    run_last = idx;
                }
                _ => {
                    flush_run(&mut runs, &mut run_base, run_start, run_last);
                    run_base = Some(base);
                    run_start = idx;
                    run_last = idx;
                }
            }
        } else {
            flush_run(&mut runs, &mut run_base, run_start, run_last);
            runs.push(clean.to_owned());
        }
    }
    flush_run(&mut runs, &mut run_base, run_start, run_last);

    if runs.len() == 1 {
        runs.into_iter().next().unwrap_or_default()
    } else {
        format!("{{{}}}", runs.join(","))
    }
}

/// Evaluate instance-level `verilog_ignore`/`vhdl_ignore`, `short`, and `lvs_ignore`
/// for every instance in `schematic` (evaluating `tcleval(...)`/`lua(...)` when needed).
#[allow(clippy::too_many_arguments)]
pub fn classify_hdl_sheet_instances<'e>(
    schematic: &Schematic,
    schematic_name: &str,
    hier_path: &str,
    resolver: &dyn SymbolResolver,
    target: HdlIgnoreTarget,
    lvs_ignore: bool,
    strict_scripts: bool,
    mut evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    diagnostics: &mut Vec<ConnectivityDiagnostic>,
) -> Result<Vec<InstanceIgnoreMode>, NetlistError> {
    let ignore_key = match target {
        HdlIgnoreTarget::Verilog => "verilog_ignore",
        HdlIgnoreTarget::Vhdl => "vhdl_ignore",
    };

    let mut modes = Vec::with_capacity(schematic.instances.len());
    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = ferroschem_core::resolve_instance_symbol(inst, resolver) else {
            modes.push(InstanceIgnoreMode::Emit);
            continue;
        };

        if sym.props.get("type").map(str::trim) == Some("short")
            || inst.props.get("short").is_some_and(is_truthy)
        {
            modes.push(InstanceIgnoreMode::Short);
            continue;
        }

        let template_props = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();

        let mut mode = InstanceIgnoreMode::Emit;
        if let Some(raw) = inst
            .props
            .get(ignore_key)
            .or_else(|| template_props.get(ignore_key))
            .or_else(|| sym.props.get(ignore_key))
        {
            let eval = eval_inline_if_needed(
                raw,
                evaluator.as_deref_mut(),
                idx,
                Some(inst),
                Some(sym),
                schematic_name,
                hier_path,
                strict_scripts,
                diagnostics,
            )?;
            mode = parse_hdl_ignore_mode(&eval);
        }

        if mode == InstanceIgnoreMode::Emit
            && lvs_ignore
            && let Some(raw_lvs) = inst
                .props
                .get("lvs_ignore")
                .or_else(|| template_props.get("lvs_ignore"))
                .or_else(|| sym.props.get("lvs_ignore"))
        {
            let eval = eval_inline_if_needed(
                raw_lvs,
                evaluator.as_deref_mut(),
                idx,
                Some(inst),
                Some(sym),
                schematic_name,
                hier_path,
                strict_scripts,
                diagnostics,
            )?;
            mode = parse_hdl_ignore_mode(&eval);
        }

        modes.push(mode);
    }
    Ok(modes)
}

fn parse_hdl_ignore_mode(raw: &str) -> InstanceIgnoreMode {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("short") {
        InstanceIgnoreMode::Short
    } else if is_truthy(t) {
        InstanceIgnoreMode::Skip
    } else {
        InstanceIgnoreMode::Emit
    }
}

/// Check whether `sym` is a non-structural annotation/port/label/directive skipped in HDL
/// element emission loops.
#[must_use]
pub fn is_hdl_non_element_symbol(sym: &Symbol) -> bool {
    if SymbolRole::classify(sym) != SymbolRole::Device {
        return true;
    }
    matches!(
        sym.props.get("type").map(str::trim),
        Some(
            "netlist_commands"
                | "timescale"
                | "verilog_preprocessor"
                | "generic"
                | "package"
                | "use"
                | "attributes"
                | "port_attributes"
                | "arch_declarations"
                | "architecture"
        )
    )
}

/// Extract ordered scalar port names for a schematic/symbol, returning unique deduplicated
/// names without panicking.
#[must_use]
pub fn ordered_hdl_port_bases(graph: &ConnectivityGraph) -> BTreeSet<String> {
    let mut bases = BTreeSet::new();
    for port in &graph.ports {
        let (base, _) = split_bus_name(&port.name);
        if !base.is_empty() {
            bases.insert(base.to_owned());
        }
    }
    bases
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferroschem_core::{Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Wire};

    #[test]
    fn splits_bus_names_and_sanitizes_identifiers() {
        assert_eq!(split_bus_name("A[3:0]"), ("A", Some("3:0")));
        assert_eq!(split_bus_name("A[2]"), ("A", Some("2")));
        assert_eq!(split_bus_name("LDY1[7:0][1:0]"), ("LDY1", Some("7:0][1:0")));
        assert_eq!(
            split_bus_name("DATA_OUT[width-1:0]"),
            ("DATA_OUT", Some("width-1:0"))
        );
        assert_eq!(split_bus_name("CLK"), ("CLK", None));
        assert_eq!(split_bus_name("BROKEN["), ("BROKEN[", None));

        assert_eq!(sanitize_hdl_ident("#net1"), "net1");
        assert_eq!(sanitize_hdl_ident("X[0]"), "X_0");
        assert_eq!(sanitize_hdl_ident("cell(a,b)"), "cell_a_b");
    }

    #[test]
    fn converts_spice_engineering_numbers_while_preserving_verilog_literals() {
        assert_eq!(parse_spice_eng_number("10k").as_deref(), Some("10000"));
        assert_eq!(parse_spice_eng_number("1.5meg").as_deref(), Some("1500000"));
        assert_eq!(parse_spice_eng_number("100p").as_deref(), Some("1e-10"));
        assert_eq!(parse_spice_eng_number("5u").as_deref(), Some("5e-6"));
        assert_eq!(parse_spice_eng_number("0.18u").as_deref(), Some("1.8e-7"));
        assert_eq!(parse_spice_eng_number("3.3m").as_deref(), Some("0.0033"));
        assert_eq!(parse_spice_eng_number("4'b1010"), None);
        assert_eq!(parse_spice_eng_number("200"), None);
        assert_eq!(parse_spice_eng_number("width"), None);
    }

    #[test]
    fn collapses_contiguous_full_slice_and_concat_verilog_buses() {
        let mut widths = BTreeMap::new();
        widths.insert("bcd0".to_owned(), 4);

        let full: Vec<String> = (0..4).rev().map(|i| format!("bcd0[{i}]")).collect();
        assert_eq!(collapse_verilog_bus(&full, &widths, false), "bcd0");

        let slice: Vec<String> = (1..=2).rev().map(|i| format!("bcd0[{i}]")).collect();
        assert_eq!(collapse_verilog_bus(&slice, &widths, false), "bcd0[2:1]");

        let mixed = vec![
            "A[3]".to_owned(),
            "A[2]".to_owned(),
            "B".to_owned(),
            "A[0]".to_owned(),
        ];
        assert_eq!(
            collapse_verilog_bus(&mixed, &widths, false),
            "{A[3],A[2],B,A[0]}"
        );
        assert_eq!(
            collapse_verilog_bus(&mixed, &widths, true),
            "{A[3:2],B,A[0]}"
        );
    }

    #[test]
    fn collects_internal_verilog_signals_and_skips_ports() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::default();
        let mut ipin = Symbol::default();
        ipin.props.set("type", "ipin");
        ipin.pins
            .push(Pin::new("p", PinDirection::In, Point::new(0.0, 0.0)));
        lib.insert_symbol("ipin.sym", ipin);

        let mut lab = Symbol::default();
        lab.props.set("type", "label");
        lab.pins
            .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
        lib.insert_symbol("lab_pin.sym", lab);

        let mut sch = Schematic::default();
        let mut p_in = PropsBuilder::new().kv("name", "p1").kv("lab", "ibin[7:0]");
        sch.instances.push(Instance {
            symbol: "ipin.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: ferroschem_core::Rotation::default(),
            flip: false,
            props: p_in.take(),
            raw_text: None,
            embedded_symbol: None,
        });

        let mut reg_lab = PropsBuilder::new()
            .kv("name", "l1")
            .kv("lab", "ibinh[7:0]")
            .kv("verilog_type", "reg");
        sch.instances.push(Instance {
            symbol: "lab_pin.sym".into(),
            pos: Point::new(40.0, 0.0),
            rot: ferroschem_core::Rotation::default(),
            flip: false,
            props: reg_lab.take(),
            raw_text: None,
            embedded_symbol: None,
        });
        sch.wires.push(Wire {
            a: Point::new(40.0, 0.0),
            b: Point::new(80.0, 0.0),
            props: Properties::default(),
        });

        let graph = crate::extract_connectivity(&sch, &lib)?;
        let (decls, widths) = collect_verilog_signals(&graph, &sch, &lib);
        assert_eq!(decls.len(), 1);
        assert_eq!(decls[0].base_name, "ibinh");
        assert_eq!(decls[0].sig_type, "reg");
        assert_eq!(decls[0].range.as_deref(), Some("7:0"));
        assert_eq!(widths.get("ibinh"), Some(&8));
        assert!(!widths.contains_key("ibin"));

        // Named net with noconn marker and no device pins still emits its declaration.
        let mut noconn_sym = Symbol::default();
        noconn_sym.props.set("type", "noconn");
        noconn_sym
            .pins
            .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
        lib.insert_symbol("noconn.sym", noconn_sym);

        let mut sch2 = Schematic::default();
        let mut reg_only = PropsBuilder::new()
            .kv("name", "l_nc")
            .kv("lab", "A_A")
            .kv("verilog_type", "reg");
        sch2.instances.push(Instance {
            symbol: "lab_pin.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: ferroschem_core::Rotation::default(),
            flip: false,
            props: reg_only.take(),
            raw_text: None,
            embedded_symbol: None,
        });
        sch2.instances.push(Instance {
            symbol: "noconn.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: ferroschem_core::Rotation::default(),
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });
        let g2 = crate::extract_connectivity(&sch2, &lib)?;
        let (decls2, _) = collect_verilog_signals(&g2, &sch2, &lib);
        assert_eq!(decls2.len(), 1);
        assert_eq!(decls2[0].base_name, "A_A");
        assert_eq!(decls2[0].sig_type, "reg");
        Ok(())
    }

    struct PropsBuilder(Properties);
    impl PropsBuilder {
        fn new() -> Self {
            Self(Properties::default())
        }
        fn kv(mut self, k: &str, v: &str) -> Self {
            self.0.set(k, v);
            self
        }
        fn take(&mut self) -> Properties {
            std::mem::take(&mut self.0)
        }
    }
}
