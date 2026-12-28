// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Flat and hierarchical VHDL netlist generator over [`lunarschem_core::Schematic`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use lunarschem_core::{
    InlineEvaluator, Instance, Properties, Schematic, Symbol, SymbolResolver, parse_template_props,
    resolve_subcircuit_sheet,
};

use crate::NetlistError;
use crate::connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, ConnectivityOptions, InstanceIgnoreMode, SymbolRole,
    extract_connectivity_with_options,
};
use crate::hdl::{
    HdlIgnoreTarget, classify_hdl_sheet_instances, is_hdl_non_element_symbol, sanitize_hdl_ident,
    split_bus_name,
};
use crate::spice::MAX_SUBCKT_DEPTH;
use crate::spice_format::{
    eval_inline_if_needed, instance_symbol_ref, is_truthy, symbol_cell_name,
};
use crate::verilog_format::VerilogFormatConfig;
use crate::vhdl_format::{
    VhdlPortDecl, VhdlSignalDecl, collect_vhdl_signals, emit_vhdl_header, extract_vhdl_generics,
    format_vhdl_instance, format_vhdl_vector_type, is_pin_vhdl_ignored,
};

/// Configuration options controlling VHDL netlist generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VhdlOptions {
    pub top_name: String,
    pub hierarchical: bool,
    #[serde(default)]
    pub split_files: bool,
    #[serde(default)]
    pub strict_scripts: bool,
    #[serde(default)]
    pub lvs_ignore: bool,
}

impl Default for VhdlOptions {
    fn default() -> Self {
        Self {
            top_name: "top".to_owned(),
            hierarchical: true,
            split_files: false,
            strict_scripts: false,
            lvs_ignore: false,
        }
    }
}

/// Generated VHDL netlist text plus entity metadata, optional per-file map, and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VhdlNetlist {
    pub text: String,
    pub entities: Vec<String>,
    pub files: BTreeMap<String, String>,
    pub diagnostics: Vec<ConnectivityDiagnostic>,
}

/// Generate a flat or hierarchical VHDL netlist from `schematic` using `resolver`.
pub fn generate_vhdl(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &VhdlOptions,
) -> Result<VhdlNetlist, NetlistError> {
    generate_vhdl_with_evaluator(schematic, resolver, options, None)
}

