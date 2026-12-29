// SPDX-License-Identifier: GPL-3.0-or-later
//! Electrical Rule Check (`erc.run`) over [`lunarschem_core::Schematic`].
//!
//! Designed for analog, mixed-signal, and digital schematics alike:
//! - `PinDirection::InOut` pins (resistors, capacitors, MOSFETs, passives) are
//!   treated as bidirectional analog terminals and never trigger false-positive
//!   digital multiple-driver warnings.
//! - Instances, wires, or pins carrying `erc_ignore=true` (or `1`) and
//!   `spice_ignore=true` are skipped cleanly.
//! - Supports flat single-sheet checks and cycle/depth-guarded hierarchical
//!   subcircuit traversal with full `hier_path` reporting for click-to-jump UI.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use lunarschem_core::{
    InlineEvaluator, Instance, Pin, PinDirection, Point, Properties, Schematic, Symbol,
    SymbolResolver, parse_template_props, resolve_subcircuit_sheet, transform_symbol_point,
};
use serde::{Deserialize, Serialize};

use crate::NetlistError;
use crate::bus::expand_label;
use crate::connectivity::{
    ConnectivityDiagnostic, ConnectivityGraph, ConnectivityOptions, Net, SymbolRole,
    extract_connectivity_with_options,
};
use crate::spice::MAX_SUBCKT_DEPTH;
use crate::spice_format::is_spice_ignored;

/// Default upper bound on ERC issues collected in a single report.
pub const DEFAULT_MAX_ERC_ISSUES: usize = 2_000;

/// Grid alignment tolerance in schematic world units.
const GRID_EPSILON: f64 = 1e-3;

/// Severity level of one [`ErcIssue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErcSeverity {
    Error,
    Warning,
    Info,
}

/// Specific electrical rule checked by [`run_erc`] / [`run_erc_hierarchical`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErcRule {
    DuplicateDesignator,
    NetShort,
    UnresolvedSymbol,
    MultipleOutputDrivers,
    UndrivenInput,
    FloatingNet,
    UnconnectedPin,
    UnnamedPort,
    DuplicatePort,
    BusWidthMismatch,
    OffGridEndpoint,
    SubcircuitCycle,
}

/// Configuration options for [`run_erc`] and [`run_erc_hierarchical`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErcOptions {
    /// Traverse subcircuit sheets referenced by hierarchical instances.
    pub hierarchy: bool,
    /// Optional grid spacing (`Some(step)`) to enable [`ErcRule::OffGridEndpoint`].
    pub check_grid: Option<f64>,
    /// Promote [`ErcRule::MultipleOutputDrivers`] from `Warning` to `Error`.
    pub strict_drivers: bool,
    /// Maximum number of issues stored before setting `truncated = true`.
    pub max_issues: usize,
    /// Maximum hierarchical subcircuit nesting depth.
    pub max_depth: usize,
}

impl Default for ErcOptions {
    fn default() -> Self {
        Self {
            hierarchy: false,
            check_grid: None,
            strict_drivers: false,
            max_issues: DEFAULT_MAX_ERC_ISSUES,
            max_depth: MAX_SUBCKT_DEPTH,
        }
    }
}

/// One diagnostic finding produced by [`run_erc`] or [`run_erc_hierarchical`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErcIssue {
    pub severity: ErcSeverity,
    pub rule: ErcRule,
    pub message: String,
    pub sheet: String,
    /// Sequence of parent instance names leading from the root sheet to `sheet`.
    pub hier_path: Vec<String>,
    pub net: Option<String>,
    pub instance_index: Option<usize>,
    pub wire_index: Option<usize>,
    pub pin_index: Option<usize>,
    pub pos: Option<Point>,
}

/// Summary report returned by [`run_erc`] and [`run_erc_hierarchical`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ErcReport {
    pub issues: Vec<ErcIssue>,
    pub error_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
    pub sheets_checked: usize,
    pub truncated: bool,
}

