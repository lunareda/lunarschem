// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Flat and hierarchical SPICE netlist generator over [`ferroschem_core::Schematic`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use ferroschem_core::{
    InlineEvaluator, Instance, PinDirection, Schematic, Symbol, SymbolResolver,
    parse_template_props, resolve_subcircuit_sheet,
};

use crate::NetlistError;
use crate::bus::expand_label;
use crate::connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, GlobalKind, SymbolRole, extract_connectivity,
};
use crate::spice_format::{
    eval_inline_if_needed, expand_spice_attr_with_eval, format_spice_instance_already_checked,
    is_pin_spice_ignored, is_spice_ignored_with_eval, subcircuit_default_params, symbol_cell_name,
};

/// Maximum hierarchical `.subckt` nesting depth allowed in [`generate_spice`].
pub const MAX_SUBCKT_DEPTH: usize = 32;

/// Configuration options controlling SPICE netlist generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpiceOptions {
    pub top_name: String,
    pub top_is_subckt: bool,
    pub uppercase_subckt: bool,
    pub spiceprefix: bool,
    pub hierarchical: bool,
    #[serde(default)]
    pub strict_scripts: bool,
}

impl Default for SpiceOptions {
    fn default() -> Self {
        Self {
            top_name: "top".to_owned(),
            top_is_subckt: false,
            uppercase_subckt: false,
            spiceprefix: true,
            hierarchical: true,
            strict_scripts: false,
        }
    }
}

/// Generated SPICE netlist text plus extracted metadata and non-fatal diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpiceNetlist {
    pub text: String,
    pub subcircuits: Vec<String>,
    pub globals: Vec<String>,
    pub diagnostics: Vec<ConnectivityDiagnostic>,
}

/// Generate a flat or hierarchical SPICE netlist from `schematic` using `resolver`.
pub fn generate_spice(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &SpiceOptions,
) -> Result<SpiceNetlist, NetlistError> {
    generate_spice_with_evaluator(schematic, resolver, options, None)
}

