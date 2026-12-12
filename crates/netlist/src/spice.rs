// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Flat and hierarchical SPICE netlist generator over [`ferroschem_core::Schematic`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use ferroschem_core::{
    InlineEvaluator, Instance, PinDirection, Properties, Schematic, Symbol, SymbolResolver,
    instance_schematic_ref, parse_template_props, resolve_subcircuit_sheet,
};

use crate::NetlistError;
use crate::bus::expand_label;
use crate::connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, ConnectivityOptions, GlobalKind, InstanceIgnoreMode,
    SymbolRole, extract_connectivity_with_options, parse_ignore_mode,
};
use crate::spice_flatten::flatten_spice_netlist;
use crate::spice_format::{
    SpiceFormatEnv, eval_inline_if_needed, expand_spice_attr_with_eval,
    format_spice_instance_already_checked, instance_symbol_ref, subcircuit_default_params,
    subcircuit_port_names, symbol_cell_name,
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
    #[serde(default)]
    pub lvs_netlist: bool,
    #[serde(default)]
    pub lvs_ignore: bool,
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
            lvs_netlist: false,
            lvs_ignore: false,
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
    let (effective_top_is_subckt, effective_lvs_netlist, effective_lvs_ignore) =
        resolve_netlist_options(schematic, resolver, options);
    let top_sub = effective_top_is_subckt || effective_lvs_netlist;

    let mut out = String::new();
    let mut state = EmitState {
        resolver,
        options,
        effective_lvs_netlist,
        effective_lvs_ignore,
        top_sub,
        evaluator,
        globals: BTreeSet::new(),
        device_models: BTreeMap::new(),
        emitted_subckts: BTreeSet::new(),
        subcircuits: Vec::new(),
        active_stack: Vec::new(),
        active_sheet_stack: vec![crate::sheet_cycle_key(&options.top_name)],
        parent_stack: Vec::new(),
        diagnostics: Vec::new(),
    };

    let _ = writeln!(out, "** sch_path: {}", options.top_name);

    let evaluated = evaluate_labels(schematic, &options.top_name, &mut state)?;
    let schematic = evaluated.as_ref();
    let top_ignore_modes = classify_sheet_instances(schematic, &options.top_name, &mut state)?;

    // 1. Top-level header code (`type=netlist_commands` with `place=header`).
    let empty_graph = ConnectivityGraph::default();
    emit_netlist_commands(
        schematic,
        &empty_graph,
        &options.top_name,
        CommandPlacement::Header,
        false,
        &top_ignore_modes,
        &mut state,
        &mut out,
    )?;

    // 2. Connectivity extraction for the top sheet (reusing pre-evaluated ignore/short modes).
    let top_graph = extract_connectivity_with_options(
        schematic,
        resolver,
        &ConnectivityOptions {
            lvs_ignore: effective_lvs_ignore,
            respect_spice_ignore: true,
            instance_overrides: Some(&top_ignore_modes),
        },
    )?;
    state.collect_globals(&top_graph);
    state
        .diagnostics
        .extend(top_graph.diagnostics.iter().cloned());

    // 3. Top `.subckt` wrapper (commented unless `top_is_subckt` or `lvs_netlist` is true).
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
    let top_prefix = if top_sub { "" } else { "**" };
    let _ = write!(out, "{top_prefix}{subckt_kw} {top_cell}");
    for port in &top_graph.ports {
        for sig in expand_signal_list(&port.name) {
            let _ = write!(out, " {sig}");
        }
    }
    let _ = writeln!(out);

    // 4. Ports (`*.PININFO` when `top_sub`, else `*.ipin` / `*.opin` / `*.iopin`).
    emit_ports(
        schematic,
        &top_graph,
        &options.top_name,
        &top_ignore_modes,
        &mut state,
        &mut out,
    )?;

    // 5. Top-level devices + subcircuit instances.
    let queued = emit_sheet_instances(
        schematic,
        &top_graph,
        &options.top_name,
        &top_ignore_modes,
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
        &top_ignore_modes,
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

    // 7. Hierarchical `.subckt` definitions (also emitted transiently for `--flat` expansion).
    for (inst, sym) in queued {
        emit_subcircuit_recursive(&inst, &sym, &mut state, &mut out)?;
    }

    // 8. `.GLOBAL` declarations (both `global=1` and `global=ground`, excluding ground `"0"`).
    let globals: Vec<String> = state.globals.iter().cloned().collect();
    for sig in &globals {
        let _ = writeln!(out, ".GLOBAL {sig}");
    }

    // 9. Top-level `place=end` `netlist_commands` and deduplicated `device_model` entries.
    let mut end_arch = Vec::new();
    collect_netlist_commands_lines(
        schematic,
        &top_graph,
        &options.top_name,
        CommandPlacement::End,
        false,
        &top_ignore_modes,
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

    if !top_sub {
        let _ = writeln!(out, ".end");
    }

    if !options.hierarchical {
        let flattened = flatten_spice_netlist(&out, top_cell, top_sub)?;
        return Ok(SpiceNetlist {
            text: flattened,
            subcircuits: Vec::new(),
            globals,
            diagnostics: state.diagnostics,
        });
    }

    Ok(SpiceNetlist {
        text: out,
        subcircuits: state.subcircuits,
        globals,
        diagnostics: state.diagnostics,
    })
}

/// Net labels may be computed (`lab="tcleval(...)"`). Connectivity needs their values.
fn evaluate_labels<'s>(
    schematic: &'s Schematic,
    sheet_name: &str,
    state: &mut EmitState<'_, '_>,
) -> Result<Cow<'s, Schematic>, NetlistError> {
    let lvs_ignore = if state.effective_lvs_ignore { "1" } else { "0" };
    let hier_path = state.hier_path();
    let mut out = Cow::Borrowed(schematic);
    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(label) = inst.props.get("lab") else {
            continue;
        };
        if !state
            .evaluator
            .as_deref()
            .is_some_and(|e| e.needs_eval(label))
        {
            continue;
        }
        let value = eval_inline_if_needed(
            // The one setting of the netlister that labels ask for.
            &label.replace("$lvs_ignore", lvs_ignore),
            state.evaluator.as_deref_mut(),
            idx,
            Some(inst),
            resolve_inst_symbol(inst, state.resolver),
            sheet_name,
            &hier_path,
            state.options.strict_scripts,
            &mut state.diagnostics,
        )?;
        if let Some(target) = out.to_mut().instances.get_mut(idx) {
            target.props.set("lab", value.trim());
        }
    }
    Ok(out)
}

