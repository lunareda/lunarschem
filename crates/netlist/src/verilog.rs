// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Flat and hierarchical Verilog netlist generator over [`ferroschem_core::Schematic`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use ferroschem_core::{
    InlineEvaluator, Instance, PinDirection, Properties, Schematic, Symbol, SymbolResolver,
    parse_template_props, resolve_subcircuit_sheet,
};

use crate::NetlistError;
use crate::connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, ConnectivityOptions, InstanceIgnoreMode, SymbolRole,
    extract_connectivity_with_options,
};
use crate::hdl::{
    HdlIgnoreTarget, SignalDecl, classify_hdl_sheet_instances, collect_verilog_signals,
    is_hdl_non_element_symbol, sanitize_hdl_ident, split_bus_name, split_verilog_type_and_delay,
};
use crate::spice::MAX_SUBCKT_DEPTH;
use crate::spice_format::{
    eval_inline_if_needed, instance_symbol_ref, is_truthy, symbol_cell_name,
};
use crate::verilog_format::{
    VerilogFormatConfig, VerilogPortDecl, emit_verilog_module_header, extract_verilog_params,
    format_verilog_instance, is_pin_verilog_ignored,
};

fn default_true() -> bool {
    true
}

/// Configuration options controlling Verilog netlist generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerilogOptions {
    pub top_name: String,
    pub hierarchical: bool,
    /// Emit Verilog-2001 ANSI module port/parameter headers (default `true`, matching `xschem -w`).
    #[serde(default = "default_true")]
    pub verilog_2001: bool,
    #[serde(default)]
    pub bitblast: bool,
    #[serde(default)]
    pub split_files: bool,
    #[serde(default)]
    pub strict_scripts: bool,
    #[serde(default)]
    pub lvs_ignore: bool,
}

impl Default for VerilogOptions {
    fn default() -> Self {
        Self {
            top_name: "top".to_owned(),
            hierarchical: true,
            verilog_2001: true,
            bitblast: false,
            split_files: false,
            strict_scripts: false,
            lvs_ignore: false,
        }
    }
}

/// Generated Verilog netlist text plus module metadata, optional per-file map, and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerilogNetlist {
    pub text: String,
    pub modules: Vec<String>,
    pub files: BTreeMap<String, String>,
    pub diagnostics: Vec<ConnectivityDiagnostic>,
}

/// Generate a flat or hierarchical Verilog netlist from `schematic` using `resolver`.
pub fn generate_verilog(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &VerilogOptions,
) -> Result<VerilogNetlist, NetlistError> {
    generate_verilog_with_evaluator(schematic, resolver, options, None)
}