/// Generate a flat or hierarchical SPICE netlist, evaluating inline script attributes
/// (such as `tcleval(...)`) via `evaluator` when provided.
pub fn generate_spice_with_evaluator<'e>(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &SpiceOptions,
    evaluator: Option<&'e mut (dyn InlineEvaluator + 'e)>,
) -> Result<SpiceNetlist, NetlistError> {
    let mut out = String::new();
    let mut state = EmitState {
        resolver,
        options,
        evaluator,
        globals: BTreeSet::new(),
        device_models: BTreeMap::new(),
        emitted_subckts: BTreeSet::new(),
        subcircuits: Vec::new(),
        active_stack: Vec::new(),
        diagnostics: Vec::new(),
    };

    let _ = writeln!(out, "** sch_path: {}", options.top_name);

    // 1. Top-level header code (`type=netlist_commands` with `place=header`).
    let empty_graph = ConnectivityGraph::default();
    emit_netlist_commands(
        schematic,
        &empty_graph,
        &options.top_name,
        CommandPlacement::Header,
        false,
        &mut state,
        &mut out,
    )?;

    // 2. Connectivity extraction for the top sheet.
    let top_graph = extract_connectivity(schematic, resolver)?;
    state.collect_globals(&top_graph);
    state
        .diagnostics
        .extend(top_graph.diagnostics.iter().cloned());

    // 3. Top `.subckt` wrapper (commented unless `top_is_subckt` is true).
    let top_cell = symbol_cell_name(&options.top_name);
    let subckt_kw = if options.uppercase_subckt {
        ".SUBCKT"
    } else {
        ".subckt"
    };
    let ends_kw = if options.uppercase_subckt {
        ".ENDS"
    } else {
        ".ends"
    };
    let top_prefix = if options.top_is_subckt { "" } else { "**" };
    let _ = write!(out, "{top_prefix}{subckt_kw} {top_cell}");
    for port in &top_graph.ports {
        for sig in expand_signal_list(&port.name) {
            let _ = write!(out, " {sig}");
        }
    }
    let _ = writeln!(out);

    // 4. Ports (`*.PININFO` when `top_is_subckt`, else `*.ipin` / `*.opin` / `*.iopin`).
    emit_ports(
        schematic,
        &top_graph,
        &options.top_name,
        &mut state,
        &mut out,
    )?;

    // 5. Top-level devices + subcircuit instances.
    let queued = emit_sheet_instances(
        schematic,
        &top_graph,
        &options.top_name,
        &mut state,
        &mut out,
    )?;

    // 6. Top-level body `netlist_commands` (not `header`/`end`) + `netlist_blocks["spice"]`.
    let mut body_arch = Vec::new();
    collect_netlist_commands_lines(
        schematic,
        &top_graph,
        &options.top_name,
        CommandPlacement::Body,
        false,
        &mut state,
        &mut body_arch,
    )?;
    if let Some(block) = schematic.netlist_blocks.get("spice") {
        let evaluated = eval_inline_if_needed(
            block,
            state.evaluator.as_deref_mut(),
            0,
            None,
            None,
            &options.top_name,
            "",
            options.strict_scripts,
            &mut state.diagnostics,
        )?;
        for line in evaluated.lines() {
            if !line.trim().is_empty() {
                body_arch.push(line.to_owned());
            }
        }
    }
    if !body_arch.is_empty() {
        let _ = writeln!(out, "**** begin user architecture code");
        for line in body_arch {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "**** end user architecture code");
    }

    let _ = writeln!(out, "{top_prefix}{ends_kw}");

    // 7. Hierarchical `.subckt` definitions.
    if options.hierarchical {
        for (inst, sym) in queued {
            emit_subcircuit_recursive(&inst, &sym, &mut state, &mut out)?;
        }
    }

    // 8. `.global` declarations (excluding ground `"0"`).
    let globals: Vec<String> = state.globals.iter().cloned().collect();
    if !globals.is_empty() {
        let _ = writeln!(out, ".global {}", globals.join(" "));
    }

    // 9. Top-level `place=end` `netlist_commands` and deduplicated `device_model` entries.
    let mut end_arch = Vec::new();
    collect_netlist_commands_lines(
        schematic,
        &top_graph,
        &options.top_name,
        CommandPlacement::End,
        false,
        &mut state,
        &mut end_arch,
    )?;
    for model_text in state.device_models.values() {
        for line in model_text.lines() {
            if !line.trim().is_empty() {
                end_arch.push(line.to_owned());
            }
        }
    }
    if !end_arch.is_empty() {
        let _ = writeln!(out, "**** begin user architecture code");
        for line in end_arch {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "**** end user architecture code");
    }

    if !options.top_is_subckt {
        let _ = writeln!(out, ".end");
    }

    Ok(SpiceNetlist {
        text: out,
        subcircuits: state.subcircuits,
        globals,
        diagnostics: state.diagnostics,
    })
}

struct EmitState<'r, 'e> {
    resolver: &'r dyn SymbolResolver,
    options: &'r SpiceOptions,
    evaluator: Option<&'e mut (dyn InlineEvaluator + 'e)>,
    globals: BTreeSet<String>,
    device_models: BTreeMap<String, String>,
    emitted_subckts: BTreeSet<String>,
    subcircuits: Vec<String>,
    active_stack: Vec<String>,
    diagnostics: Vec<ConnectivityDiagnostic>,
}

impl EmitState<'_, '_> {
    fn collect_globals(&mut self, graph: &ConnectivityGraph) {
        for net in graph.nets.values() {
            if net.global_kind == Some(GlobalKind::Global) {
                for sig in expand_signal_list(&net.name) {
                    if sig != "0" {
                        self.globals.insert(sig);
                    }
                }
            }
        }
    }

    fn hier_path(&self) -> String {
        if self.active_stack.is_empty() {
            String::new()
        } else {
            format!("{}.", self.active_stack.join("."))
        }
    }

