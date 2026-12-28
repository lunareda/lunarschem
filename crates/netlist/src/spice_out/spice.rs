// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Flat and hierarchical SPICE netlist generator over [`lunarschem_core::Schematic`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use lunarschem_core::{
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
use crate::spice_out::cosim::{CosimReport, LogicFamily, plan_sheet};
use crate::spice_out::hdl_cells::HdlCells;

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
    /// Write Verilog and VHDL blocks as cells of a layout, not as code to run. LVS always does.
    #[serde(default)]
    pub hdl_cells: bool,
    /// Logic levels for the converters next to Verilog and VHDL blocks, by family name.
    #[serde(default)]
    pub logic_families: BTreeMap<String, LogicFamily>,
    /// Which family each converter takes, by net and direction (see `cosim_rules`).
    #[serde(default)]
    pub connect_rules: Vec<crate::cosim_rules::ConnectRule>,
    /// Optional custom bus delimiter configured in `xschemrc` (`bus_replacement_char`).
    #[serde(default)]
    pub bus_replacement_char: Option<String>,
    /// The simulator that the netlist is for, by name or as its command; empty is ngspice. Commands
    /// that name another one stay out.
    #[serde(default)]
    pub simulator: String,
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
            hdl_cells: false,
            logic_families: BTreeMap::new(),
            connect_rules: Vec::new(),
            bus_replacement_char: None,
            simulator: String::new(),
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
    /// The Verilog and VHDL blocks written as `d_cosim` instances, and what was added for them.
    #[serde(default)]
    pub cosim: CosimReport,
    /// The blocks written as cells: their subcircuits have pins only.
    #[serde(default)]
    pub hdl_cells: Vec<String>,
    /// For each subcircuit, the parts in it that the layout leaves out (`lvs_ignore`), such as a
    /// capacitor on the board. Empty for a netlist that leaves them out itself.
    #[serde(default)]
    pub off_chip: BTreeMap<String, Vec<String>>,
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
        cosim: CosimReport::default(),
        off_chip: BTreeMap::new(),
        hdl_cells: (options.hdl_cells || effective_lvs_netlist).then(HdlCells::default),
    };

    let _ = writeln!(out, "** sch_path: {}", options.top_name);

    if let Some(delim) = options.bus_replacement_char.as_deref() {
        let trimmed = delim.trim();
        if !trimmed.is_empty() && trimmed != "[]" {
            state.diagnostics.push(ConnectivityDiagnostic::UnsupportedFeature {
                feature: "bus_replacement_char".to_owned(),
                detail: format!(
                    "custom delimiter `{trimmed}` from xschemrc is parsed, but SPICE netlisting currently preserves `[]`"
                ),
            });
        }
    }
    for inst in &schematic.instances {
        if inst.embedded_symbol.is_none()
            && lunarschem_core::is_generator_ref(&inst.symbol)
            && inst.symbol.contains("@lab")
            && inst.props.get("lab").is_none()
        {
            let label = inst.instance_name().unwrap_or("<unnamed>");
            state.diagnostics.push(ConnectivityDiagnostic::UnsupportedFeature {
                feature: "dynamic_generator_lab".to_owned(),
                detail: format!(
                    "instance `{label}` generator `{}` references `@lab` without an instance `lab` property (dynamic net-label expansion is not yet supported)",
                    inst.symbol
                ),
            });
        }
    }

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

    join_names(&top_graph, &state, &mut out);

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

    let hdl_cells = state
        .hdl_cells
        .as_ref()
        .map(|cells| cells.write(&mut out, &state.subcircuits))
        .unwrap_or_default();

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
            cosim: state.cosim,
            hdl_cells,
            off_chip: BTreeMap::new(),
        });
    }

    Ok(SpiceNetlist {
        text: out,
        subcircuits: state.subcircuits,
        globals,
        diagnostics: state.diagnostics,
        cosim: state.cosim,
        hdl_cells,
        off_chip: state.off_chip,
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
    cosim: CosimReport,
    hdl_cells: Option<HdlCells>,
    off_chip: BTreeMap<String, Vec<String>>,
}

impl EmitState<'_, '_> {
    fn collect_globals(&mut self, graph: &ConnectivityGraph) {
        for net in graph.nets.values() {
            if matches!(
                net.global_kind,
                Some(GlobalKind::Global | GlobalKind::Ground)
            ) {
                // On a net with several names only these are global: a pin tied to ground is not.
                let mut names = net.global_names.as_slice();
                if names.is_empty() {
                    names = std::slice::from_ref(&net.name);
                }
                for sig in names.iter().flat_map(|name| expand_signal_list(name)) {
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

        if mode == InstanceIgnoreMode::Emit && state.effective_lvs_ignore {
            mode = lvs_ignore_mode(
                idx,
                inst,
                sym,
                &template_props,
                schematic_name,
                &hier_path,
                state,
            )?;
        }

        modes.push(mode);
    }
    Ok(modes)
}

/// What LVS does with a part, by its `lvs_ignore`.
fn lvs_ignore_mode(
    idx: usize,
    inst: &Instance,
    sym: &Symbol,
    template_props: &Properties,
    schematic_name: &str,
    hier_path: &str,
    state: &mut EmitState<'_, '_>,
) -> Result<InstanceIgnoreMode, NetlistError> {
    let Some(raw) = inst
        .props
        .get("lvs_ignore")
        .or_else(|| template_props.get("lvs_ignore"))
        .or_else(|| sym.props.get("lvs_ignore"))
    else {
        return Ok(InstanceIgnoreMode::Emit);
    };
    let eval = eval_inline_if_needed(
        raw,
        state.evaluator.as_deref_mut(),
        idx,
        Some(inst),
        Some(sym),
        schematic_name,
        hier_path,
        state.options.strict_scripts,
        &mut state.diagnostics,
    )?;
    Ok(parse_ignore_mode(&eval))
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

/// Whether the commands of `inst` name a simulator other than `active`. Only a symbol whose template has
/// a `simulator` lets a sheet choose one, as `simulator_commands.sym` does.
fn for_another_simulator(inst: &Instance, template: &Properties, active: &str) -> bool {
    let Some(default) = template.get("simulator") else {
        return false;
    };
    let wanted = inst.props.get("simulator").unwrap_or(default).trim();
    let active = match active.trim() {
        "" => "ngspice",
        active => active,
    };
    !active
        .to_ascii_lowercase()
        .contains(&wanted.to_ascii_lowercase())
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
        if for_another_simulator(inst, &template_props, &state.options.simulator) {
            continue;
        }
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

/// Join the names of a net that has several, such as a pin of the cell that is wired to ground. The parts
/// on the sheet all use one of them, so without this the others would hang in the air outside. A layout's
/// netlist has no such resistor, so LVS goes without and reports the difference.
fn join_names(graph: &ConnectivityGraph, state: &EmitState<'_, '_>, out: &mut String) {
    if state.effective_lvs_netlist {
        return;
    }
    let mut count = 0_usize;
    for net in graph.nets.values() {
        let own = expand_signal_list(&net.name);
        for name in &net.joined_names {
            let _ = writeln!(out, "* {name} and {} are one net on this sheet", net.name);
            for (a, b) in own.iter().zip(expand_signal_list(name)) {
                count = count.saturating_add(1);
                let _ = writeln!(out, "Rlunar_join{count} {a} {b} 1m");
            }
        }
    }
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
    let cosim = if state.hdl_cells.is_some() {
        None
    } else {
        plan_sheet(
            schematic,
            graph,
            ignore_modes,
            state.resolver,
            &state.options.logic_families,
            &state.options.connect_rules,
            schematic_name,
            state.active_stack.is_empty(),
            &mut state.cosim,
        )?
    };
    for (idx, inst) in schematic.instances.iter().enumerate() {
        if ignore_modes.get(idx).copied().unwrap_or_default() != InstanceIgnoreMode::Emit {
            continue;
        }
        if cosim.as_ref().is_some_and(|c| c.handled.contains(&idx)) {
            continue;
        }
        let Some(sym) = resolve_inst_symbol(inst, state.resolver) else {
            continue;
        };
        let role = SymbolRole::classify(sym);
        if role != SymbolRole::Device {
            continue;
        }
        let cells = state.hdl_cells.as_mut();
        let block = cells.and_then(|cells| cells.as_cell(inst, sym));
        let sym = block.as_ref().unwrap_or(sym);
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
        if !effective_lvs_ignore && let Some(cell) = state.active_stack.last().cloned() {
            let template_props = sym
                .props
                .get("template")
                .map(parse_template_props)
                .unwrap_or_default();
            let mode = lvs_ignore_mode(
                idx,
                inst,
                sym,
                &template_props,
                schematic_name,
                &hier_path,
                state,
            )?;
            if mode == InstanceIgnoreMode::Skip {
                let cards = lines.iter().flat_map(|text| text.lines());
                let names = cards
                    .filter_map(|card| card.split_whitespace().next())
                    .filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()))
                    .map(str::to_owned);
                state.off_chip.entry(cell).or_default().extend(names);
            }
        }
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
    if let Some(sheet) = cosim {
        for line in sheet.lines {
            let _ = writeln!(out, "{line}");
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
                symbol: format!("{}`{}`", crate::connectivity::SHEET_OF, inst.symbol),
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
                symbol: format!(
                    "{}`{wanted}` (`{}` used instead)",
                    crate::connectivity::OTHER_SHEET,
                    target.name
                ),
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

    join_names(&sub_graph, state, out);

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
    lunarschem_core::resolve_instance_symbol(inst, resolver)
}

pub(super) fn expand_signal_list(raw: &str) -> Vec<String> {
    match expand_label(raw) {
        Ok(exp) if !exp.is_empty() => exp.items,
        _ => vec![raw.trim().to_owned()],
    }
}

fn normalize_model_key(text: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let mut words = trimmed.split_whitespace();
        let Some(first) = words.next() else {
            continue;
        };
        if first.eq_ignore_ascii_case(".model")
            && let Some(name) = words.next()
        {
            return format!(".model {}", name.to_ascii_lowercase());
        }
        return std::iter::once(first)
            .chain(words.take(1))
            .collect::<Vec<_>>()
            .join("")
            .to_ascii_lowercase();
    }
    text.trim().to_ascii_lowercase()
}