/// Generate a flat or hierarchical Verilog netlist, evaluating inline script attributes
/// (such as `tcleval(...)` / `lua(...)`) via `evaluator` when provided.
pub fn generate_verilog_with_evaluator<'e>(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &VerilogOptions,
    evaluator: Option<&'e mut (dyn InlineEvaluator + 'e)>,
) -> Result<VerilogNetlist, NetlistError> {
    let mut state = VerilogEmitState {
        resolver,
        options,
        evaluator,
        emitted_modules: BTreeSet::new(),
        modules: Vec::new(),
        files: BTreeMap::new(),
        active_stack: Vec::new(),
        active_sheet_stack: vec![crate::sheet_cycle_key(&options.top_name)],
        parent_stack: Vec::new(),
        diagnostics: Vec::new(),
    };

    let top_mod_name = sanitize_hdl_ident(symbol_cell_name(&options.top_name));
    let mut top_buf = String::new();
    let _ = writeln!(top_buf, "// sch_path: {}", options.top_name);

    let top_ignore_modes = classify_hdl_sheet_instances(
        schematic,
        &options.top_name,
        "",
        resolver,
        HdlIgnoreTarget::Verilog,
        options.lvs_ignore,
        options.strict_scripts,
        state.evaluator.as_deref_mut(),
        &mut state.diagnostics,
    )?;

    let empty_graph = ConnectivityGraph::default();
    emit_preprocessor_directives(
        schematic,
        &empty_graph,
        &options.top_name,
        &top_ignore_modes,
        &mut state,
        &mut top_buf,
    )?;

    let top_graph = extract_connectivity_with_options(
        schematic,
        resolver,
        &ConnectivityOptions {
            lvs_ignore: options.lvs_ignore,
            respect_spice_ignore: false,
            instance_overrides: Some(&top_ignore_modes),
        },
    )?;
    state
        .diagnostics
        .extend(top_graph.diagnostics.iter().cloned());

    let top_ports = collect_top_ports(schematic, &top_ignore_modes, resolver);
    let top_sym_opt = resolver
        .resolve_symbol(&format!("{top_mod_name}.sym"))
        .or_else(|| resolver.resolve_symbol(&format!("{top_mod_name}.fsym")));
    let top_params = top_sym_opt.map(extract_verilog_params).unwrap_or_default();

    emit_verilog_module_header(
        &mut top_buf,
        &top_mod_name,
        &top_ports,
        &top_params,
        options.verilog_2001,
    );

    let (signals, declared_widths) = collect_verilog_signals(&top_graph, schematic, resolver);
    emit_signal_declarations(&mut top_buf, &signals);

    let queued = emit_sheet_elements(
        schematic,
        &top_graph,
        &options.top_name,
        &top_ignore_modes,
        &declared_widths,
        &mut state,
        &mut top_buf,
    )?;

    emit_user_architecture_code(
        schematic,
        &options.top_name,
        false,
        &top_ignore_modes,
        &mut state,
        &mut top_buf,
    )?;
    let _ = writeln!(top_buf, "endmodule");

    state.modules.push(top_mod_name.clone());
    if options.split_files {
        state
            .files
            .insert(format!("{top_mod_name}.v"), top_buf.clone());
    }

    let mut combined = top_buf;
    if options.hierarchical {
        for (inst, sym) in queued {
            emit_subcircuit_recursive(&inst, &sym, &mut state, &mut combined)?;
        }
    }

    Ok(VerilogNetlist {
        text: combined,
        modules: state.modules,
        files: state.files,
        diagnostics: state.diagnostics,
    })
}

struct VerilogEmitState<'r, 'e> {
    resolver: &'r dyn SymbolResolver,
    options: &'r VerilogOptions,
    evaluator: Option<&'e mut (dyn InlineEvaluator + 'e)>,
    emitted_modules: BTreeSet<String>,
    modules: Vec<String>,
    files: BTreeMap<String, String>,
    active_stack: Vec<String>,
    active_sheet_stack: Vec<String>,
    parent_stack: Vec<(Properties, Properties)>,
    diagnostics: Vec<ConnectivityDiagnostic>,
}

impl VerilogEmitState<'_, '_> {
    fn hier_path(&self) -> String {
        if self.active_stack.is_empty() {
            String::new()
        } else {
            format!("{}.", self.active_stack.join("."))
        }
    }
}

fn emit_preprocessor_directives(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    ignore_modes: &[InstanceIgnoreMode],
    state: &mut VerilogEmitState<'_, '_>,
    out: &mut String,
) -> Result<(), NetlistError> {
    let hier_path = state.hier_path();
    let empty_widths = BTreeMap::new();
    let cfg = VerilogFormatConfig {
        bitblast: state.options.bitblast,
        strict_scripts: state.options.strict_scripts,
        parent_inst_props: state.parent_stack.last().map(|(i, _)| i),
        parent_template_props: state.parent_stack.last().map(|(_, t)| t),
    };
    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
        let Some(sym) = resolve_inst_symbol(inst, state.resolver) else {
            continue;
        };
        if !matches!(
            sym.props.get("type").map(str::trim),
            Some("timescale" | "verilog_preprocessor")
        ) {
            continue;
        }
        let lines = format_verilog_instance(
            idx,
            inst,
            sym,
            graph,
            schematic_name,
            &hier_path,
            &empty_widths,
            cfg,
            state.evaluator.as_deref_mut(),
            &mut state.diagnostics,
        )?;
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
    }
    Ok(())
}