    fn record_device_model(
        &mut self,
        inst_idx: usize,
        inst: &Instance,
        sym: &Symbol,
        graph: &ConnectivityGraph,
        schematic_name: &str,
    ) -> Result<(), NetlistError> {
        let Some(raw) = inst
            .props
            .get("device_model")
            .or_else(|| sym.props.get("device_model"))
        else {
            return Ok(());
        };
        let hier_path = self.hier_path();
        let expanded = expand_spice_attr_with_eval(
            raw,
            inst_idx,
            inst,
            sym,
            graph,
            schematic_name,
            self.options.spiceprefix,
            &hier_path,
            self.evaluator.as_deref_mut(),
            self.options.strict_scripts,
            &mut self.diagnostics,
        )?;
        let trimmed = expanded.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let key = normalize_model_key(trimmed);
        self.device_models
            .entry(key)
            .or_insert_with(|| trimmed.to_owned());
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandPlacement {
    Header,
    Body,
    End,
    AnyInSubckt,
}

fn emit_netlist_commands(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    placement: CommandPlacement,
    inside_subckt: bool,
    state: &mut EmitState<'_, '_>,
    out: &mut String,
) -> Result<(), NetlistError> {
    let mut lines = Vec::new();
    collect_netlist_commands_lines(
        schematic,
        graph,
        schematic_name,
        placement,
        inside_subckt,
        state,
        &mut lines,
    )?;
    if lines.is_empty() {
        return Ok(());
    }
    let header = if placement == CommandPlacement::Header {
        "**** begin user header code"
    } else {
        "**** begin user architecture code"
    };
    let footer = if placement == CommandPlacement::Header {
        "**** end user header code"
    } else {
        "**** end user architecture code"
    };
    let _ = writeln!(out, "{header}");
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
    let _ = writeln!(out, "{footer}");
    Ok(())
}

fn collect_netlist_commands_lines(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    placement: CommandPlacement,
    inside_subckt: bool,
    state: &mut EmitState<'_, '_>,
    out: &mut Vec<String>,
) -> Result<(), NetlistError> {
    let hier_path = state.hier_path();
    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = resolve_inst_symbol(inst, state.resolver) else {
            continue;
        };
        if sym.props.get("type").map(str::trim) != Some("netlist_commands") {
            continue;
        }
        let template_props = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        if is_spice_ignored_with_eval(
            idx,
            inst,
            sym,
            &template_props,
            schematic_name,
            &hier_path,
            state.evaluator.as_deref_mut(),
            state.options.strict_scripts,
            &mut state.diagnostics,
        )? {
            continue;
        }
        if inside_subckt {
            let only_top = inst
                .props
                .get("only_toplevel")
                .or_else(|| template_props.get("only_toplevel"))
                .or_else(|| sym.props.get("only_toplevel"))
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1");
            if only_top {
                continue;
            }
        }
        let place = sym
            .props
            .get("place")
            .or_else(|| inst.props.get("place"))
            .map(str::trim);
        let matches = match placement {
            CommandPlacement::Header => place == Some("header"),
            CommandPlacement::End => place == Some("end"),
            CommandPlacement::Body => !matches!(place, Some("header" | "end")),
            CommandPlacement::AnyInSubckt => true,
        };
        if !matches {
            continue;
        }
        let lines = format_spice_instance_already_checked(
            idx,
            inst,
            sym,
            graph,
            schematic_name,
            state.options.spiceprefix,
            &hier_path,
            state.evaluator.as_deref_mut(),
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        out.extend(lines);
    }
    Ok(())
}

fn emit_ports(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    state: &mut EmitState<'_, '_>,
    out: &mut String,
) -> Result<(), NetlistError> {
    if state.options.top_is_subckt {
        if !graph.ports.is_empty() {
            let _ = write!(out, "*.PININFO ");
            for port in &graph.ports {
                let dir_code = match port.direction {
                    PinDirection::In => 'I',
                    PinDirection::Out => 'O',
                    PinDirection::InOut | PinDirection::Custom(_) => 'B',
                };
                let _ = write!(out, "{}:{dir_code} ", port.name);
            }
            let _ = writeln!(out);
        }
        return Ok(());
    }

    let hier_path = state.hier_path();
    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = resolve_inst_symbol(inst, state.resolver) else {
            continue;
        };
        let role = SymbolRole::classify(sym);
        if !role.is_port() {
            continue;
        }
        let lines = format_spice_instance_already_checked(
            idx,
            inst,
            sym,
            graph,
            schematic_name,
            state.options.spiceprefix,
            &hier_path,
            state.evaluator.as_deref_mut(),
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
    }
    Ok(())
}

fn emit_sheet_instances(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    state: &mut EmitState<'_, '_>,
    out: &mut String,
) -> Result<Vec<(Instance, Symbol)>, NetlistError> {
    let mut subckts = Vec::new();
    let hier_path = state.hier_path();
    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = resolve_inst_symbol(inst, state.resolver) else {
            continue;
        };
        let role = SymbolRole::classify(sym);
        if role != SymbolRole::Device {
            continue;
        }
        let sym_type = sym.props.get("type").map(str::trim);
        if sym_type == Some("netlist_commands") {
            continue;
        }
        let template_props = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        if is_spice_ignored_with_eval(
            idx,
            inst,
            sym,
            &template_props,
            schematic_name,
            &hier_path,
            state.evaluator.as_deref_mut(),
            state.options.strict_scripts,
            &mut state.diagnostics,
        )? {
            continue;
        }

        let lines = format_spice_instance_already_checked(
            idx,
            inst,
            sym,
            graph,
            schematic_name,
            state.options.spiceprefix,
            &hier_path,
            state.evaluator.as_deref_mut(),
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
        state.record_device_model(idx, inst, sym, graph, schematic_name)?;

        if sym_type == Some("subcircuit") {
            let is_primitive = sym
                .props
                .get("spice_primitive")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1");
            let ignore_default_sch =
                sym.props.get("default_schematic").map(str::trim) == Some("ignore");
            if !is_primitive && !ignore_default_sch {
                subckts.push((inst.clone(), sym.clone()));
            }
        }
    }
    Ok(subckts)
}

fn emit_subcircuit_recursive(
    inst: &Instance,
    sym: &Symbol,
    state: &mut EmitState<'_, '_>,
    out: &mut String,
) -> Result<(), NetlistError> {
    let template_props = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();
    let subckt_name = template_props
        .get("model")
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| symbol_cell_name(&inst.symbol))
        .to_owned();

    if state.active_stack.iter().any(|s| s == &subckt_name) {
        let mut chain = state.active_stack.clone();
        chain.push(subckt_name);
        return Err(NetlistError::SubcircuitCycle { chain });
    }
    if state.emitted_subckts.contains(&subckt_name) {
        return Ok(());
    }
    if state.active_stack.len() >= MAX_SUBCKT_DEPTH {
        return Err(NetlistError::SubcircuitDepthExceeded {
            limit: MAX_SUBCKT_DEPTH,
        });
    }

    if let Some(sym_def) = sym.props.get("spice_sym_def")
        && !sym_def.trim().is_empty()
    {
        state.emitted_subckts.insert(subckt_name.clone());
        state.subcircuits.push(subckt_name);
        let _ = writeln!(
            out,
            "\n* expanding   symbol:  {} # of pins={}",
            inst.symbol,
            sym.pins.len()
        );
        let hier_path = state.hier_path();
        let expanded = expand_spice_attr_with_eval(
            sym_def,
            0,
            inst,
            sym,
            &ConnectivityGraph::default(),
            &inst.symbol,
            state.options.spiceprefix,
            &hier_path,
            state.evaluator.as_deref_mut(),
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        let _ = writeln!(out, "{expanded}");
        return Ok(());
    }

    let Some(target) = resolve_subcircuit_sheet(inst, state.resolver) else {
        state
            .diagnostics
            .push(ConnectivityDiagnostic::UnresolvedSymbol {
                instance_index: 0,
                instance_name: inst.instance_name().map(str::to_owned),
                symbol: format!("subcircuit sheet for `{}`", inst.symbol),
            });
        return Ok(());
    };

    state.emitted_subckts.insert(subckt_name.clone());
    state.active_stack.push(subckt_name.clone());

    let sub_graph = extract_connectivity(target.schematic, state.resolver)?;
    state.collect_globals(&sub_graph);
    state
        .diagnostics
        .extend(sub_graph.diagnostics.iter().cloned());

    let _ = writeln!(
        out,
        "\n* expanding   symbol:  {} # of pins={}",
        inst.symbol,
        sym.pins.len()
    );
    let _ = writeln!(out, "** sch_path: {}", target.name);

    let subckt_kw = if state.options.uppercase_subckt {
        ".SUBCKT"
    } else {
        ".subckt"
    };
    let ends_kw = if state.options.uppercase_subckt {
        ".ENDS"
    } else {
        ".ends"
    };

    let _ = write!(out, "{subckt_kw} {subckt_name}");
    if !sym.pins.is_empty() {
        let mut seen_pins = BTreeSet::new();
        for pin in &sym.pins {
            if is_pin_spice_ignored(pin) || !seen_pins.insert(pin.name.as_str()) {
                continue;
            }
            for sig in expand_signal_list(&pin.name) {
                let _ = write!(out, " {sig}");
            }
        }
    } else {
        for port in &sub_graph.ports {
            for sig in expand_signal_list(&port.name) {
                let _ = write!(out, " {sig}");
            }
        }
    }
    for (k, v) in subcircuit_default_params(sym) {
        let _ = write!(out, " {k}={v}");
    }
    let _ = writeln!(out);

    let child_subckts =
        emit_sheet_instances(target.schematic, &sub_graph, &target.name, state, out)?;

    let mut sub_arch = Vec::new();
    collect_netlist_commands_lines(
        target.schematic,
        &sub_graph,
        &target.name,
        CommandPlacement::AnyInSubckt,
        true,
        state,
        &mut sub_arch,
    )?;
    if let Some(block) = target.schematic.netlist_blocks.get("spice") {
        let hier_path = state.hier_path();
        let evaluated = eval_inline_if_needed(
            block,
            state.evaluator.as_deref_mut(),
            0,
            None,
            None,
            &target.name,
            &hier_path,
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        for line in evaluated.lines() {
            if !line.trim().is_empty() {
                sub_arch.push(line.to_owned());
            }
        }
    }
    if !sub_arch.is_empty() {
        let _ = writeln!(out, "**** begin user architecture code");
        for line in sub_arch {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "**** end user architecture code");
    }

    let _ = writeln!(out, "{ends_kw}");
    state.subcircuits.push(subckt_name);

    for (child_inst, child_sym) in child_subckts {
        emit_subcircuit_recursive(&child_inst, &child_sym, state, out)?;
    }

    state.active_stack.pop();
    Ok(())
}

fn resolve_inst_symbol<'a>(
    inst: &'a Instance,
    resolver: &'a dyn SymbolResolver,
) -> Option<&'a Symbol> {
    inst.embedded_symbol
        .as_ref()
        .or_else(|| resolver.resolve_symbol(&inst.symbol))
}

fn expand_signal_list(raw: &str) -> Vec<String> {
    match expand_label(raw) {
        Ok(exp) if !exp.is_empty() => exp.items,
        _ => vec![raw.trim().to_owned()],
    }
}

fn normalize_model_key(text: &str) -> String {
    text.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join("")
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{MemoryLibrary, Pin, Point, Properties, Rotation, Wire};

    use super::*;

    fn pin_sym(
        sym_type: &str,
        dir: PinDirection,
        global: Option<&str>,
        lab: Option<&str>,
    ) -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set("type", sym_type);
        if sym_type != "label" {
            sym.props.set("format", format!("*.{sym_type} @lab"));
        }
        if let Some(g) = global {
            sym.props.set("global", g);
        }
        if let Some(l) = lab {
            sym.props.set("template", format!("name=l1 lab={l}"));
        }
        sym.pins.push(Pin::new("p", dir, Point::new(0.0, 0.0)));
        sym
    }