/// Generate a flat or hierarchical VHDL netlist, evaluating inline script attributes
/// (such as `tcleval(...)` / `lua(...)`) via `evaluator` when provided.
pub fn generate_vhdl_with_evaluator<'e>(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &VhdlOptions,
    evaluator: Option<&'e mut (dyn InlineEvaluator + 'e)>,
) -> Result<VhdlNetlist, NetlistError> {
    let mut state = VhdlEmitState {
        resolver,
        options,
        evaluator,
        emitted_entities: BTreeSet::new(),
        entities: Vec::new(),
        files: BTreeMap::new(),
        active_stack: Vec::new(),
        active_sheet_stack: vec![crate::sheet_cycle_key(&options.top_name)],
        parent_stack: Vec::new(),
        diagnostics: Vec::new(),
    };

    let top_ent_name = sanitize_hdl_ident(symbol_cell_name(&options.top_name));
    let mut top_buf = String::new();
    let _ = writeln!(top_buf, "-- sch_path: {}", options.top_name);

    let top_ignore_modes = classify_hdl_sheet_instances(
        schematic,
        &options.top_name,
        "",
        resolver,
        HdlIgnoreTarget::Vhdl,
        options.lvs_ignore,
        options.strict_scripts,
        state.evaluator.as_deref_mut(),
        &mut state.diagnostics,
    )?;

    emit_directive_blocks(
        schematic,
        &top_ignore_modes,
        resolver,
        "package",
        &mut top_buf,
    );
    emit_directive_blocks(schematic, &top_ignore_modes, resolver, "use", &mut top_buf);

    let top_ports = collect_top_vhdl_ports(schematic, &top_ignore_modes, resolver);
    let top_port_bases: BTreeSet<String> = top_ports.iter().map(|p| p.base_name.clone()).collect();
    let top_sym_opt = resolver
        .resolve_symbol(&format!("{top_ent_name}.sym"))
        .or_else(|| resolver.resolve_symbol(&format!("{top_ent_name}.lsym")));
    let top_generics = top_sym_opt.map(extract_vhdl_generics).unwrap_or_default();
    let top_port_attrs =
        collect_directive_lines(schematic, &top_ignore_modes, resolver, "port_attributes");

    emit_vhdl_header(
        &mut top_buf,
        "entity",
        &top_ent_name,
        &top_generics,
        &top_ports,
        &top_port_attrs,
    );
    let _ = writeln!(
        top_buf,
        "\narchitecture arch_{top_ent_name} of {top_ent_name} is\n"
    );

    emit_component_declarations(schematic, &top_ignore_modes, resolver, &mut top_buf);

    emit_directive_blocks(
        schematic,
        &top_ignore_modes,
        resolver,
        "arch_declarations",
        &mut top_buf,
    );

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

    let (signals, declared_widths) =
        collect_vhdl_signals(&top_graph, schematic, resolver, &top_port_bases);
    emit_vhdl_signal_declarations(&mut top_buf, &signals);
    emit_directive_blocks(
        schematic,
        &top_ignore_modes,
        resolver,
        "attributes",
        &mut top_buf,
    );
    let _ = writeln!(top_buf, "begin");

    let queued = emit_vhdl_sheet_elements(
        schematic,
        &top_graph,
        &options.top_name,
        &top_ignore_modes,
        &declared_widths,
        &mut state,
        &mut top_buf,
    )?;

    emit_vhdl_user_architecture_code(
        schematic,
        &options.top_name,
        false,
        &top_ignore_modes,
        &mut state,
        &mut top_buf,
    )?;
    let _ = writeln!(top_buf, "end arch_{top_ent_name} ;");

    state.entities.push(top_ent_name.clone());
    if options.split_files {
        state
            .files
            .insert(format!("{top_ent_name}.vhdl"), top_buf.clone());
    }

    let mut combined = top_buf;
    if options.hierarchical {
        for (inst, sym) in queued {
            emit_vhdl_subcircuit_recursive(&inst, &sym, &mut state, &mut combined)?;
        }
    }

    Ok(VhdlNetlist {
        text: combined,
        entities: state.entities,
        files: state.files,
        diagnostics: state.diagnostics,
    })
}

struct VhdlEmitState<'r, 'e> {
    resolver: &'r dyn SymbolResolver,
    options: &'r VhdlOptions,
    evaluator: Option<&'e mut (dyn InlineEvaluator + 'e)>,
    emitted_entities: BTreeSet<String>,
    entities: Vec<String>,
    files: BTreeMap<String, String>,
    active_stack: Vec<String>,
    active_sheet_stack: Vec<String>,
    parent_stack: Vec<(Properties, Properties)>,
    diagnostics: Vec<ConnectivityDiagnostic>,
}

impl VhdlEmitState<'_, '_> {
    fn hier_path(&self) -> String {
        if self.active_stack.is_empty() {
            String::new()
        } else {
            format!("{}.", self.active_stack.join("."))
        }
    }
}

fn collect_directive_lines(
    schematic: &Schematic,
    ignore_modes: &[InstanceIgnoreMode],
    resolver: &dyn SymbolResolver,
    sym_type: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
        let Some(sym) = resolve_inst_symbol(inst, resolver) else {
            continue;
        };
        if sym.props.get("type").map(str::trim) != Some(sym_type) {
            continue;
        }
        if let Some(raw) = inst.raw_text.as_deref().or_else(|| inst.props.get("value")) {
            let trimmed = raw.trim_end();
            if !trimmed.is_empty() {
                out.push(trimmed.to_owned());
            }
        }
    }
    out
}