/// Collect top-level module ports ordered `opin` -> `iopin` -> `ipin`
/// (matching `reference/xschem/src/verilog_netlist.c:162-203`).
fn collect_top_ports(
    schematic: &Schematic,
    ignore_modes: &[InstanceIgnoreMode],
    resolver: &dyn SymbolResolver,
) -> Vec<VerilogPortDecl> {
    let mut opins = Vec::new();
    let mut iopins = Vec::new();
    let mut ipins = Vec::new();
    let mut seen_names = BTreeSet::new();

    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
        let Some(sym) = resolve_inst_symbol(inst, resolver) else {
            continue;
        };
        let role = SymbolRole::classify(sym);
        let Some(dir) = role.port_direction() else {
            continue;
        };

        let tmpl = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        let raw_lab = inst
            .props
            .get("lab")
            .or_else(|| tmpl.get("lab"))
            .unwrap_or("")
            .trim();
        if raw_lab.is_empty() || !seen_names.insert(raw_lab.to_owned()) {
            continue;
        }

        let (base_name, range) = split_bus_name(raw_lab);
        let sig_type = inst
            .props
            .get("verilog_type")
            .or_else(|| tmpl.get("verilog_type"))
            .or_else(|| sym.props.get("verilog_type"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("wire")
            .to_owned();
        let value = inst
            .props
            .get("value")
            .or_else(|| tmpl.get("value"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let port = VerilogPortDecl {
            raw_name: raw_lab.to_owned(),
            base_name: base_name.to_owned(),
            range: range.map(str::to_owned),
            direction: dir,
            sig_type,
            value,
        };
        match role {
            SymbolRole::OutputPort => opins.push(port),
            SymbolRole::InOutPort => iopins.push(port),
            SymbolRole::InputPort => ipins.push(port),
            _ => {}
        }
    }

    opins.extend(iopins);
    opins.extend(ipins);
    opins
}

fn emit_signal_declarations(out: &mut String, signals: &[SignalDecl]) {
    for sig in signals {
        let (clean_type, _) = split_verilog_type_and_delay(&sig.sig_type);
        let first_word = clean_type.split_whitespace().next().unwrap_or("wire");
        let delay_part = sig
            .delay
            .as_deref()
            .map(|d| format!("{d} "))
            .unwrap_or_default();
        let val_part = sig
            .value
            .as_deref()
            .map(|v| format!(" = {v}"))
            .unwrap_or_default();

        if let Some(range) = sig.range.as_deref() {
            if matches!(first_word, "integer" | "real") {
                let _ = writeln!(
                    out,
                    "{clean_type} {delay_part}{}[{range}]{val_part} ;",
                    sig.base_name
                );
            } else {
                let _ = writeln!(
                    out,
                    "{clean_type} {delay_part}[{range}] {}{val_part} ;",
                    sig.base_name
                );
            }
        } else {
            let _ = writeln!(
                out,
                "{clean_type} {delay_part}{}{val_part} ;",
                sig.base_name
            );
        }
    }
    if !signals.is_empty() {
        let _ = writeln!(out);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_sheet_elements(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    ignore_modes: &[InstanceIgnoreMode],
    declared_widths: &BTreeMap<String, usize>,
    state: &mut VerilogEmitState<'_, '_>,
    out: &mut String,
) -> Result<Vec<(Instance, Symbol)>, NetlistError> {
    let mut queued = Vec::new();
    let hier_path = state.hier_path();
    let cfg = VerilogFormatConfig {
        bitblast: state.options.bitblast,
        strict_scripts: state.options.strict_scripts,
        parent_inst_props: state.parent_stack.last().map(|(i, _)| i),
        parent_template_props: state.parent_stack.last().map(|(_, t)| t),
    };

    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
        let Some(sym) = resolve_inst_symbol(inst, state.resolver) else {
            continue;
        };
        if is_hdl_non_element_symbol(sym) {
            continue;
        }

        let lines = format_verilog_instance(
            idx,
            inst,
            sym,
            graph,
            schematic_name,
            &hier_path,
            declared_widths,
            cfg,
            state.evaluator.as_deref_mut(),
            &mut state.diagnostics,
        )?;
        for line in lines {
            let _ = writeln!(out, "{line}");
        }

        let sym_type = sym.props.get("type").map(str::trim);
        let has_sym_def = inst
            .props
            .get("verilog_sym_def")
            .or_else(|| sym.props.get("verilog_sym_def"))
            .is_some_and(|s| !s.trim().is_empty());
        if sym_type == Some("subcircuit") || has_sym_def {
            let is_primitive = sym.props.get("verilog_primitive").is_some_and(is_truthy);
            let ignore_default_sch =
                sym.props.get("default_schematic").map(str::trim) == Some("ignore");
            if !is_primitive && (!ignore_default_sch || has_sym_def) {
                queued.push((inst.clone(), sym.clone()));
            }
        }
    }
    Ok(queued)
}

fn emit_user_architecture_code(
    schematic: &Schematic,
    schematic_name: &str,
    inside_subckt: bool,
    ignore_modes: &[InstanceIgnoreMode],
    state: &mut VerilogEmitState<'_, '_>,
    out: &mut String,
) -> Result<(), NetlistError> {
    let hier_path = state.hier_path();
    let mut lines = Vec::new();
    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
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
        if inside_subckt {
            let only_top = inst
                .props
                .get("only_toplevel")
                .or_else(|| template_props.get("only_toplevel"))
                .or_else(|| sym.props.get("only_toplevel"))
                .is_some_and(is_truthy);
            if only_top {
                continue;
            }
        }
        if let Some(raw_val) = inst
            .props
            .get("value")
            .or_else(|| template_props.get("value"))
        {
            let evaluated = eval_inline_if_needed(
                raw_val,
                state.evaluator.as_deref_mut(),
                idx,
                Some(inst),
                Some(sym),
                schematic_name,
                &hier_path,
                state.options.strict_scripts,
                &mut state.diagnostics,
            )?;
            let trimmed = evaluated.trim_end();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_owned());
            }
        }
    }

    if let Some(block) = schematic.netlist_blocks.get("verilog") {
        let evaluated = eval_inline_if_needed(
            block,
            state.evaluator.as_deref_mut(),
            0,
            None,
            None,
            schematic_name,
            &hier_path,
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        let trimmed = evaluated.trim_end();
        if !trimmed.is_empty() {
            lines.push(trimmed.to_owned());
        }
    }

    if !lines.is_empty() {
        let _ = writeln!(out, "// ---- begin user architecture code");
        for block_text in lines {
            let _ = writeln!(out, "{block_text}");
        }
        let _ = writeln!(out, "// ---- end user architecture code");
    }
    Ok(())
}

fn emit_subcircuit_recursive(
    inst: &Instance,
    sym: &Symbol,
    state: &mut VerilogEmitState<'_, '_>,
    combined_out: &mut String,
) -> Result<(), NetlistError> {
    let template_props = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();
    let verilog_prefix = sym.props.get("verilogprefix").map(str::trim).unwrap_or("");
    let symbol_ref = instance_symbol_ref(inst);
    let raw_cell = symbol_cell_name(&symbol_ref);
    let mod_name = sanitize_hdl_ident(&format!("{verilog_prefix}{raw_cell}"));

    if state.active_stack.iter().any(|s| s == &mod_name) {
        let mut chain = state.active_stack.clone();
        chain.push(mod_name);
        return Err(NetlistError::SubcircuitCycle { chain });
    }
    if state.emitted_modules.contains(&mod_name) {
        return Ok(());
    }
    if state.active_stack.len() >= MAX_SUBCKT_DEPTH {
        return Err(NetlistError::SubcircuitDepthExceeded {
            limit: MAX_SUBCKT_DEPTH,
        });
    }

    if let Some(sym_def) = inst
        .props
        .get("verilog_sym_def")
        .or_else(|| sym.props.get("verilog_sym_def"))
        .filter(|s| !s.trim().is_empty())
    {
        state.emitted_modules.insert(mod_name.clone());
        let mut mod_buf = String::new();
        let _ = writeln!(
            mod_buf,
            "\n// expanding   symbol:  {} # of pins={}",
            inst.symbol,
            sym.pins.len()
        );
        let hier_path = state.hier_path();
        let evaluated = eval_inline_if_needed(
            sym_def,
            state.evaluator.as_deref_mut(),
            0,
            Some(inst),
            Some(sym),
            &inst.symbol,
            &hier_path,
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        let _ = writeln!(mod_buf, "{evaluated}");
        record_emitted_module(state, &mod_name, &mod_buf, combined_out);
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

    let sheet_key = crate::sheet_cycle_key(&target.name);
    if state.active_sheet_stack.iter().any(|s| s == &sheet_key) {
        let mut chain = state.active_sheet_stack.clone();
        chain.push(sheet_key);
        return Err(NetlistError::SubcircuitCycle { chain });
    }

    state.emitted_modules.insert(mod_name.clone());
    state.active_stack.push(mod_name.clone());
    state.active_sheet_stack.push(sheet_key);
    state
        .parent_stack
        .push((inst.props.clone(), template_props));

    let verilog_stop = sym.props.get("verilog_stop").is_some_and(is_truthy);
    let sub_ignore_modes = classify_hdl_sheet_instances(
        target.schematic,
        &target.name,
        &state.hier_path(),
        state.resolver,
        HdlIgnoreTarget::Verilog,
        state.options.lvs_ignore,
        state.options.strict_scripts,
        state.evaluator.as_deref_mut(),
        &mut state.diagnostics,
    )?;

    let mut mod_buf = String::new();
    let _ = writeln!(
        mod_buf,
        "\n// expanding   symbol:  {} # of pins={}",
        inst.symbol,
        sym.pins.len()
    );
    let _ = writeln!(mod_buf, "// sch_path: {}", target.name);

    let empty_graph = ConnectivityGraph::default();
    emit_preprocessor_directives(
        target.schematic,
        &empty_graph,
        &target.name,
        &sub_ignore_modes,
        state,
        &mut mod_buf,
    )?;

    let sub_ports = collect_symbol_ports(sym);
    let sub_params = extract_verilog_params(sym);
    emit_verilog_module_header(
        &mut mod_buf,
        &mod_name,
        &sub_ports,
        &sub_params,
        state.options.verilog_2001,
    );

    let mut child_subckts = Vec::new();
    if !verilog_stop {
        let sub_graph = extract_connectivity_with_options(
            target.schematic,
            state.resolver,
            &ConnectivityOptions {
                lvs_ignore: state.options.lvs_ignore,
                respect_spice_ignore: false,
                instance_overrides: Some(&sub_ignore_modes),
            },
        )?;
        state
            .diagnostics
            .extend(sub_graph.diagnostics.iter().cloned());

        let (signals, declared_widths) =
            collect_verilog_signals(&sub_graph, target.schematic, state.resolver);
        emit_signal_declarations(&mut mod_buf, &signals);
        child_subckts = emit_sheet_elements(
            target.schematic,
            &sub_graph,
            &target.name,
            &sub_ignore_modes,
            &declared_widths,
            state,
            &mut mod_buf,
        )?;
    }

    emit_user_architecture_code(
        target.schematic,
        &target.name,
        true,
        &sub_ignore_modes,
        state,
        &mut mod_buf,
    )?;
    let _ = writeln!(mod_buf, "endmodule");

    record_emitted_module(state, &mod_name, &mod_buf, combined_out);
    state.parent_stack.pop();

    for (child_inst, child_sym) in child_subckts {
        emit_subcircuit_recursive(&child_inst, &child_sym, state, combined_out)?;
    }

    state.active_sheet_stack.pop();
    state.active_stack.pop();
    Ok(())
}

fn record_emitted_module(
    state: &mut VerilogEmitState<'_, '_>,
    mod_name: &str,
    mod_buf: &str,
    combined_out: &mut String,
) {
    state.modules.push(mod_name.to_owned());
    if state.options.split_files {
        state
            .files
            .insert(format!("{mod_name}.v"), mod_buf.trim_start().to_owned());
    }
    combined_out.push_str(mod_buf);
}

fn collect_symbol_ports(sym: &Symbol) -> Vec<VerilogPortDecl> {
    let mut ports = Vec::new();
    let mut seen = BTreeSet::new();

    for pin in &sym.pins {
        if is_pin_verilog_ignored(pin) || !seen.insert(pin.name.clone()) {
            continue;
        }
        let (base_name, range) = split_bus_name(&pin.name);
        let sig_type = pin
            .props
            .get("verilog_type")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("wire")
            .to_owned();
        let value = pin
            .props
            .get("value")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        ports.push(VerilogPortDecl {
            raw_name: pin.name.clone(),
            base_name: base_name.to_owned(),
            range: range.map(str::to_owned),
            direction: pin.dir.clone(),
            sig_type,
            value,
        });
    }

    if let Some(extra) = sym.props.get("verilog_extra") {
        let extra_dirs = sym
            .props
            .get("verilog_extra_dir")
            .map(parse_template_props)
            .unwrap_or_default();
        for tok in extra.split_whitespace() {
            if !seen.insert(tok.to_owned()) {
                continue;
            }
            let dir = match extra_dirs.get(tok).map(str::trim) {
                Some("input") => PinDirection::In,
                Some("output") => PinDirection::Out,
                _ => PinDirection::InOut,
            };
            let (base_name, range) = split_bus_name(tok);
            ports.push(VerilogPortDecl {
                raw_name: tok.to_owned(),
                base_name: base_name.to_owned(),
                range: range.map(str::to_owned),
                direction: dir,
                sig_type: "wire".to_owned(),
                value: None,
            });
        }
    }

    ports
}

fn resolve_inst_symbol<'a>(
    inst: &'a Instance,
    resolver: &'a dyn SymbolResolver,
) -> Option<&'a Symbol> {
    ferroschem_core::resolve_instance_symbol(inst, resolver)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferroschem_core::{MemoryLibrary, Pin, Point, Rotation, Wire};

    fn port_sym(kind: &str) -> Symbol {
        let mut s = Symbol::default();
        s.props.set("type", kind);
        s.pins
            .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
        s
    }

    #[test]
    fn generates_hierarchical_verilog_1995_and_2001_with_split_files() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::default();
        lib.insert_symbol("ipin.sym", port_sym("ipin"));
        lib.insert_symbol("opin.sym", port_sym("opin"));

        let mut inv_sym = Symbol::default();
        inv_sym.props.set("type", "subcircuit");
        inv_sym.props.set("verilog_stop", "true");
        inv_sym.props.set("template", "name=x1 del=200");
        inv_sym
            .pins
            .push(Pin::new("A", PinDirection::In, Point::new(-20.0, 0.0)));
        inv_sym
            .pins
            .push(Pin::new("Y", PinDirection::Out, Point::new(20.0, 0.0)));
        lib.insert_symbol("inv.sym", inv_sym);

        let mut inv_sch = Schematic::default();
        inv_sch.netlist_blocks.set("verilog", "assign #del Y = ~A;");
        lib.insert_schematic("inv.sch", inv_sch);

        let mut top = Schematic::default();
        let mut p_in = Properties::default();
        p_in.set("name", "p1");
        p_in.set("lab", "IN[1:0]");
        top.instances.push(Instance {
            symbol: "ipin.sym".into(),
            pos: Point::new(-20.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: p_in,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut p_out = Properties::default();
        p_out.set("name", "p2");
        p_out.set("lab", "OUT[1:0]");
        top.instances.push(Instance {
            symbol: "opin.sym".into(),
            pos: Point::new(20.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: p_out,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut x1 = Properties::default();
        x1.set("name", "U[1:0]");
        x1.set("del", "50");
        top.instances.push(Instance {
            symbol: "inv.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: x1,
            raw_text: None,
            embedded_symbol: None,
        });

        let v95 = generate_verilog(
            &top,
            &lib,
            &VerilogOptions {
                top_name: "top_chip".into(),
                verilog_2001: false,
                split_files: true,
                ..Default::default()
            },
        )?;
        assert_eq!(v95.modules, vec!["top_chip", "inv"]);
        assert!(v95.files.contains_key("top_chip.v"));
        assert!(v95.files.contains_key("inv.v"));
        assert!(v95.text.contains("module top_chip (\n  OUT ,\n  IN\n);"));
        assert!(v95.text.contains("  output [1:0] OUT ;"));
        assert!(v95.text.contains("U_1 (\n .A( IN[1] ),\n .Y( OUT[1] )\n);"));
        assert!(v95.text.contains("  parameter   del = 200 ;"));
        assert!(v95.text.contains("assign #del Y = ~A;"));

        let v2001 = generate_verilog(
            &top,
            &lib,
            &VerilogOptions {
                top_name: "top_chip".into(),
                ..Default::default()
            },
        )?;
        assert!(
            v2001
                .text
                .contains("  output wire [1:0] OUT,\n  input wire [1:0] IN")
        );
        assert!(v2001.text.contains("#(\n  parameter del = 200\n)"));
        Ok(())
    }

    #[test]
    fn respects_verilog_sym_def_ignore_short_and_cycle_detection() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::default();
        let mut blackbox = Symbol::default();
        blackbox.props.set("type", "subcircuit");
        blackbox.props.set(
            "verilog_sym_def",
            "module bb(input a, output y);\nendmodule",
        );
        blackbox
            .pins
            .push(Pin::new("a", PinDirection::In, Point::new(0.0, 0.0)));
        blackbox
            .pins
            .push(Pin::new("y", PinDirection::Out, Point::new(20.0, 0.0)));
        lib.insert_symbol("bb.sym", blackbox);

        let mut skipped = Symbol::default();
        skipped.props.set("type", "subcircuit");
        skipped.props.set("verilog_ignore", "true");
        skipped
            .pins
            .push(Pin::new("a", PinDirection::In, Point::new(0.0, 0.0)));
        lib.insert_symbol("skip.sym", skipped);

        let mut sch = Schematic::default();
        let mut p_bb = Properties::default();
        p_bb.set("name", "XBB");
        sch.instances.push(Instance {
            symbol: "bb.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: p_bb,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut p_skip = Properties::default();
        p_skip.set("name", "XSKIP");
        sch.instances.push(Instance {
            symbol: "skip.sym".into(),
            pos: Point::new(100.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: p_skip,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut wa = Properties::default();
        wa.set("lab", "sig_a");
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(-20.0, 0.0),
            props: wa,
        });

        let out = generate_verilog(&sch, &lib, &VerilogOptions::default())?;
        assert!(out.text.contains("module bb(input a, output y);"));
        assert!(!out.text.contains("XSKIP"));

        // Self-recursive subcircuit must trigger SubcircuitCycle.
        let mut cyc_sym = Symbol::default();
        cyc_sym.props.set("type", "subcircuit");
        cyc_sym
            .pins
            .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
        lib.insert_symbol("cyc.sym", cyc_sym);
        let mut cyc_sch = Schematic::default();
        let mut cp = Properties::default();
        cp.set("name", "XREC");
        cyc_sch.instances.push(Instance {
            symbol: "cyc.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: cp,
            raw_text: None,
            embedded_symbol: None,
        });
        lib.insert_schematic("cyc.sch", cyc_sch);

        let mut top_cyc = Schematic::default();
        let mut tp = Properties::default();
        tp.set("name", "X0");
        top_cyc.instances.push(Instance {
            symbol: "cyc.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: tp,
            raw_text: None,
            embedded_symbol: None,
        });
        let Err(err) = generate_verilog(&top_cyc, &lib, &VerilogOptions::default()) else {
            return Err(NetlistError::Unsupported("expected cycle error".to_owned()));
        };
        assert!(matches!(err, NetlistError::SubcircuitCycle { .. }));

        // Cycle back to top sheet (cyc_a -> cyc_b -> cyc_a).
        let mut cyc_lib = MemoryLibrary::new();
        for name in ["cyc_a", "cyc_b"] {
            let mut sym = Symbol::default();
            sym.props.set("type", "subcircuit");
            cyc_lib.insert_symbol(format!("{name}.sym"), sym);
        }
        let mut cyc_a = Schematic::default();
        let mut pb = Properties::new();
        pb.set("name", "xb");
        cyc_a.instances.push(Instance {
            symbol: "cyc_b.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: pb,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut cyc_b = Schematic::default();
        let mut pa = Properties::new();
        pa.set("name", "xa");
        cyc_b.instances.push(Instance {
            symbol: "cyc_a.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::default(),
            flip: false,
            props: pa,
            raw_text: None,
            embedded_symbol: None,
        });
        cyc_lib.insert_schematic("cyc_a.sch", cyc_a.clone());
        cyc_lib.insert_schematic("cyc_b.sch", cyc_b);
        let Err(top_err) = generate_verilog(
            &cyc_a,
            &cyc_lib,
            &VerilogOptions {
                top_name: "cyc_a.sch".into(),
                ..VerilogOptions::default()
            },
        ) else {
            return Err(NetlistError::Unsupported("expected cycle error".to_owned()));
        };
        assert!(matches!(
            top_err,
            NetlistError::SubcircuitCycle { chain }
                if chain == vec!["cyc_a", "cyc_b", "cyc_a"]
        ));
        Ok(())
    }
}