impl ErcReport {
    fn push(&mut self, issue: ErcIssue, max_issues: usize) {
        if self.issues.len() >= max_issues.max(1) {
            self.truncated = true;
            return;
        }
        match issue.severity {
            ErcSeverity::Error => self.error_count += 1,
            ErcSeverity::Warning => self.warning_count += 1,
            ErcSeverity::Info => self.info_count += 1,
        }
        self.issues.push(issue);
    }
}

fn is_truthy(val: &str) -> bool {
    let trimmed = val.trim();
    trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

fn is_erc_ignored(inst: &Instance, sym: &Symbol, template_props: &Properties) -> bool {
    inst.props
        .get("erc_ignore")
        .or_else(|| sym.props.get("erc_ignore"))
        .or_else(|| template_props.get("erc_ignore"))
        .is_some_and(is_truthy)
}

fn is_pin_erc_ignored(pin: &Pin) -> bool {
    pin.props.get("erc_ignore").is_some_and(is_truthy)
        || pin.props.get("spice_ignore").is_some_and(is_truthy)
}

fn resolve_inst_symbol<'a>(
    inst: &'a Instance,
    resolver: &'a dyn SymbolResolver,
) -> Option<&'a Symbol> {
    lunarschem_core::resolve_instance_symbol(inst, resolver)
}

fn pin_world_pos(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    instance_index: usize,
    pin_index: usize,
) -> Option<Point> {
    let inst = schematic.instances.get(instance_index)?;
    let sym = resolve_inst_symbol(inst, resolver)?;
    let pin = sym.pins.get(pin_index)?;
    let pt = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
    pt.is_finite().then_some(pt)
}

fn wire_midpoint(schematic: &Schematic, wire_index: usize) -> Option<Point> {
    let w = schematic.wires.get(wire_index)?;
    let mid = Point::new(0.5 * (w.a.x + w.b.x), 0.5 * (w.a.y + w.b.y));
    mid.is_finite().then_some(mid)
}

fn net_anchor_pos(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    net: &Net,
) -> Option<Point> {
    if let Some(pin) = net.device_pins.first()
        && let Some(pos) = pin_world_pos(schematic, resolver, pin.instance_index, pin.pin_index)
    {
        return Some(pos);
    }
    if let Some(&wire_idx) = net.wire_indices.first()
        && let Some(pos) = wire_midpoint(schematic, wire_idx)
    {
        return Some(pos);
    }
    if let Some(&inst_idx) = net.label_instances.first()
        && let Some(inst) = schematic.instances.get(inst_idx)
        && inst.pos.is_finite()
    {
        return Some(inst.pos);
    }
    None
}

fn net_is_fully_erc_ignored(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    net: &Net,
) -> bool {
    let any_wire_ignored = !net.wire_indices.is_empty()
        && net.wire_indices.iter().all(|&wi| {
            schematic
                .wires
                .get(wi)
                .is_some_and(|w| w.props.get("erc_ignore").is_some_and(is_truthy))
        });
    let any_pin_ignored = !net.device_pins.is_empty()
        && net.device_pins.iter().all(|pr| {
            let Some(inst) = schematic.instances.get(pr.instance_index) else {
                return false;
            };
            let Some(sym) = resolve_inst_symbol(inst, resolver) else {
                return false;
            };
            let tmpl = sym
                .props
                .get("template")
                .map(parse_template_props)
                .unwrap_or_default();
            is_erc_ignored(inst, sym, &tmpl)
                || sym.pins.get(pr.pin_index).is_some_and(is_pin_erc_ignored)
        });
    if net.device_pins.is_empty() {
        any_wire_ignored
    } else if net.wire_indices.is_empty() {
        any_pin_ignored
    } else {
        any_wire_ignored && any_pin_ignored
    }
}