    fn two_pin_sym(sym_type: &str, fmt: &str, templ: &str) -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set("type", sym_type);
        sym.props.set("format", fmt);
        sym.props.set("template", templ);
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
        sym.pins
            .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
        sym
    }

    fn make_inst(symbol: &str, pos: Point, pairs: &[(&str, &str)]) -> Instance {
        let mut props = Properties::new();
        for &(k, v) in pairs {
            props.set(k, v);
        }
        Instance {
            symbol: symbol.into(),
            pos,
            rot: Rotation::Deg0,
            flip: false,
            props,
            embedded_symbol: None,
        }
    }

    fn make_wire(a: Point, b: Point, lab: Option<&str>) -> Wire {
        let mut props = Properties::new();
        if let Some(l) = lab {
            props.set("lab", l);
        }
        Wire { a, b, props }
    }

    #[test]
    fn emits_flat_and_hierarchical_spice_with_globals_and_commands() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol(
            "devices/res.sym",
            two_pin_sym(
                "resistor",
                "@name @pinlist @value m=@m",
                "name=R1 value=1k m=1",
            ),
        );
        lib.insert_symbol(
            "devices/vsource.sym",
            two_pin_sym("vsource", "@name @pinlist @value", "name=V1 value=3"),
        );
        lib.insert_symbol(
            "devices/ipin.sym",
            pin_sym("ipin", PinDirection::Out, None, None),
        );
        lib.insert_symbol(
            "devices/opin.sym",
            pin_sym("opin", PinDirection::In, None, None),
        );
        lib.insert_symbol(
            "devices/gnd.sym",
            pin_sym("label", PinDirection::InOut, Some("ground"), Some("0")),
        );
        lib.insert_symbol(
            "devices/vdd.sym",
            pin_sym("label", PinDirection::InOut, Some("true"), Some("VDD")),
        );

        let mut code_sym = Symbol::default();
        code_sym.props.set("type", "netlist_commands");
        code_sym.props.set("format", "\n@value\n");
        code_sym
            .props
            .set("template", "name=s1 only_toplevel=false value=");
        lib.insert_symbol("devices/code.sym", code_sym);

        let mut buf_sym = Symbol::default();
        buf_sym.props.set("type", "subcircuit");
        buf_sym
            .props
            .set("format", "@name @pinlist @symname RVAL=@RVAL");
        buf_sym.props.set("template", "name=X1 RVAL=2k");
        buf_sym
            .pins
            .push(Pin::new("IN", PinDirection::In, Point::new(-20.0, 0.0)));
        buf_sym
            .pins
            .push(Pin::new("OUT", PinDirection::Out, Point::new(20.0, 0.0)));
        lib.insert_symbol("buf.sym", buf_sym);

        // Subcircuit schematic `buf.sch`: R1 between IN and OUT, plus VDD global and skipped only_toplevel code
        let mut buf_sch = Schematic::default();
        buf_sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(0.0, 10.0),
            Some("IN"),
        ));
        buf_sch.wires.push(make_wire(
            Point::new(0.0, 70.0),
            Point::new(0.0, 80.0),
            Some("OUT"),
        ));
        buf_sch.wires.push(make_wire(
            Point::new(100.0, 0.0),
            Point::new(120.0, 0.0),
            None,
        ));
        buf_sch.instances.push(make_inst(
            "devices/ipin.sym",
            Point::new(0.0, 0.0),
            &[("name", "p1"), ("lab", "IN")],
        ));
        buf_sch.instances.push(make_inst(
            "devices/opin.sym",
            Point::new(0.0, 80.0),
            &[("name", "p2"), ("lab", "OUT")],
        ));
        buf_sch.instances.push(make_inst(
            "devices/res.sym",
            Point::new(0.0, 40.0),
            &[("name", "Rsub"), ("value", "RVAL")],
        ));
        buf_sch.instances.push(make_inst(
            "devices/vdd.sym",
            Point::new(100.0, 0.0),
            &[("name", "v1")],
        ));
        buf_sch.instances.push(make_inst(
            "devices/code.sym",
            Point::new(200.0, 0.0),
            &[
                ("name", "c_top_only"),
                ("only_toplevel", "true"),
                ("value", ".tran 1n 10n"),
            ],
        ));
        lib.insert_schematic("buf.sch", buf_sch);

        // Top schematic: V1 driving X1 and X2 (deduped single `.subckt buf`)
        let mut top = Schematic::default();
        top.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(80.0, 0.0),
            Some("A"),
        ));
        top.wires.push(make_wire(
            Point::new(120.0, 0.0),
            Point::new(160.0, 0.0),
            Some("B"),
        ));
        top.wires.push(make_wire(
            Point::new(200.0, 0.0),
            Point::new(240.0, 0.0),
            Some("Y"),
        ));
        top.wires.push(make_wire(
            Point::new(0.0, 60.0),
            Point::new(20.0, 60.0),
            None,
        ));
        top.instances.push(make_inst(
            "devices/vsource.sym",
            Point::new(0.0, 30.0),
            &[("name", "V1"), ("value", "DC 1.8")],
        ));
        top.instances.push(make_inst(
            "devices/gnd.sym",
            Point::new(0.0, 60.0),
            &[("name", "g1")],
        ));
        top.instances.push(make_inst(
            "buf.sym",
            Point::new(100.0, 0.0),
            &[("name", "X1"), ("RVAL", "4.7k")],
        ));
        top.instances.push(make_inst(
            "buf.sym",
            Point::new(180.0, 0.0),
            &[("name", "X2"), ("RVAL", "10k")],
        ));
        top.instances.push(make_inst(
            "devices/code.sym",
            Point::new(0.0, 200.0),
            &[("name", "s1"), ("place", "end"), ("value", ".op")],
        ));

        let netlist = generate_spice(
            &top,
            &lib,
            &SpiceOptions {
                top_name: "top.sch".into(),
                ..SpiceOptions::default()
            },
        )?;

        assert_eq!(netlist.subcircuits, vec!["buf"]);
        assert_eq!(netlist.globals, vec!["VDD"]);
        assert!(netlist.text.contains("** sch_path: top.sch"));
        assert!(netlist.text.contains("V1 A 0 DC 1.8"));
        assert!(netlist.text.contains("X1 A B buf RVAL=4.7k"));
        assert!(netlist.text.contains("X2 B Y buf RVAL=10k"));
        assert_eq!(
            netlist.text.matches(".subckt buf IN OUT RVAL=2k").count(),
            1
        );
        assert!(netlist.text.contains("Rsub IN OUT RVAL m=1"));
        assert!(!netlist.text.contains(".tran 1n 10n"));
        assert!(netlist.text.contains(".global VDD"));
        assert!(netlist.text.contains(".op"));
        assert!(netlist.text.ends_with(".end\n"));
        Ok(())
    }

    #[test]
    fn detects_recursive_subcircuit_cycles() {
        let mut lib = MemoryLibrary::new();
        let mut a_sym = Symbol::default();
        a_sym.props.set("type", "subcircuit");
        a_sym
            .pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, 0.0)));
        lib.insert_symbol("a.sym", a_sym);

        let mut a_sch = Schematic::default();
        a_sch
            .instances
            .push(make_inst("a.sym", Point::new(0.0, 0.0), &[("name", "Xa")]));
        lib.insert_schematic("a.sch", a_sch);

        let mut top = Schematic::default();
        top.instances.push(make_inst(
            "a.sym",
            Point::new(0.0, 0.0),
            &[("name", "Xtop")],
        ));

        let err = generate_spice(&top, &lib, &SpiceOptions::default());
        assert!(matches!(err, Err(NetlistError::SubcircuitCycle { .. })));
    }

    #[test]
    fn broken_spice_ignore_eval_emits_single_diagnostic_per_instance() -> Result<(), NetlistError> {
        struct FailingEval;
        impl InlineEvaluator for FailingEval {
            fn needs_eval(&self, input: &str) -> bool {
                input.contains("tcleval(")
            }
            fn eval_inline(
                &mut self,
                _input: &str,
                _ctx: &ferroschem_core::EvalContext<'_>,
            ) -> Result<String, String> {
                Err("bad_cmd".to_owned())
            }
        }

        let mut lib = MemoryLibrary::new();
        let mut r_sym = Symbol::default();
        r_sym.props.set("type", "resistor");
        r_sym.props.set("format", "@name @pinlist 1k");
        r_sym
            .pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, 0.0)));
        r_sym
            .pins
            .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 20.0)));
        lib.insert_symbol("res.sym", r_sym);

        let mut top = Schematic::default();
        top.instances.push(make_inst(
            "res.sym",
            Point::new(0.0, 0.0),
            &[("name", "R1"), ("spice_ignore", "tcleval([bad_cmd])")],
        ));

        let mut eval = FailingEval;
        let out =
            generate_spice_with_evaluator(&top, &lib, &SpiceOptions::default(), Some(&mut eval))?;
        let script_diags = out
            .diagnostics
            .iter()
            .filter(|d| matches!(d, ConnectivityDiagnostic::ScriptEvalError { .. }))
            .count();
        assert_eq!(script_diags, 1);
        Ok(())
    }
}