fn resolve_netlist_options(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &SpiceOptions,
) -> (bool, bool, bool) {
    let mut top_is_subckt = options.top_is_subckt;
    let mut lvs_netlist = options.lvs_netlist;
    let mut lvs_ignore = options.lvs_ignore;

    for inst in &schematic.instances {
        let Some(sym) = resolve_inst_symbol(inst, resolver) else {
            continue;
        };
        if sym.props.get("type").map(str::trim) != Some("netlist_options") {
            continue;
        }
        if inst
            .props
            .get("spice_ignore")
            .or_else(|| sym.props.get("spice_ignore"))
            .is_some_and(is_truthy)
        {
            continue;
        }
        if inst.props.get("top_is_subckt").is_some_and(is_truthy) {
            top_is_subckt = true;
        }
        if inst.props.get("lvs_netlist").is_some_and(is_truthy) {
            lvs_netlist = true;
        }
        if inst.props.get("lvs_ignore").is_some_and(is_truthy) {
            lvs_ignore = true;
        }
    }

    (top_is_subckt, lvs_netlist, lvs_ignore)
}

struct EmitState<'r, 'e> {
    resolver: &'r dyn SymbolResolver,
    options: &'r SpiceOptions,
    effective_lvs_netlist: bool,
    effective_lvs_ignore: bool,
    top_sub: bool,
    evaluator: Option<&'e mut (dyn InlineEvaluator + 'e)>,
    globals: BTreeSet<String>,
    device_models: BTreeMap<String, String>,
    emitted_subckts: BTreeSet<String>,
    subcircuits: Vec<String>,
    active_stack: Vec<String>,
    active_sheet_stack: Vec<String>,
    parent_stack: Vec<(Properties, Properties)>,
    diagnostics: Vec<ConnectivityDiagnostic>,
}