fn emit_directive_blocks(
    schematic: &Schematic,
    ignore_modes: &[InstanceIgnoreMode],
    resolver: &dyn SymbolResolver,
    sym_type: &str,
    out: &mut String,
) {
    for block in collect_directive_lines(schematic, ignore_modes, resolver, sym_type) {
        let _ = writeln!(out, "{block}");
    }
}

fn collect_top_vhdl_ports(
    schematic: &Schematic,
    ignore_modes: &[InstanceIgnoreMode],
    resolver: &dyn SymbolResolver,
) -> Vec<VhdlPortDecl> {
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
            .get("sig_type")
            .or_else(|| tmpl.get("sig_type"))
            .or_else(|| sym.props.get("sig_type"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("std_logic")
            .to_owned();
        let value = inst
            .props
            .get("value")
            .or_else(|| tmpl.get("value"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let port = VhdlPortDecl {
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

fn collect_symbol_vhdl_ports(sym: &Symbol) -> Vec<VhdlPortDecl> {
    let mut ports = Vec::new();
    let mut seen = BTreeSet::new();
    for pin in &sym.pins {
        if is_pin_vhdl_ignored(pin) || !seen.insert(pin.name.clone()) {
            continue;
        }
        let (base_name, range) = split_bus_name(&pin.name);
        let sig_type = pin
            .props
            .get("sig_type")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("std_logic")
            .to_owned();
        let value = pin
            .props
            .get("value")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        ports.push(VhdlPortDecl {
            raw_name: pin.name.clone(),
            base_name: base_name.to_owned(),
            range: range.map(str::to_owned),
            direction: pin.dir.clone(),
            sig_type,
            value,
        });
    }
    ports
}

fn emit_component_declarations(
    schematic: &Schematic,
    ignore_modes: &[InstanceIgnoreMode],
    resolver: &dyn SymbolResolver,
    out: &mut String,
) {
    let mut seen = BTreeSet::new();
    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
        let Some(sym) = resolve_inst_symbol(inst, resolver) else {
            continue;
        };
        let sym_type = sym.props.get("type").map(str::trim);
        // `hdl` blocks stand for an entity in the run's own sources.
        if !matches!(sym_type, Some("subcircuit" | "primitive" | "hdl")) {
            continue;
        }
        if sym.props.get("vhdl_primitive").is_some_and(is_truthy) {
            continue;
        }
        if inst
            .props
            .get("vhdl_format")
            .or_else(|| sym.props.get("vhdl_format"))
            .is_some_and(|s| !s.trim().is_empty())
        {
            continue;
        }
        let comp_name = sanitize_hdl_ident(symbol_cell_name(&instance_symbol_ref(inst)));
        if !seen.insert(comp_name.clone()) {
            continue;
        }
        let generics = extract_vhdl_generics(sym);
        let ports = collect_symbol_vhdl_ports(sym);
        emit_vhdl_header(out, "component", &comp_name, &generics, &ports, &[]);
        let _ = writeln!(out);
    }
}

fn emit_vhdl_signal_declarations(out: &mut String, signals: &[VhdlSignalDecl]) {
    for sig in signals {
        let ty = match sig.range.as_deref() {
            Some(r) => format_vhdl_vector_type(&sig.sig_type, r, Some(sig.ascending)),
            None => sig.sig_type.clone(),
        };
        let val_part = sig
            .value
            .as_deref()
            .map(|v| format!(" := {v}"))
            .unwrap_or_default();
        let _ = writeln!(out, "{} {} : {ty}{val_part} ;", sig.class, sig.base_name);
    }
    if !signals.is_empty() {
        let _ = writeln!(out);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_vhdl_sheet_elements(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    ignore_modes: &[InstanceIgnoreMode],
    declared_widths: &BTreeMap<String, usize>,
    state: &mut VhdlEmitState<'_, '_>,
    out: &mut String,
) -> Result<Vec<(Instance, Symbol)>, NetlistError> {
    let mut queued = Vec::new();
    let hier_path = state.hier_path();
    let cfg = VerilogFormatConfig {
        bitblast: false,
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

        let lines = format_vhdl_instance(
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
            .get("vhdl_sym_def")
            .or_else(|| sym.props.get("vhdl_sym_def"))
            .is_some_and(|s| !s.trim().is_empty());
        if sym_type == Some("subcircuit") || has_sym_def {
            let is_primitive = sym.props.get("vhdl_primitive").is_some_and(is_truthy);
            let ignore_default_sch =
                sym.props.get("default_schematic").map(str::trim) == Some("ignore");
            if !is_primitive && (!ignore_default_sch || has_sym_def) {
                queued.push((inst.clone(), sym.clone()));
            }
        }
    }
    Ok(queued)
}

fn emit_vhdl_user_architecture_code(
    schematic: &Schematic,
    schematic_name: &str,
    inside_subckt: bool,
    ignore_modes: &[InstanceIgnoreMode],
    state: &mut VhdlEmitState<'_, '_>,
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

    if let Some(block) = schematic.netlist_blocks.get("vhdl") {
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

    for block_text in lines {
        let _ = writeln!(out, "{block_text}");
    }
    Ok(())
}

fn emit_vhdl_subcircuit_recursive(
    inst: &Instance,
    sym: &Symbol,
    state: &mut VhdlEmitState<'_, '_>,
    combined_out: &mut String,
) -> Result<(), NetlistError> {
    let template_props = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();
    let ent_name = sanitize_hdl_ident(symbol_cell_name(&instance_symbol_ref(inst)));

    if state.active_stack.iter().any(|s| s == &ent_name) {
        let mut chain = state.active_stack.clone();
        chain.push(ent_name);
        return Err(NetlistError::SubcircuitCycle { chain });
    }
    if state.emitted_entities.contains(&ent_name) {
        return Ok(());
    }
    if state.active_stack.len() >= MAX_SUBCKT_DEPTH {
        return Err(NetlistError::SubcircuitDepthExceeded {
            limit: MAX_SUBCKT_DEPTH,
        });
    }

    if let Some(sym_def) = inst
        .props
        .get("vhdl_sym_def")
        .or_else(|| sym.props.get("vhdl_sym_def"))
        .filter(|s| !s.trim().is_empty())
    {
        state.emitted_entities.insert(ent_name.clone());
        let mut ent_buf = String::new();
        let _ = writeln!(
            ent_buf,
            "\n-- expanding   symbol:  {} # of pins={}",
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
        let _ = writeln!(ent_buf, "{evaluated}");
        record_emitted_entity(state, &ent_name, &ent_buf, combined_out);
        return Ok(());
    }

    let Some(target) = resolve_subcircuit_sheet(inst, state.resolver) else {
        state
            .diagnostics
            .push(ConnectivityDiagnostic::UnresolvedSymbol {
                instance_index: 0,
                instance_name: inst.instance_name().map(str::to_owned),
                symbol: format!("{}`{}`", crate::connectivity::SHEET_OF, inst.symbol),
            });
        return Ok(());
    };

    let sheet_key = crate::sheet_cycle_key(&target.name);
    if state.active_sheet_stack.iter().any(|s| s == &sheet_key) {
        let mut chain = state.active_sheet_stack.clone();
        chain.push(sheet_key);
        return Err(NetlistError::SubcircuitCycle { chain });
    }

    state.emitted_entities.insert(ent_name.clone());
    state.active_stack.push(ent_name.clone());
    state.active_sheet_stack.push(sheet_key);
    state
        .parent_stack
        .push((inst.props.clone(), template_props));

    let vhdl_stop = sym.props.get("vhdl_stop").is_some_and(is_truthy);
    let sub_ignore_modes = classify_hdl_sheet_instances(
        target.schematic,
        &target.name,
        &state.hier_path(),
        state.resolver,
        HdlIgnoreTarget::Vhdl,
        state.options.lvs_ignore,
        state.options.strict_scripts,
        state.evaluator.as_deref_mut(),
        &mut state.diagnostics,
    )?;

    let mut ent_buf = String::new();
    let _ = writeln!(
        ent_buf,
        "\n-- expanding   symbol:  {} # of pins={}",
        inst.symbol,
        sym.pins.len()
    );
    let _ = writeln!(ent_buf, "-- sch_path: {}", target.name);

    emit_directive_blocks(
        target.schematic,
        &sub_ignore_modes,
        state.resolver,
        "package",
        &mut ent_buf,
    );
    emit_directive_blocks(
        target.schematic,
        &sub_ignore_modes,
        state.resolver,
        "use",
        &mut ent_buf,
    );

    let sub_ports = collect_symbol_vhdl_ports(sym);
    let sub_port_bases: BTreeSet<String> = sub_ports.iter().map(|p| p.base_name.clone()).collect();
    let sub_generics = extract_vhdl_generics(sym);
    let sub_port_attrs = collect_directive_lines(
        target.schematic,
        &sub_ignore_modes,
        state.resolver,
        "port_attributes",
    );

    emit_vhdl_header(
        &mut ent_buf,
        "entity",
        &ent_name,
        &sub_generics,
        &sub_ports,
        &sub_port_attrs,
    );
    let _ = writeln!(ent_buf, "\narchitecture arch_{ent_name} of {ent_name} is\n");

    let mut child_subckts = Vec::new();
    if !vhdl_stop {
        emit_component_declarations(
            target.schematic,
            &sub_ignore_modes,
            state.resolver,
            &mut ent_buf,
        );
    }
    emit_directive_blocks(
        target.schematic,
        &sub_ignore_modes,
        state.resolver,
        "arch_declarations",
        &mut ent_buf,
    );

    if !vhdl_stop {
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

        let (signals, declared_widths) = collect_vhdl_signals(
            &sub_graph,
            target.schematic,
            state.resolver,
            &sub_port_bases,
        );
        emit_vhdl_signal_declarations(&mut ent_buf, &signals);
        emit_directive_blocks(
            target.schematic,
            &sub_ignore_modes,
            state.resolver,
            "attributes",
            &mut ent_buf,
        );
        let _ = writeln!(ent_buf, "begin");
        child_subckts = emit_vhdl_sheet_elements(
            target.schematic,
            &sub_graph,
            &target.name,
            &sub_ignore_modes,
            &declared_widths,
            state,
            &mut ent_buf,
        )?;
    } else {
        emit_directive_blocks(
            target.schematic,
            &sub_ignore_modes,
            state.resolver,
            "attributes",
            &mut ent_buf,
        );
        let _ = writeln!(ent_buf, "begin");
    }

    emit_vhdl_user_architecture_code(
        target.schematic,
        &target.name,
        true,
        &sub_ignore_modes,
        state,
        &mut ent_buf,
    )?;
    let _ = writeln!(ent_buf, "end arch_{ent_name} ;");

    record_emitted_entity(state, &ent_name, &ent_buf, combined_out);
    state.parent_stack.pop();

    for (child_inst, child_sym) in child_subckts {
        emit_vhdl_subcircuit_recursive(&child_inst, &child_sym, state, combined_out)?;
    }

    state.active_sheet_stack.pop();
    state.active_stack.pop();
    Ok(())
}

fn record_emitted_entity(
    state: &mut VhdlEmitState<'_, '_>,
    ent_name: &str,
    ent_buf: &str,
    combined_out: &mut String,
) {
    state.entities.push(ent_name.to_owned());
    if state.options.split_files {
        state
            .files
            .insert(format!("{ent_name}.vhdl"), ent_buf.trim_start().to_owned());
    }
    combined_out.push_str(ent_buf);
}

fn resolve_inst_symbol<'a>(
    inst: &'a Instance,
    resolver: &'a dyn SymbolResolver,
) -> Option<&'a Symbol> {
    lunarschem_core::resolve_instance_symbol(inst, resolver)
}