fn is_on_grid(pt: Point, grid: f64) -> bool {
    if !pt.is_finite() || !grid.is_finite() || grid <= 0.0 {
        return true;
    }
    let rx = (pt.x / grid).round() * grid;
    let ry = (pt.y / grid).round() * grid;
    (pt.x - rx).abs() <= GRID_EPSILON && (pt.y - ry).abs() <= GRID_EPSILON
}

fn resolve_port_label(
    inst: &Instance,
    sym: &Symbol,
    template_props: &Properties,
) -> Option<String> {
    inst.props
        .get("lab")
        .or_else(|| template_props.get("lab"))
        .or_else(|| sym.props.get("lab"))
        .or_else(|| inst.props.get("name"))
        .or_else(|| template_props.get("name"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Run Electrical Rule Checks on a single schematic sheet.
pub fn run_erc(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    evaluator: Option<&mut dyn InlineEvaluator>,
    sheet_name: &str,
    options: &ErcOptions,
) -> Result<ErcReport, NetlistError> {
    let _ = evaluator;
    let mut report = ErcReport::default();
    check_single_sheet(schematic, resolver, sheet_name, &[], options, &mut report)?;
    Ok(report)
}

/// Run Electrical Rule Checks across `schematic` and all reachable subcircuits.
pub fn run_erc_hierarchical(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    evaluator: Option<&mut dyn InlineEvaluator>,
    root_sheet_name: &str,
    options: &ErcOptions,
) -> Result<ErcReport, NetlistError> {
    let _ = evaluator;
    let mut report = ErcReport::default();
    let mut checked_sheets = BTreeSet::new();
    let mut active_stack = Vec::new();
    check_recursive(
        schematic,
        resolver,
        root_sheet_name,
        &[],
        options,
        &mut checked_sheets,
        &mut active_stack,
        &mut report,
    )?;
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
fn check_recursive(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    sheet_name: &str,
    hier_path: &[String],
    options: &ErcOptions,
    checked_sheets: &mut BTreeSet<String>,
    active_stack: &mut Vec<String>,
    report: &mut ErcReport,
) -> Result<(), NetlistError> {
    if active_stack.len() > options.max_depth {
        return Err(NetlistError::SubcircuitDepthExceeded {
            limit: options.max_depth,
        });
    }
    let key = crate::sheet_cycle_key(sheet_name);
    if active_stack.contains(&key) {
        let mut chain = active_stack.clone();
        chain.push(key);
        report.push(
            ErcIssue {
                severity: ErcSeverity::Error,
                rule: ErcRule::SubcircuitCycle,
                message: format!("cyclic subcircuit reference: {}", chain.join(" -> ")),
                sheet: sheet_name.to_owned(),
                hier_path: hier_path.to_vec(),
                net: None,
                instance_index: None,
                wire_index: None,
                pin_index: None,
                pos: None,
            },
            options.max_issues,
        );
        return Ok(());
    }
    if !checked_sheets.insert(key.clone()) {
        return Ok(());
    }

    active_stack.push(key);
    check_single_sheet(schematic, resolver, sheet_name, hier_path, options, report)?;

    if options.hierarchy && !report.truncated {
        for (idx, inst) in schematic.instances.iter().enumerate() {
            let Some(sym) = resolve_inst_symbol(inst, resolver) else {
                continue;
            };
            let role = SymbolRole::classify(sym);
            if role != SymbolRole::Device {
                continue;
            }
            let tmpl = sym
                .props
                .get("template")
                .map(parse_template_props)
                .unwrap_or_default();
            if is_spice_ignored(inst, sym, &tmpl) || is_erc_ignored(inst, sym, &tmpl) {
                continue;
            }
            if let Some(target) = resolve_subcircuit_sheet(inst, resolver) {
                let mut child_path = hier_path.to_vec();
                let inst_label = inst
                    .instance_name()
                    .map_or_else(|| format!("inst{idx}"), str::to_owned);
                child_path.push(inst_label);
                check_recursive(
                    target.schematic,
                    resolver,
                    &target.name,
                    &child_path,
                    options,
                    checked_sheets,
                    active_stack,
                    report,
                )?;
                if report.truncated {
                    break;
                }
            }
        }
    }

    active_stack.pop();
    Ok(())
}

fn check_single_sheet(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    sheet_name: &str,
    hier_path: &[String],
    options: &ErcOptions,
    report: &mut ErcReport,
) -> Result<(), NetlistError> {
    report.sheets_checked += 1;
    let max_issues = options.max_issues;

    let graph = extract_connectivity_with_options(
        schematic,
        resolver,
        &ConnectivityOptions {
            lvs_ignore: false,
            respect_spice_ignore: true,
            instance_overrides: None,
        },
    )?;

    // 1. Lift connectivity diagnostics (UnresolvedSymbol, NetShort, BusWidthMismatch).
    for diag in &graph.diagnostics {
        match diag {
            ConnectivityDiagnostic::UnresolvedSymbol {
                instance_index,
                instance_name,
                symbol,
            } => {
                let label = instance_name.as_deref().unwrap_or("<unnamed>");
                let pos = schematic
                    .instances
                    .get(*instance_index)
                    .map(|i| i.pos)
                    .filter(|p| p.is_finite());
                report.push(
                    ErcIssue {
                        severity: ErcSeverity::Error,
                        rule: ErcRule::UnresolvedSymbol,
                        message: format!("Unresolved symbol `{symbol}` on instance `{label}`"),
                        sheet: sheet_name.to_owned(),
                        hier_path: hier_path.to_vec(),
                        net: None,
                        instance_index: Some(*instance_index),
                        wire_index: None,
                        pin_index: None,
                        pos,
                    },
                    max_issues,
                );
            }
            ConnectivityDiagnostic::NetShort {
                canonical_net,
                shorted_labels,
            } => {
                let pos = graph
                    .net(canonical_net)
                    .and_then(|n| net_anchor_pos(schematic, resolver, n));
                report.push(
                    ErcIssue {
                        severity: ErcSeverity::Error,
                        rule: ErcRule::NetShort,
                        message: format!(
                            "Net short on `{canonical_net}` between conflicting labels: {}",
                            shorted_labels.join(", ")
                        ),
                        sheet: sheet_name.to_owned(),
                        hier_path: hier_path.to_vec(),
                        net: Some(canonical_net.clone()),
                        instance_index: None,
                        wire_index: None,
                        pin_index: None,
                        pos,
                    },
                    max_issues,
                );
            }
            ConnectivityDiagnostic::InvalidBusLabel { net, message } => {
                let pos = graph
                    .net(net)
                    .and_then(|n| net_anchor_pos(schematic, resolver, n));
                report.push(
                    ErcIssue {
                        severity: ErcSeverity::Warning,
                        rule: ErcRule::BusWidthMismatch,
                        message: format!("Invalid bus label `{net}`: {message}"),
                        sheet: sheet_name.to_owned(),
                        hier_path: hier_path.to_vec(),
                        net: Some(net.clone()),
                        instance_index: None,
                        wire_index: None,
                        pin_index: None,
                        pos,
                    },
                    max_issues,
                );
            }
            ConnectivityDiagnostic::NonFiniteGeometry { .. }
            | ConnectivityDiagnostic::ScriptEvalError { .. }
            | ConnectivityDiagnostic::UnsupportedFeature { .. }
            | ConnectivityDiagnostic::StandIn { .. } => {}
        }
    }

    // 2. Instance-level checks: DuplicateDesignator & UnnamedPort.
    let mut seen_designators: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = resolve_inst_symbol(inst, resolver) else {
            continue;
        };
        let role = SymbolRole::classify(sym);
        let tmpl = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        if is_spice_ignored(inst, sym, &tmpl) || is_erc_ignored(inst, sym, &tmpl) {
            continue;
        }

        if role.is_port() && resolve_port_label(inst, sym, &tmpl).is_none() {
            report.push(
                ErcIssue {
                    severity: ErcSeverity::Error,
                    rule: ErcRule::UnnamedPort,
                    message: format!(
                        "Port instance #{idx} (`{}`) is missing a label",
                        inst.symbol
                    ),
                    sheet: sheet_name.to_owned(),
                    hier_path: hier_path.to_vec(),
                    net: None,
                    instance_index: Some(idx),
                    wire_index: None,
                    pin_index: None,
                    pos: inst.pos.is_finite().then_some(inst.pos),
                },
                max_issues,
            );
        }

        if role == SymbolRole::Device
            && let Some(name) = inst
                .instance_name()
                .or_else(|| tmpl.get("name"))
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            // SPICE takes `r1` and `R1` for the same part.
            if let Some(&first_idx) = seen_designators.get(&name.to_ascii_lowercase()) {
                report.push(
                    ErcIssue {
                        severity: ErcSeverity::Error,
                        rule: ErcRule::DuplicateDesignator,
                        message: format!(
                            "Duplicate component designator `{name}` (first seen at instance #{first_idx})"
                        ),
                        sheet: sheet_name.to_owned(),
                        hier_path: hier_path.to_vec(),
                        net: None,
                        instance_index: Some(idx),
                        wire_index: None,
                        pin_index: None,
                        pos: inst.pos.is_finite().then_some(inst.pos),
                    },
                    max_issues,
                );
            } else {
                seen_designators.insert(name.to_ascii_lowercase(), idx);
            }
        }
    }

    // 3. DuplicatePort check across extracted sheet ports.
    let mut seen_ports: BTreeMap<String, usize> = BTreeMap::new();
    for port in &graph.ports {
        let Some(inst) = schematic.instances.get(port.instance_index) else {
            continue;
        };
        let Some(sym) = resolve_inst_symbol(inst, resolver) else {
            continue;
        };
        let tmpl = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        if is_erc_ignored(inst, sym, &tmpl) {
            continue;
        }
        if let Some(&first_idx) = seen_ports.get(&port.name) {
            report.push(
                ErcIssue {
                    severity: ErcSeverity::Error,
                    rule: ErcRule::DuplicatePort,
                    message: format!(
                        "Duplicate sheet port `{}` (first declared at instance #{first_idx})",
                        port.name
                    ),
                    sheet: sheet_name.to_owned(),
                    hier_path: hier_path.to_vec(),
                    net: Some(port.net.clone()),
                    instance_index: Some(port.instance_index),
                    wire_index: None,
                    pin_index: None,
                    pos: inst.pos.is_finite().then_some(inst.pos),
                },
                max_issues,
            );
        } else {
            seen_ports.insert(port.name.clone(), port.instance_index);
        }
    }

    // 4. Net-level checks: MultipleOutputDrivers, UndrivenInput, FloatingNet,
    //    UnconnectedPin, and BusWidthMismatch.
    check_net_rules(
        schematic, resolver, &graph, sheet_name, hier_path, options, report,
    );

    // 5. Optional OffGridEndpoint check.
    if let Some(grid) = options.check_grid
        && grid.is_finite()
        && grid > 0.0
    {
        check_off_grid(
            schematic, resolver, sheet_name, hier_path, grid, max_issues, report,
        );
    }

    Ok(())
}

/// What the whole sheet does with each single net, so that `d[2]`, `d[3:0]` and `0,VDD` are judged
/// by the same nets however they are written.
#[derive(Default)]
struct NetMembers {
    driven: HashSet<String>,
    /// Those that lead to other sheets.
    outside: HashSet<String>,
    device_pins: HashMap<String, usize>,
}

impl NetMembers {
    fn of(schematic: &Schematic, resolver: &dyn SymbolResolver, graph: &ConnectivityGraph) -> Self {
        let mut members = Self::default();
        for (name, net) in &graph.nets {
            let drives = |pin_ref: &crate::connectivity::PinRef| {
                let inst = schematic.instances.get(pin_ref.instance_index)?;
                let sym = resolve_inst_symbol(inst, resolver)?;
                let pin = sym.pins.get(pin_ref.pin_index)?;
                let tmpl = sym.props.get("template").map(parse_template_props);
                let ignored =
                    is_pin_erc_ignored(pin) || is_erc_ignored(inst, sym, &tmpl.unwrap_or_default());
                Some(pin.dir != PinDirection::In && !ignored)
            };
            let driven = net.is_global
                || name == "0"
                || net.device_pins.iter().any(|pin| drives(pin) == Some(true))
                || graph
                    .ports
                    .iter()
                    .any(|port| port.net == *name && port.direction != PinDirection::Out);
            // `2*a` is the same net twice, but no more pins are at it.
            let names: BTreeSet<String> = member_names(name).into_iter().collect();
            for member in names {
                if driven {
                    members.driven.insert(member.clone());
                }
                if net.is_global || net.is_port {
                    members.outside.insert(member.clone());
                }
                *members.device_pins.entry(member).or_default() += net.device_pins.len();
            }
        }
        members
    }

    fn all_driven(&self, net: &str) -> bool {
        member_names(net).iter().all(|m| self.driven.contains(m))
    }

    /// Every member reaches more than one device pin, another sheet, or ground.
    fn all_connected(&self, net: &str) -> bool {
        member_names(net).iter().all(|m| {
            m == "0"
                || self.outside.contains(m)
                || self.device_pins.get(m).is_some_and(|pins| *pins > 1)
        })
    }
}

fn member_names(net: &str) -> Vec<String> {
    expand_label(net).map_or_else(|_| vec![net.to_owned()], |e| e.items)
}

fn check_net_rules(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    graph: &ConnectivityGraph,
    sheet_name: &str,
    hier_path: &[String],
    options: &ErcOptions,
    report: &mut ErcReport,
) {
    let max_issues = options.max_issues;
    let members = NetMembers::of(schematic, resolver, graph);

    for (net_name, net) in &graph.nets {
        if net_is_fully_erc_ignored(schematic, resolver, net) {
            continue;
        }

        let net_expanded_width = expand_label(net_name).ok().map(|e| e.items.len());

        let mut output_driver_count = 0usize;
        let mut any_driver_count = 0usize;
        let mut input_pin_count = 0usize;
        let mut first_output_pos: Option<(usize, usize, Point)> = None;
        let mut first_input_pos: Option<(usize, usize, Point)> = None;

        for port in graph.ports.iter().filter(|p| p.net == *net_name) {
            match port.direction {
                PinDirection::In => {
                    output_driver_count += 1;
                    any_driver_count += 1;
                    if first_output_pos.is_none()
                        && let Some(inst) = schematic.instances.get(port.instance_index)
                        && inst.pos.is_finite()
                    {
                        first_output_pos = Some((port.instance_index, 0, inst.pos));
                    }
                }
                PinDirection::InOut | PinDirection::Custom(_) => {
                    any_driver_count += 1;
                }
                PinDirection::Out => {}
            }
        }

        for pin_ref in &net.device_pins {
            let Some(inst) = schematic.instances.get(pin_ref.instance_index) else {
                continue;
            };
            let Some(sym) = resolve_inst_symbol(inst, resolver) else {
                continue;
            };
            let tmpl = sym
                .props
                .get("template")
                .map(parse_template_props)
                .unwrap_or_default();
            if is_erc_ignored(inst, sym, &tmpl) {
                continue;
            }
            let Some(pin) = sym.pins.get(pin_ref.pin_index) else {
                continue;
            };
            if is_pin_erc_ignored(pin) {
                continue;
            }

            let pos = pin_world_pos(
                schematic,
                resolver,
                pin_ref.instance_index,
                pin_ref.pin_index,
            );
            match pin.dir {
                PinDirection::Out => {
                    output_driver_count += 1;
                    any_driver_count += 1;
                    if first_output_pos.is_none()
                        && let Some(p) = pos
                    {
                        first_output_pos = Some((pin_ref.instance_index, pin_ref.pin_index, p));
                    }
                }
                PinDirection::In => {
                    input_pin_count += 1;
                    if first_input_pos.is_none()
                        && let Some(p) = pos
                    {
                        first_input_pos = Some((pin_ref.instance_index, pin_ref.pin_index, p));
                    }
                }
                PinDirection::InOut | PinDirection::Custom(_) => {
                    any_driver_count += 1;
                }
            }

            // Bus width mismatch against vectorized instance * pin width.
            if let Some(net_w) = net_expanded_width
                && net_w > 1
                && let Ok(pin_exp) = expand_label(&pin.name)
            {
                let inst_mult = inst
                    .instance_name()
                    .and_then(|n| expand_label(n).ok())
                    .map_or(1, |e| e.items.len());
                let expected = inst_mult.saturating_mul(pin_exp.items.len());
                let compatible = net_w == expected || (expected > 1 && expected % net_w == 0);
                if !compatible {
                    let inst_label = inst.instance_name().unwrap_or(inst.symbol.as_str());
                    report.push(
                        ErcIssue {
                            severity: ErcSeverity::Warning,
                            rule: ErcRule::BusWidthMismatch,
                            message: format!(
                                "Bus width mismatch on `{inst_label}` pin `{}` (expects {expected}, net `{net_name}` has width {net_w})",
                                pin.name
                            ),
                            sheet: sheet_name.to_owned(),
                            hier_path: hier_path.to_vec(),
                            net: Some(net_name.clone()),
                            instance_index: Some(pin_ref.instance_index),
                            wire_index: None,
                            pin_index: Some(pin_ref.pin_index),
                            pos,
                        },
                        max_issues,
                    );
                }
            }
        }

        if output_driver_count >= 2 {
            let severity = if options.strict_drivers {
                ErcSeverity::Error
            } else {
                ErcSeverity::Warning
            };
            report.push(
                ErcIssue {
                    severity,
                    rule: ErcRule::MultipleOutputDrivers,
                    message: format!("Net `{net_name}` has {output_driver_count} output drivers"),
                    sheet: sheet_name.to_owned(),
                    hier_path: hier_path.to_vec(),
                    net: Some(net_name.clone()),
                    instance_index: first_output_pos.map(|t| t.0),
                    wire_index: None,
                    pin_index: first_output_pos.map(|t| t.1),
                    pos: first_output_pos
                        .map(|t| t.2)
                        .or_else(|| net_anchor_pos(schematic, resolver, net)),
                },
                max_issues,
            );
        }

        let is_bare_single_pin = !net.is_noconn
            && !net.is_port
            && !net.is_global
            && net.wire_indices.is_empty()
            && net.label_instances.is_empty()
            && net.device_pins.len() == 1;

        if is_bare_single_pin && let Some(pin_ref) = net.device_pins.first() {
            let inst_label = pin_ref.instance_name.as_deref().unwrap_or("<unnamed>");
            report.push(
                ErcIssue {
                    severity: ErcSeverity::Warning,
                    rule: ErcRule::UnconnectedPin,
                    message: format!("Unconnected pin `{}` on `{inst_label}`", pin_ref.pin_name),
                    sheet: sheet_name.to_owned(),
                    hier_path: hier_path.to_vec(),
                    net: Some(net_name.clone()),
                    instance_index: Some(pin_ref.instance_index),
                    wire_index: None,
                    pin_index: Some(pin_ref.pin_index),
                    pos: pin_world_pos(
                        schematic,
                        resolver,
                        pin_ref.instance_index,
                        pin_ref.pin_index,
                    ),
                },
                max_issues,
            );
            continue;
        }

        if input_pin_count >= 1
            && any_driver_count == 0
            && !net.is_global
            && !net.is_noconn
            && net_name != "0"
            && !members.all_driven(net_name)
        {
            report.push(
                ErcIssue {
                    severity: ErcSeverity::Warning,
                    rule: ErcRule::UndrivenInput,
                    message: format!("Input net `{net_name}` has no driver"),
                    sheet: sheet_name.to_owned(),
                    hier_path: hier_path.to_vec(),
                    net: Some(net_name.clone()),
                    instance_index: first_input_pos.map(|t| t.0),
                    wire_index: None,
                    pin_index: first_input_pos.map(|t| t.1),
                    pos: first_input_pos
                        .map(|t| t.2)
                        .or_else(|| net_anchor_pos(schematic, resolver, net)),
                },
                max_issues,
            );
        }

        if !net.is_noconn
            && !net.is_port
            && !net.is_global
            && net_name != "0"
            && net.device_pins.len() <= 1
            && !members.all_connected(net_name)
        {
            report.push(
                ErcIssue {
                    severity: ErcSeverity::Warning,
                    rule: ErcRule::FloatingNet,
                    message: if net.device_pins.is_empty() {
                        format!("Floating wire net `{net_name}` has no connected device pins")
                    } else {
                        format!("Floating net `{net_name}` connects to only 1 device pin")
                    },
                    sheet: sheet_name.to_owned(),
                    hier_path: hier_path.to_vec(),
                    net: Some(net_name.clone()),
                    instance_index: net.device_pins.first().map(|p| p.instance_index),
                    wire_index: net.wire_indices.first().copied(),
                    pin_index: net.device_pins.first().map(|p| p.pin_index),
                    pos: net_anchor_pos(schematic, resolver, net),
                },
                max_issues,
            );
        }
    }
}

fn check_off_grid(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    sheet_name: &str,
    hier_path: &[String],
    grid: f64,
    max_issues: usize,
    report: &mut ErcReport,
) {
    for (wi, wire) in schematic.wires.iter().enumerate() {
        if wire.props.get("erc_ignore").is_some_and(is_truthy) {
            continue;
        }
        for (end_name, pt) in [("start", wire.a), ("end", wire.b)] {
            if !is_on_grid(pt, grid) {
                report.push(
                    ErcIssue {
                        severity: ErcSeverity::Info,
                        rule: ErcRule::OffGridEndpoint,
                        message: format!(
                            "Wire #{wi} {end_name} ({:.2}, {:.2}) is off {grid}-unit grid",
                            pt.x, pt.y
                        ),
                        sheet: sheet_name.to_owned(),
                        hier_path: hier_path.to_vec(),
                        net: wire.label().map(str::to_owned),
                        instance_index: None,
                        wire_index: Some(wi),
                        pin_index: None,
                        pos: Some(pt),
                    },
                    max_issues,
                );
            }
        }
    }

    for (idx, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = resolve_inst_symbol(inst, resolver) else {
            continue;
        };
        let role = SymbolRole::classify(sym);
        if role == SymbolRole::Ignored {
            continue;
        }
        let tmpl = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        if is_spice_ignored(inst, sym, &tmpl) || is_erc_ignored(inst, sym, &tmpl) {
            continue;
        }
        for (pi, pin) in sym.pins.iter().enumerate() {
            if is_pin_erc_ignored(pin) {
                continue;
            }
            let pos = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
            if !is_on_grid(pos, grid) {
                let label = inst.instance_name().unwrap_or(inst.symbol.as_str());
                report.push(
                    ErcIssue {
                        severity: ErcSeverity::Info,
                        rule: ErcRule::OffGridEndpoint,
                        message: format!(
                            "Pin `{}` on `{label}` at ({:.2}, {:.2}) is off {grid}-unit grid",
                            pin.name, pos.x, pos.y
                        ),
                        sheet: sheet_name.to_owned(),
                        hier_path: hier_path.to_vec(),
                        net: None,
                        instance_index: Some(idx),
                        wire_index: None,
                        pin_index: Some(pi),
                        pos: Some(pos),
                    },
                    max_issues,
                );
            }
        }
    }
}