impl EmitState<'_, '_> {
    fn collect_globals(&mut self, graph: &ConnectivityGraph) {
        for net in graph.nets.values() {
            if matches!(
                net.global_kind,
                Some(GlobalKind::Global | GlobalKind::Ground)
            ) {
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

fn classify_sheet_instances(
    schematic: &Schematic,
    schematic_name: &str,
    state: &mut EmitState<'_, '_>,
) -> Result<Vec<InstanceIgnoreMode>, NetlistError> {
    let hier_path = state.hier_path();
    let mut modes = Vec::with_capacity(schematic.instances.len());
    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = resolve_inst_symbol(inst, state.resolver) else {
            modes.push(InstanceIgnoreMode::Emit);
            continue;
        };
        let template_props = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();

        let mut mode = InstanceIgnoreMode::Emit;
        if let Some(raw_spice) = inst
            .props
            .get("spice_ignore")
            .or_else(|| template_props.get("spice_ignore"))
            .or_else(|| sym.props.get("spice_ignore"))
        {
            let eval = eval_inline_if_needed(
                raw_spice,
                state.evaluator.as_deref_mut(),
                idx,
                Some(inst),
                Some(sym),
                schematic_name,
                &hier_path,
                state.options.strict_scripts,
                &mut state.diagnostics,
            )?;
            mode = parse_ignore_mode(&eval);
        }

        if mode == InstanceIgnoreMode::Emit
            && state.effective_lvs_ignore
            && let Some(raw_lvs) = inst
                .props
                .get("lvs_ignore")
                .or_else(|| template_props.get("lvs_ignore"))
                .or_else(|| sym.props.get("lvs_ignore"))
        {
            let eval = eval_inline_if_needed(
                raw_lvs,
                state.evaluator.as_deref_mut(),
                idx,
                Some(inst),
                Some(sym),
                schematic_name,
                &hier_path,
                state.options.strict_scripts,
                &mut state.diagnostics,
            )?;
            mode = parse_ignore_mode(&eval);
        }

        modes.push(mode);
    }
    Ok(modes)
}

fn is_truthy(raw: &str) -> bool {
    let t = raw.trim();
    t.eq_ignore_ascii_case("true") || t == "1"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandPlacement {
    Header,
    Body,
    End,
    AnyInSubckt,
}

#[allow(clippy::too_many_arguments)]
fn emit_netlist_commands(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    placement: CommandPlacement,
    inside_subckt: bool,
    ignore_modes: &[InstanceIgnoreMode],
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
        ignore_modes,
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

#[allow(clippy::too_many_arguments)]
fn collect_netlist_commands_lines(
    schematic: &Schematic,
    graph: &ConnectivityGraph,
    schematic_name: &str,
    placement: CommandPlacement,
    inside_subckt: bool,
    ignore_modes: &[InstanceIgnoreMode],
    state: &mut EmitState<'_, '_>,
    out: &mut Vec<String>,
) -> Result<(), NetlistError> {
    let hier_path = state.hier_path();
    let spiceprefix_enabled = state.options.spiceprefix;
    let strict_scripts = state.options.strict_scripts;
    let env = SpiceFormatEnv {
        lvs_netlist: state.effective_lvs_netlist,
        lvs_ignore: state.effective_lvs_ignore,
        parent_inst_props: state.parent_stack.last().map(|(inst_p, _)| inst_p),
        parent_template_props: state.parent_stack.last().map(|(_, tmpl_p)| tmpl_p),
    };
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
            spiceprefix_enabled,
            &hier_path,
            env,
            state.evaluator.as_deref_mut(),
            strict_scripts,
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
    ignore_modes: &[InstanceIgnoreMode],
    state: &mut EmitState<'_, '_>,
    out: &mut String,
) -> Result<(), NetlistError> {
    if state.top_sub {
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
    let spiceprefix_enabled = state.options.spiceprefix;
    let strict_scripts = state.options.strict_scripts;
    let env = SpiceFormatEnv {
        lvs_netlist: state.effective_lvs_netlist,
        lvs_ignore: state.effective_lvs_ignore,
        parent_inst_props: state.parent_stack.last().map(|(inst_p, _)| inst_p),
        parent_template_props: state.parent_stack.last().map(|(_, tmpl_p)| tmpl_p),
    };
    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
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
            spiceprefix_enabled,
            &hier_path,
            env,
            state.evaluator.as_deref_mut(),
            strict_scripts,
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
    ignore_modes: &[InstanceIgnoreMode],
    state: &mut EmitState<'_, '_>,
    out: &mut String,
) -> Result<Vec<(Instance, Symbol)>, NetlistError> {
    let mut subckts = Vec::new();
    let hier_path = state.hier_path();
    let spiceprefix_enabled = state.options.spiceprefix;
    let strict_scripts = state.options.strict_scripts;
    let effective_lvs_netlist = state.effective_lvs_netlist;
    let effective_lvs_ignore = state.effective_lvs_ignore;
    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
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
        if !state.parent_stack.is_empty() && inst.props.get("only_toplevel").is_some_and(is_truthy)
        {
            continue;
        }

        let env = SpiceFormatEnv {
            lvs_netlist: effective_lvs_netlist,
            lvs_ignore: effective_lvs_ignore,
            parent_inst_props: state.parent_stack.last().map(|(inst_p, _)| inst_p),
            parent_template_props: state.parent_stack.last().map(|(_, tmpl_p)| tmpl_p),
        };
        let lines = format_spice_instance_already_checked(
            idx,
            inst,
            sym,
            graph,
            schematic_name,
            spiceprefix_enabled,
            &hier_path,
            env,
            state.evaluator.as_deref_mut(),
            strict_scripts,
            &mut state.diagnostics,
        )?;
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
        state.record_device_model(idx, inst, sym, graph, schematic_name)?;

        let has_sym_def = inst
            .props
            .get("spice_sym_def")
            .or_else(|| sym.props.get("spice_sym_def"))
            .is_some_and(|s| !s.trim().is_empty());
        // A PDK may compute the type (`type=tcleval([symtype])`). When that fails, the cell would
        // be called but never defined, so the failure is reported.
        let computed_type = match sym_type {
            Some(raw) if raw.starts_with("tcleval(") => Some(eval_inline_if_needed(
                raw,
                state.evaluator.as_deref_mut(),
                idx,
                Some(inst),
                Some(sym),
                schematic_name,
                &hier_path,
                strict_scripts,
                &mut state.diagnostics,
            )?),
            _ => None,
        };
        let sym_type = computed_type.as_deref().map(str::trim).or(sym_type);
        if sym_type == Some("subcircuit") || has_sym_def {
            let is_primitive = sym.props.get("spice_primitive").is_some_and(is_truthy);
            let is_lvs_primitive =
                effective_lvs_netlist && sym.props.get("lvs_primitive").is_some_and(is_truthy);
            // An instance with its own sheet does not use the default one.
            let ignore_default_sch = sym.props.get("default_schematic").map(str::trim)
                == Some("ignore")
                && instance_schematic_ref(&inst.symbol, &inst.props).is_none();
            if !is_primitive && !is_lvs_primitive && (!ignore_default_sch || has_sym_def) {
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
    let own_sheet = instance_schematic_ref(&inst.symbol, &inst.props);
    let symbol_ref = instance_symbol_ref(inst);
    let subckt_name = template_props
        .get("model")
        .filter(|m| !m.trim().is_empty() && own_sheet.is_none())
        .unwrap_or_else(|| symbol_cell_name(&symbol_ref))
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

    if let Some(sym_def) = inst
        .props
        .get("spice_sym_def")
        .or_else(|| sym.props.get("spice_sym_def"))
        .filter(|s| !s.trim().is_empty())
    {
        state.emitted_subckts.insert(subckt_name.clone());
        state.subcircuits.push(subckt_name);
        let _ = writeln!(
            out,
            "\n* expanding   symbol:  {} # of pins={}",
            symbol_ref,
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

    if let Some(wanted) = own_sheet.filter(|s| *s != target.name) {
        // xschem falls back to the symbol's sheet too, but it must not go unnoticed.
        state
            .diagnostics
            .push(ConnectivityDiagnostic::UnresolvedSymbol {
                instance_index: 0,
                instance_name: inst.instance_name().map(str::to_owned),
                symbol: format!("schematic `{wanted}` (`{}` used instead)", target.name),
            });
    }

    let sheet_key = crate::sheet_cycle_key(&target.name);
    if state.active_sheet_stack.iter().any(|s| s == &sheet_key) {
        let mut chain = state.active_sheet_stack.clone();
        chain.push(sheet_key);
        return Err(NetlistError::SubcircuitCycle { chain });
    }

    state.emitted_subckts.insert(subckt_name.clone());
    state.active_stack.push(subckt_name.clone());
    state.active_sheet_stack.push(sheet_key);
    state
        .parent_stack
        .push((inst.props.clone(), template_props));

    let evaluated = evaluate_labels(target.schematic, &target.name, state)?;
    let sheet = evaluated.as_ref();
    let sub_ignore_modes = classify_sheet_instances(sheet, &target.name, state)?;
    let sub_graph = extract_connectivity_with_options(
        sheet,
        state.resolver,
        &ConnectivityOptions {
            lvs_ignore: state.effective_lvs_ignore,
            respect_spice_ignore: true,
            instance_overrides: Some(&sub_ignore_modes),
        },
    )?;
    state.collect_globals(&sub_graph);
    state
        .diagnostics
        .extend(sub_graph.diagnostics.iter().cloned());

    let _ = writeln!(
        out,
        "\n* expanding   symbol:  {} # of pins={}",
        symbol_ref,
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
    let header_ports = subcircuit_port_names(sym, state.effective_lvs_netlist);
    if !header_ports.is_empty() || sym.pins.is_empty() {
        // Without pins on the symbol its instances connect nothing, so the cell has no ports.
        for sig in header_ports {
            let _ = write!(out, " {sig}");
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

    emit_ports(
        sheet,
        &sub_graph,
        &target.name,
        &sub_ignore_modes,
        state,
        out,
    )?;

    let child_subckts = emit_sheet_instances(
        sheet,
        &sub_graph,
        &target.name,
        &sub_ignore_modes,
        state,
        out,
    )?;

    let mut sub_arch = Vec::new();
    collect_netlist_commands_lines(
        sheet,
        &sub_graph,
        &target.name,
        CommandPlacement::AnyInSubckt,
        true,
        &sub_ignore_modes,
        state,
        &mut sub_arch,
    )?;
    if let Some(block) = sheet.netlist_blocks.get("spice") {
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
    state.parent_stack.pop();

    for (child_inst, child_sym) in child_subckts {
        emit_subcircuit_recursive(&child_inst, &child_sym, state, out)?;
    }

    state.active_sheet_stack.pop();
    state.active_stack.pop();
    Ok(())
}

fn resolve_inst_symbol<'a>(
    inst: &'a Instance,
    resolver: &'a dyn SymbolResolver,
) -> Option<&'a Symbol> {
    ferroschem_core::resolve_instance_symbol(inst, resolver)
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
            raw_text: None,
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
        assert!(netlist.text.contains(".GLOBAL VDD"));
        assert!(netlist.text.contains(".op"));
        assert!(netlist.text.ends_with(".end\n"));

        let flat = generate_spice(
            &top,
            &lib,
            &SpiceOptions {
                top_name: "top.sch".into(),
                hierarchical: false,
                ..SpiceOptions::default()
            },
        )?;
        assert!(flat.subcircuits.is_empty());
        assert!(!flat.text.contains(".subckt buf"));
        assert!(!flat.text.contains("X1 A B buf"));
        assert!(flat.text.contains("Rsub_X1 A B 4.7k m=1"));
        assert!(flat.text.contains("Rsub_X2 B Y 10k m=1"));
        assert!(flat.text.contains(".GLOBAL VDD"));
        Ok(())
    }

    #[test]
    fn emits_pinless_subcircuit_pinless_primitive_and_global_ground() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();

        // Pinless `type=subcircuit` symbol (like sky130_tests/test_nmos.sym) backed by `.sch`.
        let mut runner_sym = Symbol::default();
        runner_sym.props.set("type", "subcircuit");
        runner_sym.props.set("format", "@name @pinlist @symname");
        runner_sym.props.set("template", "name=x1");
        lib.insert_symbol("sky130_tests/test_nmos.sym", runner_sym);

        let mut runner_sch = Schematic::default();
        runner_sch.instances.push(make_inst(
            "devices/res.sym",
            Point::new(0.0, 0.0),
            &[("name", "Rinner"), ("value", "2.2k")],
        ));
        lib.insert_schematic("sky130_tests/test_nmos.sch", runner_sch);

        lib.insert_symbol(
            "devices/res.sym",
            two_pin_sym("resistor", "@name @pinlist @value", "name=R1 value=1k"),
        );

        // Pinless `type=primitive` stdcell symbol (like sky130_stdcells/decap_8.sym).
        let mut decap_sym = Symbol::default();
        decap_sym.props.set("type", "primitive");
        decap_sym
            .props
            .set("format", "@name @VGND @VNB @VPB @VPWR @prefix\\decap_8");
        decap_sym.props.set(
            "template",
            "name=x1 VGND=VGND VNB=VNB VPB=VPB VPWR=VPWR prefix=sky130_fd_sc_hd__",
        );
        lib.insert_symbol("sky130_stdcells/decap_8.sym", decap_sym);

        // `global=ground` symbols: `GND` must emit `.GLOBAL GND`, while `"0"` must not.
        lib.insert_symbol(
            "devices/gnd.sym",
            pin_sym("label", PinDirection::InOut, Some("ground"), Some("0")),
        );

        let mut top = Schematic::default();
        top.instances.push(make_inst(
            "sky130_tests/test_nmos.sym",
            Point::new(0.0, 0.0),
            &[("name", "x1")],
        ));
        top.instances.push(make_inst(
            "sky130_stdcells/decap_8.sym",
            Point::new(100.0, 0.0),
            &[("name", "XFILL_1")],
        ));
        top.instances.push(make_inst(
            "devices/gnd.sym",
            Point::new(200.0, 0.0),
            &[("name", "g1"), ("lab", "GND")],
        ));
        top.instances.push(make_inst(
            "devices/gnd.sym",
            Point::new(220.0, 0.0),
            &[("name", "g2"), ("lab", "0")],
        ));

        let netlist = generate_spice(
            &top,
            &lib,
            &SpiceOptions {
                top_name: "top.sch".into(),
                ..SpiceOptions::default()
            },
        )?;
        assert!(netlist.diagnostics.is_empty(), "{:?}", netlist.diagnostics);
        assert!(netlist.text.contains("x1 test_nmos\n"));
        assert!(netlist.text.contains(".subckt test_nmos\n"));
        assert!(netlist.text.contains("Rinner "));
        assert!(
            netlist
                .text
                .contains("XFILL_1 VGND VNB VPB VPWR sky130_fd_sc_hd__decap_8")
        );
        assert_eq!(netlist.globals, vec!["GND"]);
        assert!(netlist.text.contains(".GLOBAL GND\n"));
        assert!(!netlist.text.contains(".GLOBAL 0"));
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

    #[test]
    fn emits_extra_ports_filters_m_evaluates_expr_lvs_modes_and_sym_def() -> Result<(), NetlistError>
    {
        let mut lib = MemoryLibrary::new();

        let mut mos = Symbol::default();
        mos.props.set("type", "nmos");
        mos.props.set(
            "format",
            "@spiceprefix@name @pinlist @model L=@L W=@W nf=@nf ad=@ad m=@m",
        );
        mos.props.set(
            "lvs_format",
            "@spiceprefix@name @pinlist @model L=@L W=@W m=@m",
        );
        mos.props.set(
            "template",
            "name=M1 model=nfet W=1 L=0.15 nf=1 ad=\"expr('int((@nf + 1)/2) * @W / @nf * 0.29')\" m=1 spiceprefix=X",
        );
        for (idx, name) in ["d", "g", "s", "b"].iter().enumerate() {
            mos.pins.push(Pin::new(
                *name,
                PinDirection::InOut,
                Point::new(0.0, (idx as f64) * 10.0),
            ));
        }
        lib.insert_symbol("nfet.sym", mos);

        lib.insert_symbol(
            "devices/ipin.sym",
            pin_sym("ipin", PinDirection::Out, None, None),
        );
        lib.insert_symbol(
            "devices/opin.sym",
            pin_sym("opin", PinDirection::In, None, None),
        );
        lib.insert_symbol(
            "devices/res.sym",
            two_pin_sym("resistor", "@name @pinlist @value", "name=R1 value=1k"),
        );

        let mut not_sym = Symbol::default();
        not_sym.props.set("type", "subcircuit");
        not_sym.props.set(
            "format",
            "@name @pinlist @VCCPIN @VSSPIN @symname W_N=@W_N L_N=@L_N m=@m",
        );
        not_sym.props.set("extra", "VCCPIN VSSPIN");
        not_sym.props.set(
            "template",
            "name=x1 VCCPIN=VCC VSSPIN=VSS W_N=1 L_N=0.15 m=1",
        );
        not_sym
            .pins
            .push(Pin::new("y", PinDirection::Out, Point::new(20.0, 0.0)));
        not_sym
            .pins
            .push(Pin::new("a", PinDirection::In, Point::new(-20.0, 0.0)));
        lib.insert_symbol("not.sym", not_sym);

        let mut not_sch = Schematic::default();
        not_sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(20.0, 0.0),
            Some("y"),
        ));
        not_sch.wires.push(make_wire(
            Point::new(0.0, 10.0),
            Point::new(20.0, 10.0),
            Some("a"),
        ));
        not_sch.wires.push(make_wire(
            Point::new(0.0, 20.0),
            Point::new(20.0, 20.0),
            Some("VSSPIN"),
        ));
        not_sch.instances.push(make_inst(
            "devices/opin.sym",
            Point::new(20.0, 0.0),
            &[("name", "p1"), ("lab", "y")],
        ));
        not_sch.instances.push(make_inst(
            "devices/ipin.sym",
            Point::new(20.0, 10.0),
            &[("name", "p2"), ("lab", "a")],
        ));
        not_sch.instances.push(make_inst(
            "nfet.sym",
            Point::new(0.0, 0.0),
            &[("name", "M1"), ("W", "W_N"), ("L", "L_N")],
        ));
        // LVS-ignored dummy resistor (shorted in LVS mode)
        not_sch.instances.push(make_inst(
            "devices/res.sym",
            Point::new(100.0, 0.0),
            &[("name", "Rdum"), ("lvs_ignore", "short")],
        ));
        not_sch.instances.push(make_inst(
            "devices/res.sym",
            Point::new(200.0, 0.0),
            &[("name", "Rest"), ("lvs_ignore", "open")],
        ));
        lib.insert_schematic("not.sch", not_sch);

        let mut ext_sym = Symbol::default();
        ext_sym.props.set("type", "subcircuit");
        ext_sym.props.set("format", "@name @pinlist @symname");
        ext_sym.props.set(
            "spice_sym_def",
            ".subckt @symname OUT IN\nRext IN OUT 4.7k\n.ends",
        );
        ext_sym
            .pins
            .push(Pin::new("IN", PinDirection::In, Point::new(-20.0, 0.0)));
        ext_sym
            .pins
            .push(Pin::new("OUT", PinDirection::Out, Point::new(20.0, 0.0)));
        lib.insert_symbol("ext.sym", ext_sym);

        let mut top = Schematic::default();
        top.wires.push(make_wire(
            Point::new(60.0, 0.0),
            Point::new(80.0, 0.0),
            Some("A"),
        ));
        top.wires.push(make_wire(
            Point::new(120.0, 0.0),
            Point::new(140.0, 0.0),
            Some("Y"),
        ));
        top.instances.push(make_inst(
            "not.sym",
            Point::new(100.0, 0.0),
            &[("name", "x1"), ("W_N", "0.5"), ("L_N", "1")],
        ));
        top.instances.push(make_inst(
            "ext.sym",
            Point::new(100.0, 0.0),
            &[("name", "x2")],
        ));

        let sim_net = generate_spice(
            &top,
            &lib,
            &SpiceOptions {
                top_name: "top.sch".into(),
                ..SpiceOptions::default()
            },
        )?;
        assert!(
            sim_net
                .text
                .contains(".subckt not y a VCCPIN VSSPIN W_N=1 L_N=0.15\n"),
            "got:\n{}",
            sim_net.text
        );
        assert!(
            sim_net
                .text
                .contains("ad='int((1 + 1)/2) * W_N / 1 * 0.29'"),
            "got:\n{}",
            sim_net.text
        );
        assert!(sim_net.text.contains("Rdum") && sim_net.text.contains("Rest"));
        // `ext` call site pins reordered to match `spice_sym_def`'s `OUT IN` header!
        assert!(
            sim_net.text.contains("x2 Y A ext"),
            "got:\n{}",
            sim_net.text
        );
        assert!(
            sim_net
                .text
                .contains(".subckt ext OUT IN\nRext IN OUT 4.7k\n.ends")
        );

        let lvs_net = generate_spice(
            &top,
            &lib,
            &SpiceOptions {
                top_name: "top.sch".into(),
                lvs_netlist: true,
                lvs_ignore: true,
                ..SpiceOptions::default()
            },
        )?;
        assert!(lvs_net.text.contains(".subckt top\n"));
        assert!(!lvs_net.text.contains("Rdum") && !lvs_net.text.contains("Rest"));
        assert!(!lvs_net.text.contains("ad="));
        assert!(!lvs_net.text.trim_end().ends_with(".end"));
        Ok(())
    }

    #[test]
    fn expands_unnamed_bus_between_vectorized_subcircuits_and_honors_short_mode()
    -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        let mut reg_sym = Symbol::default();
        reg_sym.props.set("type", "subcircuit");
        reg_sym.props.set("format", "@name @pinlist @symname");
        reg_sym
            .pins
            .push(Pin::new("D", PinDirection::In, Point::new(-20.0, 0.0)));
        reg_sym
            .pins
            .push(Pin::new("Q", PinDirection::Out, Point::new(20.0, 0.0)));
        lib.insert_symbol("reg.sym", reg_sym);
        lib.insert_schematic("reg.sch", Schematic::default());

        let mut short_sym = Symbol::default();
        short_sym.props.set("type", "short");
        short_sym
            .props
            .set("format", "* short @name : @#0:net_name <--> @#1:net_name");
        short_sym
            .pins
            .push(Pin::new("A", PinDirection::InOut, Point::new(-10.0, 0.0)));
        short_sym
            .pins
            .push(Pin::new("A", PinDirection::InOut, Point::new(10.0, 0.0)));
        lib.insert_symbol("short.sym", short_sym);

        let mut sch = Schematic::default();
        sch.wires.push(make_wire(
            Point::new(-40.0, 0.0),
            Point::new(-20.0, 0.0),
            Some("IN[2:0]"),
        ));
        sch.wires.push(make_wire(
            Point::new(20.0, 0.0),
            Point::new(80.0, 0.0),
            None,
        ));
        sch.wires.push(make_wire(
            Point::new(120.0, 0.0),
            Point::new(140.0, 0.0),
            Some("OUT[2:0]"),
        ));
        sch.wires.push(make_wire(
            Point::new(160.0, 0.0),
            Point::new(180.0, 0.0),
            None,
        ));
        sch.instances.push(make_inst(
            "reg.sym",
            Point::new(0.0, 0.0),
            &[("name", "x0[2:0]")],
        ));
        sch.instances.push(make_inst(
            "reg.sym",
            Point::new(100.0, 0.0),
            &[("name", "x1[2:0]")],
        ));
        sch.instances.push(make_inst(
            "short.sym",
            Point::new(150.0, 0.0),
            &[("name", "xs")],
        ));

        let res = generate_spice(
            &sch,
            &lib,
            &SpiceOptions {
                top_name: "top.sch".into(),
                ..SpiceOptions::default()
            },
        )?;
        assert!(
            res.text.contains("x0[2] IN[2] net1[2] reg")
                && res.text.contains("x1[2] net1[2] OUT[2] reg"),
            "expected bit-for-bit unnamed bus net1[2..0], got:\n{}",
            res.text
        );
        assert!(
            res.text.contains("* short xs : OUT[2:0] <--> OUT[2:0]"),
            "got:\n{}",
            res.text
        );
        Ok(())
    }

    #[test]
    fn detects_cycles_back_to_top_sheet() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        for name in ["cyc_a", "cyc_b"] {
            let mut sym = Symbol::default();
            sym.props.set("type", "subcircuit");
            sym.props.set("format", "@name @symname");
            lib.insert_symbol(format!("{name}.sym"), sym);
        }

        let mut sch_a = Schematic::default();
        sch_a.instances.push(make_inst(
            "cyc_b.sym",
            Point::new(0.0, 0.0),
            &[("name", "xb")],
        ));
        let mut sch_b = Schematic::default();
        sch_b.instances.push(make_inst(
            "cyc_a.sym",
            Point::new(0.0, 0.0),
            &[("name", "xa")],
        ));
        lib.insert_schematic("cyc_a.sch", sch_a.clone());
        lib.insert_schematic("cyc_b.sch", sch_b);

        let err = generate_spice(
            &sch_a,
            &lib,
            &SpiceOptions {
                top_name: "cyc_a.sch".into(),
                ..SpiceOptions::default()
            },
        );
        assert!(matches!(
            err,
            Err(NetlistError::SubcircuitCycle { chain })
                if chain == vec!["cyc_a", "cyc_b", "cyc_a"]
        ));
        Ok(())
    }
}
