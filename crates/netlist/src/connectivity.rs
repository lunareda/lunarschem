// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Spatial and named net connectivity extraction over [`ferroschem_core::Schematic`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use ferroschem_core::{
    Instance, PinDirection, Point, Properties, Schematic, Symbol, SymbolResolver,
    parse_template_props, resolve_instance_symbol, sim_pin_order, transform_symbol_point,
};

use crate::NetlistError;
use crate::bus::{ExpandedLabel, MAX_BUS_WIDTH, derive_bus_tap_label, expand_label};
use crate::geometry::{COORD_EPSILON, point_on_segment, points_coincident, wires_touch};
use crate::union_find::DisjointSet;

/// Upper bound on total wires + resolved symbol pins processed by [`extract_connectivity`].
pub const MAX_CONNECTIVITY_ENTITIES: usize = 100_000;

/// Maximum fixed-point passes for resolving chained `bus_tap` instances.
const MAX_BUS_TAP_PASSES: usize = 16;

/// Reference to a specific pin on a placed component [`Instance`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PinRef {
    pub instance_index: usize,
    pub instance_name: Option<String>,
    pub pin_index: usize,
    pub pin_name: String,
}

/// Electrical classification of a resolved [`Symbol`] during connectivity extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SymbolRole {
    Device,
    Label,
    BusTap,
    InputPort,
    OutputPort,
    InOutPort,
    NoConn,
    Ignored,
}

impl SymbolRole {
    /// Classify a [`Symbol`] from its `type=` property and pin count.
    #[must_use]
    pub fn classify(sym: &Symbol) -> Self {
        match sym.props.get("type").map(str::trim) {
            Some("label") => Self::Label,
            Some("bus_tap") => Self::BusTap,
            Some("ipin") => Self::InputPort,
            Some("opin") => Self::OutputPort,
            Some("iopin") => Self::InOutPort,
            Some("noconn") => Self::NoConn,
            Some(
                "title"
                | "launcher"
                | "netlist_commands"
                | "netlist_options"
                | "architecture"
                | "arch_declarations"
                | "attributes"
                | "package"
                | "port_attributes"
                | "use"
                | "logo"
                | "timescale"
                | "verilog_preprocessor"
                | "generic",
            ) => Self::Ignored,
            // Pinless subcircuits (e.g. test-runner sheets) and pinless `type=primitive` cells
            // (e.g. open_pdks stdcell `decap_*`/`fill_*` using `extra=` power pins) still emit
            // electrical netlist elements and/or descend into their backing `.sch`.
            Some("subcircuit" | "primitive") => Self::Device,
            // A part without pins but with a line to print is a part: `K1 L1 L2 0.9`.
            Some(_)
                if ["format", "lvs_format", "verilog_format", "vhdl_format"]
                    .iter()
                    .any(|key| sym.props.get(key).is_some()) =>
            {
                Self::Device
            }
            _ if sym.pins.is_empty() => Self::Ignored,
            _ => Self::Device,
        }
    }

    #[must_use]
    pub const fn is_port(self) -> bool {
        matches!(self, Self::InputPort | Self::OutputPort | Self::InOutPort)
    }

    #[must_use]
    pub const fn port_direction(self) -> Option<PinDirection> {
        match self {
            Self::InputPort => Some(PinDirection::In),
            Self::OutputPort => Some(PinDirection::Out),
            Self::InOutPort => Some(PinDirection::InOut),
            Self::Device | Self::Label | Self::BusTap | Self::NoConn | Self::Ignored => None,
        }
    }
}

/// Global net classification parsed from xschem's `global=` symbol/instance attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GlobalKind {
    Global,
    Ground,
}

/// Sheet interface port extracted from an `ipin`, `opin`, or `iopin` instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortInfo {
    pub name: String,
    pub direction: PinDirection,
    pub net: String,
    pub instance_index: usize,
}

/// A single extracted electrical net connecting wires, device pins, and labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Net {
    pub name: String,
    pub bus_width: usize,
    pub is_unnamed: bool,
    pub is_global: bool,
    pub global_kind: Option<GlobalKind>,
    pub is_port: bool,
    pub is_noconn: bool,
    pub wire_indices: Vec<usize>,
    pub device_pins: Vec<PinRef>,
    pub label_instances: Vec<usize>,
}

/// Non-fatal diagnostic emitted while extracting schematic connectivity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectivityDiagnostic {
    UnresolvedSymbol {
        instance_index: usize,
        instance_name: Option<String>,
        symbol: String,
    },
    NetShort {
        canonical_net: String,
        shorted_labels: Vec<String>,
    },
    NonFiniteGeometry {
        kind: String,
        index: usize,
    },
    InvalidBusLabel {
        net: String,
        message: String,
    },
    ScriptEvalError {
        instance_index: usize,
        instance_name: Option<String>,
        expr: String,
        message: String,
    },
}

/// Deterministic connectivity graph extracted from a [`Schematic`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectivityGraph {
    pub nets: BTreeMap<String, Net>,
    pub ports: Vec<PortInfo>,
    pub wire_to_net: BTreeMap<usize, String>,
    pub pin_to_net: BTreeMap<(usize, usize), String>,
    pub diagnostics: Vec<ConnectivityDiagnostic>,
}

impl ConnectivityGraph {
    /// Look up a [`Net`] by canonical net name.
    #[must_use]
    pub fn net(&self, name: &str) -> Option<&Net> {
        self.nets.get(name)
    }

    /// Look up the canonical net name assigned to `wire_index`.
    #[must_use]
    pub fn net_for_wire(&self, wire_index: usize) -> Option<&str> {
        self.wire_to_net.get(&wire_index).map(String::as_str)
    }

    /// Look up the canonical net name assigned to `(instance_index, pin_index)`.
    #[must_use]
    pub fn net_for_pin(&self, instance_index: usize, pin_index: usize) -> Option<&str> {
        self.pin_to_net
            .get(&(instance_index, pin_index))
            .map(String::as_str)
    }

    /// Return all canonical net names in deterministic sorted order.
    #[must_use]
    pub fn net_names(&self) -> Vec<&str> {
        self.nets.keys().map(String::as_str).collect()
    }

    /// Return `true` if any net short diagnostic was emitted.
    #[must_use]
    pub fn has_shorts(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diag| matches!(diag, ConnectivityDiagnostic::NetShort { .. }))
    }

    /// Expand a net name in this graph into its ordered scalar bus signals.
    pub fn expand_net(&self, name: &str) -> Result<ExpandedLabel, NetlistError> {
        expand_label(name)
    }
}

#[derive(Debug, Clone)]
struct BusTapLink {
    tap_pin_pos: usize,
    tap_node_id: usize,
    bus_node_id: usize,
    tap_lab: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LabelPriority {
    Port = 0,
    Global = 1,
    Label = 2,
    Wire = 3,
}

#[derive(Debug, Clone)]
struct WireNode {
    node_id: usize,
    wire_index: usize,
    a: Point,
    b: Point,
    min_x: f64,
    max_x: f64,
    explicit_label: Option<String>,
}

#[derive(Debug, Clone)]
struct PinNode {
    node_id: usize,
    instance_index: usize,
    instance_name: Option<String>,
    pin_index: usize,
    pin_name: String,
    world_pos: Point,
    role: SymbolRole,
    explicit_label: Option<String>,
    global_kind: Option<GlobalKind>,
}

#[derive(Debug, Clone, Copy)]
enum SweepKind {
    Wire(usize),
    Pin(usize),
}

#[derive(Debug, Clone, Copy)]
struct SweepItem {
    min_x: f64,
    max_x: f64,
    kind: SweepKind,
}

#[derive(Debug)]
struct ComponentGroup {
    wire_indices: Vec<usize>,
    device_pins: Vec<PinRef>,
    label_instances: Vec<usize>,
    explicit_labels: BTreeMap<String, LabelPriority>,
    global_kind: Option<GlobalKind>,
    is_port: bool,
    is_noconn: bool,
    order_key: (usize, usize, usize),
}

impl Default for ComponentGroup {
    fn default() -> Self {
        Self {
            wire_indices: Vec::new(),
            device_pins: Vec::new(),
            label_instances: Vec::new(),
            explicit_labels: BTreeMap::new(),
            global_kind: None,
            is_port: false,
            is_noconn: false,
            order_key: (usize::MAX, usize::MAX, usize::MAX),
        }
    }
}

/// Per-instance ignore/short override passed to [`extract_connectivity_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InstanceIgnoreMode {
    #[default]
    Emit,
    Skip,
    Short,
}

/// Options controlling wire/instance filtering during [`extract_connectivity_with_options`].
#[derive(Debug, Clone, Default)]
pub struct ConnectivityOptions<'a> {
    pub lvs_ignore: bool,
    pub respect_spice_ignore: bool,
    pub instance_overrides: Option<&'a [InstanceIgnoreMode]>,
}

/// Extract the spatial and named [`ConnectivityGraph`] from `schematic`, resolving
/// external symbols via `resolver`.
///
/// Follows xschem's connectivity semantics:
/// - Touching wire endpoints and T-junctions connect; interior `X`-crossings do not.
/// - Transformed symbol pins connect to touching wire segments (including mid-wire)
///   and to coincident pins by abutment.
/// - Explicit `lab=` properties on `label`/`ipin`/`opin`/`iopin` instances and wires
///   merge across disconnected islands, while cached `#netN` wire labels are ignored, and so is
///   every wire label in a file written by xschem ([`Schematic::wire_net_label`]).
/// - Conflicting explicit labels on one net emit [`ConnectivityDiagnostic::NetShort`].
pub fn extract_connectivity(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
) -> Result<ConnectivityGraph, NetlistError> {
    extract_connectivity_with_options(schematic, resolver, &ConnectivityOptions::default())
}

/// Extract the spatial and named [`ConnectivityGraph`] from `schematic` while honoring
/// `lvs_ignore`, `spice_ignore`, `type=short`, and optional pre-evaluated instance overrides.
pub fn extract_connectivity_with_options(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
    options: &ConnectivityOptions<'_>,
) -> Result<ConnectivityGraph, NetlistError> {
    if schematic.wires.len() > MAX_CONNECTIVITY_ENTITIES {
        return Err(NetlistError::LimitExceeded {
            limit: MAX_CONNECTIVITY_ENTITIES,
            actual: schematic.wires.len(),
        });
    }

    let mut dsu = DisjointSet::new(0);
    let mut diagnostics = Vec::new();
    let mut wires = Vec::with_capacity(schematic.wires.len());
    let mut pins = Vec::new();
    let mut port_stubs: Vec<(usize, PinDirection, Option<String>, usize)> = Vec::new();
    let mut bus_taps: Vec<BusTapLink> = Vec::new();

    for (wire_index, wire) in schematic.wires.iter().enumerate() {
        if wire_is_ignored(wire, options) {
            continue;
        }
        if !wire.a.is_finite() || !wire.b.is_finite() {
            diagnostics.push(ConnectivityDiagnostic::NonFiniteGeometry {
                kind: "wire".to_owned(),
                index: wire_index,
            });
            continue;
        }
        let node_id = dsu.push();
        wires.push(WireNode {
            node_id,
            wire_index,
            a: wire.a,
            b: wire.b,
            min_x: wire.a.x.min(wire.b.x),
            max_x: wire.a.x.max(wire.b.x),
            explicit_label: clean_explicit_label(schematic.wire_net_label(wire)),
        });
    }

    for (instance_index, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = resolve_instance_symbol(inst, resolver) else {
            diagnostics.push(ConnectivityDiagnostic::UnresolvedSymbol {
                instance_index,
                instance_name: inst.instance_name().map(str::to_owned),
                symbol: inst.symbol.clone(),
            });
            continue;
        };

        let role = SymbolRole::classify(sym);
        if role == SymbolRole::Ignored {
            continue;
        }
        let template_props = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();

        let ignore_mode = options
            .instance_overrides
            .and_then(|overrides| overrides.get(instance_index).copied())
            .unwrap_or_else(|| static_instance_ignore_mode(inst, sym, &template_props, options));
        if ignore_mode == InstanceIgnoreMode::Skip {
            continue;
        }

        if !inst.pos.is_finite() {
            diagnostics.push(ConnectivityDiagnostic::NonFiniteGeometry {
                kind: "instance".to_owned(),
                index: instance_index,
            });
            continue;
        }

        let explicit_label = if role == SymbolRole::Label || role.is_port() {
            resolve_label(inst, sym, &template_props)
        } else {
            None
        };
        let tap_label = if role == SymbolRole::BusTap {
            resolve_label(inst, sym, &template_props)
        } else {
            None
        };
        let global_kind = if role == SymbolRole::Label {
            resolve_global_kind(inst, sym, &template_props)
        } else {
            None
        };

        let inst_name = inst
            .instance_name()
            .or_else(|| template_props.get("name"))
            .map(str::to_owned);

        let mut bus_tap_slot: Option<(usize, usize)> = None;
        let mut bus_bus_node: Option<usize> = None;
        let is_short = ignore_mode == InstanceIgnoreMode::Short
            || sym.props.get("type").map(str::trim) == Some("short");
        let mut first_short_node: Option<usize> = None;
        let mut seen_pin_names: BTreeMap<&str, usize> = BTreeMap::new();

        for (pin_index, pin) in sym.pins.iter().enumerate() {
            let world_pos = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
            if !world_pos.is_finite() {
                diagnostics.push(ConnectivityDiagnostic::NonFiniteGeometry {
                    kind: "pin".to_owned(),
                    index: instance_index,
                });
                continue;
            }
            if dsu.len() >= MAX_CONNECTIVITY_ENTITIES {
                return Err(NetlistError::LimitExceeded {
                    limit: MAX_CONNECTIVITY_ENTITIES,
                    actual: dsu.len() + 1,
                });
            }

            let node_id = dsu.push();
            if is_short {
                if let Some(root_node) = first_short_node {
                    dsu.union(root_node, node_id);
                } else {
                    first_short_node = Some(node_id);
                }
            } else if role == SymbolRole::Device && !pin.name.is_empty() {
                // Mirror xschem's `find_pass_through_symbols`: device pins sharing the
                // same pin name (e.g. `type=show_label` with two `P` pins) are shorted.
                if let Some(&first_same_pin) = seen_pin_names.get(pin.name.as_str()) {
                    dsu.union(first_same_pin, node_id);
                } else {
                    seen_pin_names.insert(pin.name.as_str(), node_id);
                }
            }
            if let Some(direction) = role.port_direction()
                && pin_index == 0
            {
                port_stubs.push((instance_index, direction, explicit_label.clone(), node_id));
            }
            let pin_vec_idx = pins.len();
            if role == SymbolRole::BusTap {
                if pin.name == "tap" || (pin_index == 0 && bus_tap_slot.is_none()) {
                    bus_tap_slot = Some((pin_vec_idx, node_id));
                } else if pin.name == "bus" || (pin_index == 1 && bus_bus_node.is_none()) {
                    bus_bus_node = Some(node_id);
                }
            }
            pins.push(PinNode {
                node_id,
                instance_index,
                instance_name: inst_name.clone(),
                pin_index,
                pin_name: pin.name.clone(),
                world_pos,
                role,
                explicit_label: explicit_label.clone(),
                global_kind,
            });
        }

        if role == SymbolRole::BusTap
            && let (Some((tap_pin_pos, tap_node_id)), Some(bus_node_id), Some(tap_lab)) =
                (bus_tap_slot, bus_bus_node, tap_label)
        {
            bus_taps.push(BusTapLink {
                tap_pin_pos,
                tap_node_id,
                bus_node_id,
                tap_lab,
            });
        }
    }

    union_spatial_touches(&wires, &pins, &mut dsu);
    union_virtual_labels(&wires, &pins, &mut dsu);
    resolve_bus_taps(&wires, &mut pins, &bus_taps, &mut dsu);

    let mut groups: BTreeMap<usize, ComponentGroup> = BTreeMap::new();
    for wire in &wires {
        let Some(root) = dsu.find(wire.node_id) else {
            continue;
        };
        let group = groups.entry(root).or_default();
        group.wire_indices.push(wire.wire_index);
        let candidate_key = (0, wire.wire_index, 0);
        if candidate_key < group.order_key {
            group.order_key = candidate_key;
        }
        if let Some(label) = &wire.explicit_label {
            record_label(group, label, LabelPriority::Wire);
        }
    }

    for pin in &pins {
        let Some(root) = dsu.find(pin.node_id) else {
            continue;
        };
        let group = groups.entry(root).or_default();
        let candidate_key = (1, pin.instance_index, pin.pin_index);
        if candidate_key < group.order_key {
            group.order_key = candidate_key;
        }
        if let Some(gk) = pin.global_kind {
            group.global_kind = merge_global_kind(group.global_kind, gk);
        }
        match pin.role {
            SymbolRole::Device => group.device_pins.push(PinRef {
                instance_index: pin.instance_index,
                instance_name: pin.instance_name.clone(),
                pin_index: pin.pin_index,
                pin_name: pin.pin_name.clone(),
            }),
            SymbolRole::Label | SymbolRole::BusTap => {
                group.label_instances.push(pin.instance_index);
                if let Some(label) = &pin.explicit_label {
                    let prio = if pin.global_kind.is_some() {
                        LabelPriority::Global
                    } else {
                        LabelPriority::Label
                    };
                    record_label(group, label, prio);
                }
            }
            SymbolRole::InputPort | SymbolRole::OutputPort | SymbolRole::InOutPort => {
                group.is_port = true;
                group.label_instances.push(pin.instance_index);
                if let Some(label) = &pin.explicit_label {
                    record_label(group, label, LabelPriority::Port);
                }
            }
            SymbolRole::NoConn => {
                group.is_noconn = true;
                group.label_instances.push(pin.instance_index);
            }
            SymbolRole::Ignored => {}
        }
    }

    let mut claimed_names = BTreeSet::new();
    let mut claimed_bases = BTreeSet::new();
    let mut named_entries: Vec<(usize, String, bool)> = Vec::new();
    let mut unnamed_roots: Vec<(usize, (usize, usize, usize))> = Vec::new();

    for (&root, group) in &groups {
        if group.explicit_labels.is_empty() {
            unnamed_roots.push((root, group.order_key));
            continue;
        }
        let mut ranked: Vec<(LabelPriority, &str)> = group
            .explicit_labels
            .iter()
            .map(|(name, &prio)| (prio, name.as_str()))
            .collect();
        ranked.sort();
        let Some((_, canonical)) = ranked.first().copied() else {
            continue;
        };
        let canonical = canonical.to_owned();
        if ranked.len() > 1 {
            let shorted_labels = ranked.iter().map(|(_, name)| (*name).to_owned()).collect();
            diagnostics.push(ConnectivityDiagnostic::NetShort {
                canonical_net: canonical.clone(),
                shorted_labels,
            });
        }
        record_claimed_net_name(&canonical, &mut claimed_names, &mut claimed_bases);
        named_entries.push((root, canonical, false));
    }

    unnamed_roots.sort_by_key(|&(_, order_key)| order_key);
    let mut next_unnamed = 1usize;
    for (root, _) in unnamed_roots {
        let inferred_width = groups
            .get(&root)
            .map_or(1, infer_unnamed_bus_width)
            .clamp(1, MAX_BUS_WIDTH);
        loop {
            let base = format!("net{next_unnamed}");
            let candidate = if inferred_width > 1 {
                format!("{base}[{}:0]", inferred_width - 1)
            } else {
                base.clone()
            };
            next_unnamed += 1;
            if !claimed_names.contains(&candidate) && !claimed_bases.contains(&base) {
                claimed_names.insert(candidate.clone());
                claimed_bases.insert(base);
                named_entries.push((root, candidate, true));
                break;
            }
        }
    }

    let mut root_to_name: BTreeMap<usize, String> = BTreeMap::new();
    let mut nets = BTreeMap::new();
    for (root, name, is_unnamed) in named_entries {
        let Some(mut group) = groups.remove(&root) else {
            continue;
        };
        group.wire_indices.sort_unstable();
        group.wire_indices.dedup();
        group.device_pins.sort();
        group.device_pins.dedup();
        group.label_instances.sort_unstable();
        group.label_instances.dedup();

        let bus_width = if is_unnamed {
            expand_label(&name)
                .map(|expanded| expanded.width().max(1))
                .unwrap_or(1)
        } else {
            match expand_label(&name) {
                Ok(expanded) => expanded.width().max(1),
                Err(err) => {
                    diagnostics.push(ConnectivityDiagnostic::InvalidBusLabel {
                        net: name.clone(),
                        message: err.to_string(),
                    });
                    1
                }
            }
        };

        let net = Net {
            name: name.clone(),
            bus_width,
            is_unnamed,
            is_global: group.global_kind.is_some(),
            global_kind: group.global_kind,
            is_port: group.is_port,
            is_noconn: group.is_noconn,
            wire_indices: group.wire_indices,
            device_pins: group.device_pins,
            label_instances: group.label_instances,
        };
        root_to_name.insert(root, name.clone());
        nets.insert(name, net);
    }

    let mut wire_to_net = BTreeMap::new();
    for wire in &wires {
        if let Some(root) = dsu.find(wire.node_id)
            && let Some(net_name) = root_to_name.get(&root)
        {
            wire_to_net.insert(wire.wire_index, net_name.clone());
        }
    }

    let mut pin_to_net = BTreeMap::new();
    for pin in &pins {
        if let Some(root) = dsu.find(pin.node_id)
            && let Some(net_name) = root_to_name.get(&root)
        {
            pin_to_net.insert((pin.instance_index, pin.pin_index), net_name.clone());
        }
    }

    let mut ports = Vec::with_capacity(port_stubs.len());
    for (instance_index, direction, explicit_label, node_id) in port_stubs {
        let Some(root) = dsu.find(node_id) else {
            continue;
        };
        let Some(net_name) = root_to_name.get(&root) else {
            continue;
        };
        let port_name = explicit_label.unwrap_or_else(|| net_name.clone());
        ports.push(PortInfo {
            name: port_name,
            direction,
            net: net_name.clone(),
            instance_index,
        });
    }

    let order = sim_pin_order(ports.iter().filter_map(|port| {
        schematic
            .instances
            .get(port.instance_index)
            .map(|inst| &inst.props)
    }));
    let ports = order
        .iter()
        .filter_map(|i| ports.get(*i).cloned())
        .collect();

    Ok(ConnectivityGraph {
        nets,
        ports,
        wire_to_net,
        pin_to_net,
        diagnostics,
    })
}

fn union_spatial_touches(wires: &[WireNode], pins: &[PinNode], dsu: &mut DisjointSet) {
    let mut items = Vec::with_capacity(wires.len() + pins.len());
    for (idx, wire) in wires.iter().enumerate() {
        items.push(SweepItem {
            min_x: wire.min_x,
            max_x: wire.max_x,
            kind: SweepKind::Wire(idx),
        });
    }
    for (idx, pin) in pins.iter().enumerate() {
        items.push(SweepItem {
            min_x: pin.world_pos.x,
            max_x: pin.world_pos.x,
            kind: SweepKind::Pin(idx),
        });
    }
    items.sort_by(|a, b| a.min_x.total_cmp(&b.min_x));

    for i in 0..items.len() {
        let Some(&lhs) = items.get(i) else {
            continue;
        };
        let limit_x = lhs.max_x + COORD_EPSILON;
        for rhs in items.iter().skip(i + 1) {
            if rhs.min_x > limit_x {
                break;
            }
            match (lhs.kind, rhs.kind) {
                (SweepKind::Wire(wi), SweepKind::Wire(wj)) => {
                    if let (Some(wa), Some(wb)) = (wires.get(wi), wires.get(wj))
                        && wires_touch(wa.a, wa.b, wb.a, wb.b, COORD_EPSILON)
                    {
                        dsu.union(wa.node_id, wb.node_id);
                    }
                }
                (SweepKind::Wire(wi), SweepKind::Pin(pi))
                | (SweepKind::Pin(pi), SweepKind::Wire(wi)) => {
                    if let (Some(w), Some(p)) = (wires.get(wi), pins.get(pi))
                        && point_on_segment(w.a, w.b, p.world_pos, COORD_EPSILON)
                    {
                        dsu.union(w.node_id, p.node_id);
                    }
                }
                (SweepKind::Pin(pi), SweepKind::Pin(pj)) => {
                    if let (Some(pa), Some(pb)) = (pins.get(pi), pins.get(pj))
                        && points_coincident(pa.world_pos, pb.world_pos, COORD_EPSILON)
                    {
                        dsu.union(pa.node_id, pb.node_id);
                    }
                }
            }
        }
    }
}

fn union_virtual_labels(wires: &[WireNode], pins: &[PinNode], dsu: &mut DisjointSet) {
    let mut first_by_label: BTreeMap<&str, usize> = BTreeMap::new();
    for wire in wires {
        if let Some(label) = wire.explicit_label.as_deref() {
            if let Some(&first) = first_by_label.get(label) {
                dsu.union(first, wire.node_id);
            } else {
                first_by_label.insert(label, wire.node_id);
            }
        }
    }
    for pin in pins {
        if let Some(label) = pin.explicit_label.as_deref() {
            if let Some(&first) = first_by_label.get(label) {
                dsu.union(first, pin.node_id);
            } else {
                first_by_label.insert(label, pin.node_id);
            }
        }
    }
}

fn record_claimed_net_name(
    name: &str,
    claimed_names: &mut BTreeSet<String>,
    claimed_bases: &mut BTreeSet<String>,
) {
    claimed_names.insert(name.to_owned());
    let base = name.split('[').next().unwrap_or(name).trim();
    if !base.is_empty() {
        claimed_bases.insert(base.to_owned());
    }
}

/// The smallest width among the pins on an unnamed net, as in xschem: a single pin on the
/// net of `R[14:0]` joins all fifteen ends.
fn infer_unnamed_bus_width(group: &ComponentGroup) -> usize {
    group
        .device_pins
        .iter()
        .map(|pin_ref| {
            let width = |text: &str| expand_label(text).map_or(1, |e| e.items.len().max(1));
            let inst_width = pin_ref.instance_name.as_deref().map_or(1, width);
            inst_width
                .saturating_mul(width(&pin_ref.pin_name))
                .min(MAX_BUS_WIDTH)
        })
        .min()
        .unwrap_or(1)
}

fn pin_label_priority(pin: &PinNode) -> LabelPriority {
    if pin.role.is_port() {
        LabelPriority::Port
    } else if pin.global_kind.is_some() {
        LabelPriority::Global
    } else {
        LabelPriority::Label
    }
}

fn resolve_bus_taps(
    wires: &[WireNode],
    pins: &mut [PinNode],
    bus_taps: &[BusTapLink],
    dsu: &mut DisjointSet,
) {
    if bus_taps.is_empty() {
        return;
    }

    let mut first_by_label: BTreeMap<String, usize> = BTreeMap::new();
    for wire in wires {
        if let Some(label) = wire.explicit_label.as_ref() {
            first_by_label.entry(label.clone()).or_insert(wire.node_id);
        }
    }
    for pin in pins.iter() {
        if let Some(label) = pin.explicit_label.as_ref() {
            first_by_label.entry(label.clone()).or_insert(pin.node_id);
        }
    }

    for _ in 0..MAX_BUS_TAP_PASSES {
        let mut best_by_root: BTreeMap<usize, (LabelPriority, String)> = BTreeMap::new();
        for wire in wires {
            if let Some(label) = wire.explicit_label.as_ref()
                && let Some(root) = dsu.find(wire.node_id)
            {
                update_best_root_label(&mut best_by_root, root, LabelPriority::Wire, label);
            }
        }
        for pin in pins.iter() {
            if let Some(label) = pin.explicit_label.as_ref()
                && let Some(root) = dsu.find(pin.node_id)
            {
                update_best_root_label(&mut best_by_root, root, pin_label_priority(pin), label);
            }
        }

        let mut derived_updates: Vec<(usize, usize, String)> = Vec::new();
        for tap in bus_taps {
            let Some(bus_root) = dsu.find(tap.bus_node_id) else {
                continue;
            };
            let Some((_, bus_label)) = best_by_root.get(&bus_root) else {
                continue;
            };
            let Some(derived) = derive_bus_tap_label(bus_label, &tap.tap_lab) else {
                continue;
            };
            let already_same = pins
                .get(tap.tap_pin_pos)
                .and_then(|p| p.explicit_label.as_deref())
                == Some(derived.as_str());
            if !already_same {
                derived_updates.push((tap.tap_pin_pos, tap.tap_node_id, derived));
            }
        }

        if derived_updates.is_empty() {
            break;
        }

        for (tap_pin_pos, tap_node_id, derived) in derived_updates {
            if let Some(pin) = pins.get_mut(tap_pin_pos) {
                pin.explicit_label = Some(derived.clone());
            }
            if let Some(&first_node) = first_by_label.get(&derived) {
                dsu.union(first_node, tap_node_id);
            } else {
                first_by_label.insert(derived, tap_node_id);
            }
        }
    }
}

fn update_best_root_label(
    best_by_root: &mut BTreeMap<usize, (LabelPriority, String)>,
    root: usize,
    prio: LabelPriority,
    label: &str,
) {
    match best_by_root.get_mut(&root) {
        Some((best_prio, best_name))
            if *best_prio < prio || (*best_prio == prio && best_name.as_str() <= label) => {}
        Some(slot) => *slot = (prio, label.to_owned()),
        None => {
            best_by_root.insert(root, (prio, label.to_owned()));
        }
    }
}

fn record_label(group: &mut ComponentGroup, label: &str, prio: LabelPriority) {
    match group.explicit_labels.get_mut(label) {
        Some(existing) if *existing <= prio => {}
        Some(existing) => *existing = prio,
        None => {
            group.explicit_labels.insert(label.to_owned(), prio);
        }
    }
}

fn merge_global_kind(existing: Option<GlobalKind>, next: GlobalKind) -> Option<GlobalKind> {
    match (existing, next) {
        (Some(GlobalKind::Ground), _) | (_, GlobalKind::Ground) => Some(GlobalKind::Ground),
        _ => Some(GlobalKind::Global),
    }
}

fn clean_explicit_label(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    Some(trimmed.to_owned())
}

fn resolve_label(inst: &Instance, sym: &Symbol, template_props: &Properties) -> Option<String> {
    clean_explicit_label(
        inst.props
            .get("lab")
            .or_else(|| template_props.get("lab"))
            .or_else(|| sym.props.get("lab")),
    )
}

fn is_truthy_flag(raw: &str) -> bool {
    let t = raw.trim();
    t.eq_ignore_ascii_case("true") || t == "1"
}

fn wire_is_ignored(wire: &ferroschem_core::Wire, options: &ConnectivityOptions<'_>) -> bool {
    let left_out = |raw: &str| parse_ignore_mode(raw) == InstanceIgnoreMode::Skip;
    if options.respect_spice_ignore && wire.props.get("spice_ignore").is_some_and(left_out) {
        return true;
    }
    if options.lvs_ignore && wire.props.get("lvs_ignore").is_some_and(left_out) {
        return true;
    }
    false
}

/// The value of a `*_ignore` property: `short` joins the pins, `true` and `open` leave the part out.
pub(crate) fn parse_ignore_mode(raw: &str) -> InstanceIgnoreMode {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("short") {
        InstanceIgnoreMode::Short
    } else if is_truthy_flag(t) || t.eq_ignore_ascii_case("open") {
        InstanceIgnoreMode::Skip
    } else {
        InstanceIgnoreMode::Emit
    }
}

fn static_instance_ignore_mode(
    inst: &Instance,
    sym: &Symbol,
    template_props: &Properties,
    options: &ConnectivityOptions<'_>,
) -> InstanceIgnoreMode {
    if options.respect_spice_ignore
        && let Some(raw) = inst
            .props
            .get("spice_ignore")
            .or_else(|| template_props.get("spice_ignore"))
            .or_else(|| sym.props.get("spice_ignore"))
    {
        let mode = parse_ignore_mode(raw);
        if mode != InstanceIgnoreMode::Emit {
            return mode;
        }
    }
    if options.lvs_ignore
        && let Some(raw) = inst
            .props
            .get("lvs_ignore")
            .or_else(|| template_props.get("lvs_ignore"))
            .or_else(|| sym.props.get("lvs_ignore"))
    {
        let mode = parse_ignore_mode(raw);
        if mode != InstanceIgnoreMode::Emit {
            return mode;
        }
    }
    InstanceIgnoreMode::Emit
}

fn resolve_global_kind(
    inst: &Instance,
    sym: &Symbol,
    template_props: &Properties,
) -> Option<GlobalKind> {
    let raw = inst
        .props
        .get("global")
        .or_else(|| template_props.get("global"))
        .or_else(|| sym.props.get("global"))?
        .trim();
    if raw.eq_ignore_ascii_case("ground") {
        Some(GlobalKind::Ground)
    } else if raw.eq_ignore_ascii_case("true") || raw == "1" {
        Some(GlobalKind::Global)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{MemoryLibrary, Pin, Rotation, Wire};

    use super::*;

    fn make_pin_symbol(
        sym_type: &str,
        dir: PinDirection,
        global: Option<&str>,
        default_lab: Option<&str>,
    ) -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set("type", sym_type);
        if let Some(g) = global {
            sym.props.set("global", g);
        }
        if let Some(lab) = default_lab {
            sym.props.set("template", format!("name=l1 lab={lab}"));
        }
        sym.pins.push(Pin::new("p", dir, Point::new(0.0, 0.0)));
        sym
    }

    fn make_resistor_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set("type", "resistor");
        sym.props.set("template", "name=R1 value=1k");
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
        sym.pins
            .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
        sym
    }

    fn make_inst(
        symbol: &str,
        pos: Point,
        rot: Rotation,
        flip: bool,
        pairs: &[(&str, &str)],
    ) -> Instance {
        let mut props = Properties::new();
        for &(k, v) in pairs {
            props.set(k, v);
        }
        Instance {
            symbol: symbol.to_owned(),
            pos,
            rot,
            flip,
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
    fn t_junction_merges_while_x_crossing_stays_isolated() -> Result<(), NetlistError> {
        let mut sch = Schematic::default();
        // Horizontal wire 0 + vertical T-junction wire 1 touching at (50, 0)
        sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            None,
        ));
        sch.wires.push(make_wire(
            Point::new(50.0, 0.0),
            Point::new(50.0, 40.0),
            None,
        ));
        // Crossing wire 2 passes through (50, 20) intersecting wire 1's interior (X-crossing)
        sch.wires.push(make_wire(
            Point::new(20.0, 20.0),
            Point::new(80.0, 20.0),
            None,
        ));

        let graph = extract_connectivity(&sch, &MemoryLibrary::new())?;
        assert_eq!(graph.nets.len(), 2);
        assert_eq!(graph.net_for_wire(0), Some("net1"));
        assert_eq!(graph.net_for_wire(1), Some("net1"));
        assert_eq!(graph.net_for_wire(2), Some("net2"));
        assert!(!graph.has_shorts());
        Ok(())
    }

    #[test]
    fn rotated_pins_midwire_labels_globals_ports_and_abutment_connect_accurately()
    -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("devices/res.sym", make_resistor_symbol());
        lib.insert_symbol(
            "devices/ipin.sym",
            make_pin_symbol("ipin", PinDirection::Out, None, None),
        );
        lib.insert_symbol(
            "devices/opin.sym",
            make_pin_symbol("opin", PinDirection::In, None, None),
        );
        lib.insert_symbol(
            "devices/lab_pin.sym",
            make_pin_symbol("label", PinDirection::In, None, None),
        );
        lib.insert_symbol(
            "devices/gnd.sym",
            make_pin_symbol("label", PinDirection::InOut, Some("ground"), Some("0")),
        );

        let mut sch = Schematic::default();
        // Wire 0: (0,0) -> (100,0), cached #net9 must be ignored; mid-wire lab_pin names it IN
        sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            Some("#net9"),
        ));
        // Wire 1: disconnected wire on right side from (160,0) -> (200,0)
        sch.wires.push(make_wire(
            Point::new(160.0, 0.0),
            Point::new(200.0, 0.0),
            None,
        ));
        // Wire 2: disconnected island carrying virtual label IN
        sch.wires.push(make_wire(
            Point::new(300.0, 300.0),
            Point::new(340.0, 300.0),
            None,
        ));

        // R1 rotated 90 deg at (130, 0): P(0,-30)->(160,0) [wait: 90 deg maps (0,-30) to (30,0) -> (160,0)],
        // M(0,30)->(100,0).
        sch.instances.push(make_inst(
            "res.sym",
            Point::new(130.0, 0.0),
            Rotation::Deg90,
            false,
            &[("name", "R1")],
        ));
        // R2 at (200, -30) unrotated: M(0,30)->(200,0) touches Wire 1; P(0,-30)->(200,-60) abuts R3 directly!
        sch.instances.push(make_inst(
            "res.sym",
            Point::new(200.0, -30.0),
            Rotation::Deg0,
            false,
            &[("name", "R2")],
        ));
        // R3 flipped at (200, -90) rot 0: M(0,30)->(200,-60) abuts R2.P; P(0,-30)->(200,-120) touches gnd.
        sch.instances.push(make_inst(
            "res.sym",
            Point::new(200.0, -90.0),
            Rotation::Deg0,
            true,
            &[("name", "R3")],
        ));
        // Mid-wire lab_pin at (40, 0) naming Wire 0 "IN"
        sch.instances.push(make_inst(
            "lab_pin.sym",
            Point::new(40.0, 0.0),
            Rotation::Deg0,
            false,
            &[("name", "l1"), ("lab", "IN")],
        ));
        // Virtual ipin at (300, 300) also labeled "IN" -> merges Wire 2 with Wire 0
        sch.instances.push(make_inst(
            "ipin.sym",
            Point::new(300.0, 300.0),
            Rotation::Deg0,
            false,
            &[("name", "p1"), ("lab", "IN")],
        ));
        // Output port at (160, 0) labeled "OUT"
        sch.instances.push(make_inst(
            "opin.sym",
            Point::new(160.0, 0.0),
            Rotation::Deg0,
            false,
            &[("name", "p2"), ("lab", "OUT")],
        ));
        // Ground symbol at (200, -120) using template default lab=0 and global=ground
        sch.instances.push(make_inst(
            "gnd.sym",
            Point::new(200.0, -120.0),
            Rotation::Deg0,
            false,
            &[("name", "g1")],
        ));

        let graph = extract_connectivity(&sch, &lib)?;
        assert!(graph.diagnostics.is_empty());

        assert_eq!(graph.net_for_wire(0), Some("IN"));
        assert_eq!(graph.net_for_wire(2), Some("IN"));
        assert_eq!(graph.net_for_wire(1), Some("OUT"));
        assert_eq!(graph.net_for_pin(0, 1), Some("IN")); // R1.M
        assert_eq!(graph.net_for_pin(0, 0), Some("OUT")); // R1.P
        assert_eq!(graph.net_for_pin(1, 1), Some("OUT")); // R2.M
        assert_eq!(graph.net_for_pin(1, 0), Some("net1")); // R2.P <-> R3.M abutment
        assert_eq!(graph.net_for_pin(2, 1), Some("net1"));
        assert_eq!(graph.net_for_pin(2, 0), Some("0")); // R3.P <-> gnd

        let gnd_net = graph
            .net("0")
            .ok_or_else(|| NetlistError::Unsupported("missing 0".into()))?;
        assert!(gnd_net.is_global);
        assert_eq!(gnd_net.global_kind, Some(GlobalKind::Ground));

        assert_eq!(
            graph.ports,
            vec![
                PortInfo {
                    name: "IN".to_owned(),
                    direction: PinDirection::In,
                    net: "IN".to_owned(),
                    instance_index: 4,
                },
                PortInfo {
                    name: "OUT".to_owned(),
                    direction: PinDirection::Out,
                    net: "OUT".to_owned(),
                    instance_index: 5,
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn detects_net_shorts_unresolved_symbols_noconn_and_skips_claimed_auto_names()
    -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol(
            "devices/vdd.sym",
            make_pin_symbol("label", PinDirection::InOut, Some("true"), Some("VDD")),
        );
        lib.insert_symbol(
            "devices/gnd.sym",
            make_pin_symbol("label", PinDirection::InOut, Some("ground"), Some("0")),
        );
        lib.insert_symbol(
            "devices/ipin.sym",
            make_pin_symbol("ipin", PinDirection::Out, None, None),
        );
        lib.insert_symbol(
            "devices/noconn.sym",
            make_pin_symbol("noconn", PinDirection::InOut, None, None),
        );

        let mut sch = Schematic::default();
        // Wire 0 explicitly named "net1" so unnamed Wire 1 must skip to "net2".
        sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            Some("net1"),
        ));
        // Wire 1 unnamed with noconn attached
        sch.wires.push(make_wire(
            Point::new(0.0, 40.0),
            Point::new(40.0, 40.0),
            None,
        ));
        // Wire 2 shorted between ipin(VIN) and gnd(0) and vdd(VDD)
        sch.wires.push(make_wire(
            Point::new(0.0, 80.0),
            Point::new(40.0, 80.0),
            None,
        ));
        // Wire 3 non-finite
        sch.wires.push(make_wire(
            Point::new(f64::NAN, 0.0),
            Point::new(10.0, 0.0),
            None,
        ));

        sch.instances.push(make_inst(
            "noconn.sym",
            Point::new(40.0, 40.0),
            Rotation::Deg0,
            false,
            &[("name", "nc1")],
        ));
        sch.instances.push(make_inst(
            "ipin.sym",
            Point::new(0.0, 80.0),
            Rotation::Deg0,
            false,
            &[("name", "p1"), ("lab", "VIN")],
        ));
        sch.instances.push(make_inst(
            "gnd.sym",
            Point::new(20.0, 80.0),
            Rotation::Deg0,
            false,
            &[("name", "g1")],
        ));
        sch.instances.push(make_inst(
            "vdd.sym",
            Point::new(40.0, 80.0),
            Rotation::Deg0,
            false,
            &[("name", "v1")],
        ));
        sch.instances.push(make_inst(
            "missing.sym",
            Point::new(0.0, 0.0),
            Rotation::Deg0,
            false,
            &[("name", "U1")],
        ));

        let graph = extract_connectivity(&sch, &lib)?;
        assert_eq!(graph.net_for_wire(0), Some("net1"));
        assert_eq!(graph.net_for_wire(1), Some("net2"));
        assert_eq!(graph.net_for_wire(2), Some("VIN"));
        assert!(
            graph
                .net("net2")
                .is_some_and(|n| n.is_unnamed && n.is_noconn)
        );
        assert!(graph.has_shorts());

        assert!(
            graph
                .diagnostics
                .contains(&ConnectivityDiagnostic::NonFiniteGeometry {
                    kind: "wire".to_owned(),
                    index: 3,
                })
        );
        assert!(
            graph
                .diagnostics
                .contains(&ConnectivityDiagnostic::UnresolvedSymbol {
                    instance_index: 4,
                    instance_name: Some("U1".to_owned()),
                    symbol: "missing.sym".to_owned(),
                })
        );
        assert!(
            graph
                .diagnostics
                .contains(&ConnectivityDiagnostic::NetShort {
                    canonical_net: "VIN".to_owned(),
                    shorted_labels: vec!["VIN".to_owned(), "0".to_owned(), "VDD".to_owned()],
                })
        );
        Ok(())
    }

    fn make_bus_tap_symbol() -> Symbol {
        let mut sym = Symbol::default();
        sym.props.set("type", "bus_tap");
        sym.props.set("template", "name=l1 lab=[0]");
        sym.pins.push(Pin::new(
            "tap",
            PinDirection::InOut,
            Point::new(10.0, -10.0),
        ));
        sym.pins
            .push(Pin::new("bus", PinDirection::InOut, Point::new(0.0, 0.0)));
        sym
    }

    #[test]
    fn resolves_bus_taps_bus_widths_and_invalid_bus_diagnostics() -> Result<(), NetlistError> {
        use crate::map_pin_bus_to_instances;

        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("devices/bus_tap.sym", make_bus_tap_symbol());
        lib.insert_symbol("devices/res.sym", make_resistor_symbol());
        lib.insert_symbol(
            "devices/lab_pin.sym",
            make_pin_symbol("label", PinDirection::In, None, None),
        );
        lib.insert_symbol(
            "devices/gnd.sym",
            make_pin_symbol("label", PinDirection::InOut, Some("ground"), Some("0")),
        );

        let mut sch = Schematic::default();
        // Bus 0: DATA[15:0] from (0,0) to (200,0)
        sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(200.0, 0.0),
            Some("DATA[15:0]"),
        ));
        // Unlabeled tapped wire starting at bus_tap rot=90 at (50,0) -> tap pin at (60, 10)
        sch.wires.push(make_wire(
            Point::new(60.0, 10.0),
            Point::new(60.0, 60.0),
            None,
        ));
        // Bus 1: composite bus with label CK , S1, ADD[3:0],ENAB
        sch.wires.push(make_wire(
            Point::new(0.0, 200.0),
            Point::new(200.0, 200.0),
            Some("CK , S1, ADD[3:0],ENAB"),
        ));
        // Unlabeled tapped wire starting at bus_tap rot=90 at (100,200) -> tap pin at (110, 210)
        sch.wires.push(make_wire(
            Point::new(110.0, 210.0),
            Point::new(110.0, 250.0),
            None,
        ));
        // Wire 4 with invalid bus syntax emits InvalidBusLabel without aborting
        sch.wires.push(make_wire(
            Point::new(0.0, 400.0),
            Point::new(40.0, 400.0),
            Some("BAD[3:]"),
        ));

        sch.instances.push(make_inst(
            "bus_tap.sym",
            Point::new(50.0, 0.0),
            Rotation::Deg90,
            false,
            &[("name", "t1"), ("lab", "[7:4]")],
        ));
        sch.instances.push(make_inst(
            "res.sym",
            Point::new(60.0, 90.0),
            Rotation::Deg0,
            false,
            &[("name", "R5[3:0]")],
        ));
        sch.instances.push(make_inst(
            "gnd.sym",
            Point::new(60.0, 120.0),
            Rotation::Deg0,
            false,
            &[("name", "g1")],
        ));
        sch.instances.push(make_inst(
            "bus_tap.sym",
            Point::new(100.0, 200.0),
            Rotation::Deg90,
            false,
            &[("name", "t2"), ("lab", "[3:0]")],
        ));

        let graph = extract_connectivity(&sch, &lib)?;
        assert_eq!(graph.net_for_wire(0), Some("DATA[15:0]"));
        assert_eq!(graph.net_for_wire(1), Some("DATA[7:4]"));
        assert_eq!(graph.net_for_wire(2), Some("CK , S1, ADD[3:0],ENAB"));
        assert_eq!(graph.net_for_wire(3), Some("ADD[3:0]"));
        assert_eq!(graph.net_for_pin(1, 0), Some("DATA[7:4]"));
        assert_eq!(graph.net_for_pin(1, 1), Some("0"));

        assert_eq!(graph.net("DATA[15:0]").map(|n| n.bus_width), Some(16));
        assert_eq!(graph.net("DATA[7:4]").map(|n| n.bus_width), Some(4));
        assert_eq!(
            graph.net("CK , S1, ADD[3:0],ENAB").map(|n| n.bus_width),
            Some(7)
        );
        assert_eq!(graph.net("ADD[3:0]").map(|n| n.bus_width), Some(4));

        let r5_p_net = graph
            .net_for_pin(1, 0)
            .ok_or_else(|| NetlistError::Unsupported("missing R5.P".into()))?;
        let mapped = map_pin_bus_to_instances("R5[3:0]", "P", r5_p_net)?;
        assert_eq!(mapped[0].instance_name, "R5[3]");
        assert_eq!(mapped[0].signals, vec!["DATA[7]"]);
        assert_eq!(mapped[3].instance_name, "R5[0]");
        assert_eq!(mapped[3].signals, vec!["DATA[4]"]);

        assert!(graph.diagnostics.iter().any(|d| matches!(
            d,
            ConnectivityDiagnostic::InvalidBusLabel { net, .. } if net == "BAD[3:]"
        )));
        Ok(())
    }

    #[test]
    fn honors_ignore_and_short_options_for_wires_and_instances() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        let res = make_resistor_symbol();
        lib.insert_symbol("res.sym", res);

        let mut short_sym = Symbol::default();
        short_sym.props.set("type", "short");
        short_sym
            .pins
            .push(Pin::new("A", PinDirection::InOut, Point::new(0.0, -30.0)));
        short_sym
            .pins
            .push(Pin::new("B", PinDirection::InOut, Point::new(0.0, 30.0)));
        lib.insert_symbol("short.sym", short_sym);

        let mut sch = Schematic::default();
        // Wire 0: node A
        sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            Some("A"),
        ));
        // Wire 1: node B
        sch.wires.push(make_wire(
            Point::new(0.0, 60.0),
            Point::new(40.0, 60.0),
            Some("B"),
        ));
        // Wire 2: ignored in LVS
        let mut lvs_wire = make_wire(
            Point::new(100.0, 0.0),
            Point::new(140.0, 0.0),
            Some("IGN_W"),
        );
        lvs_wire.props.set("lvs_ignore", "open");
        sch.wires.push(lvs_wire);

        // Instance 0: resistor with lvs_ignore=short connecting A (0,0) and B (0,60)
        sch.instances.push(make_inst(
            "res.sym",
            Point::new(0.0, 30.0),
            Rotation::Deg0,
            false,
            &[("name", "Rshort"), ("lvs_ignore", "short")],
        ));
        // Instance 1: resistor with spice_ignore=true (should be skipped when respect_spice_ignore=true)
        sch.instances.push(make_inst(
            "res.sym",
            Point::new(200.0, 30.0),
            Rotation::Deg0,
            false,
            &[("name", "Rskip"), ("spice_ignore", "true")],
        ));

        let lvs_graph = extract_connectivity_with_options(
            &sch,
            &lib,
            &ConnectivityOptions {
                lvs_ignore: true,
                respect_spice_ignore: true,
                instance_overrides: None,
            },
        )?;
        assert_eq!(lvs_graph.net_for_wire(0), lvs_graph.net_for_wire(1));
        assert_eq!(lvs_graph.net_for_wire(2), None);
        assert_eq!(lvs_graph.net_for_pin(1, 0), None);
        assert!(lvs_graph.has_shorts());

        // Plain `type=short` symbol also shorts its pins in default connectivity.
        let mut short_sch = Schematic::default();
        short_sch.wires.push(make_wire(
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            Some("X"),
        ));
        short_sch.wires.push(make_wire(
            Point::new(0.0, 60.0),
            Point::new(40.0, 60.0),
            None,
        ));
        short_sch.instances.push(make_inst(
            "short.sym",
            Point::new(0.0, 30.0),
            Rotation::Deg0,
            false,
            &[("name", "s1")],
        ));
        let sg = extract_connectivity(&short_sch, &lib)?;
        assert_eq!(sg.net_for_wire(0), Some("X"));
        assert_eq!(sg.net_for_wire(1), Some("X"));
        Ok(())
    }

    #[test]
    fn wire_notes_of_xschem_never_join_nets() -> Result<(), NetlistError> {
        // Two resistors apart from each other, both wires still carrying the same old label.
        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("res.sym", make_resistor_symbol());
        let mut sch = Schematic::default();
        for (x, name) in [(0.0, "R[2:0]"), (200.0, "R9")] {
            sch.wires.push(make_wire(
                Point::new(x, -60.0),
                Point::new(x, -30.0),
                Some("VPWR"),
            ));
            sch.instances.push(make_inst(
                "res.sym",
                Point::new(x, 0.0),
                Rotation::Deg0,
                false,
                &[("name", name)],
            ));
        }
        assert_eq!(
            extract_connectivity(&sch, &lib)?.net_for_wire(1),
            Some("VPWR")
        );
        sch.wire_labels_cached = true;
        let graph = extract_connectivity(&sch, &lib)?;
        assert_ne!(graph.net_for_wire(0), graph.net_for_wire(1));
        // A label given in FerroSchem counts.
        sch.mark_wire_label(1);
        let graph = extract_connectivity(&sch, &lib)?;
        assert_eq!(graph.net_for_wire(1), Some("VPWR"));

        // One pin on the net of three ends makes it a single net.
        sch.wires.push(make_wire(
            Point::new(0.0, -60.0),
            Point::new(200.0, -60.0),
            None,
        ));
        let graph = extract_connectivity(&sch, &lib)?;
        assert_eq!(graph.net("VPWR").map(|n| n.bus_width), Some(1));
        let mut unnamed = sch.clone();
        unnamed.drop_cached_wire_labels();
        unnamed.wires.iter_mut().for_each(|w| {
            w.props.remove("lab");
        });
        let graph = extract_connectivity(&unnamed, &lib)?;
        assert_eq!(graph.net_for_wire(2), Some("net1"));
        Ok(())
    }

    #[test]
    fn infers_vectorized_unnamed_bus_width_without_colliding() -> Result<(), NetlistError> {
        let mut lib = MemoryLibrary::new();
        let mut reg_sym = Symbol::default();
        reg_sym.props.set("type", "subcircuit");
        reg_sym
            .pins
            .push(Pin::new("D", PinDirection::In, Point::new(-20.0, 0.0)));
        reg_sym
            .pins
            .push(Pin::new("Q", PinDirection::Out, Point::new(20.0, 0.0)));
        lib.insert_symbol("reg.sym", reg_sym);

        let mut sch = Schematic::default();
        sch.wires.push(make_wire(
            Point::new(20.0, 0.0),
            Point::new(80.0, 0.0),
            Some("#net2"),
        ));
        sch.wires.push(make_wire(
            Point::new(120.0, 0.0),
            Point::new(180.0, 0.0),
            Some("net1"),
        ));
        sch.instances.push(make_inst(
            "reg.sym",
            Point::new(0.0, 0.0),
            Rotation::Deg0,
            false,
            &[("name", "x0[12:0]")],
        ));
        sch.instances.push(make_inst(
            "reg.sym",
            Point::new(100.0, 0.0),
            Rotation::Deg0,
            false,
            &[("name", "x1[12:0]")],
        ));

        let graph = extract_connectivity(&sch, &lib)?;
        assert_eq!(graph.net_for_wire(0), Some("net2[12:0]"));
        assert!(graph.nets.contains_key("net2[12:0]"));
        if let Some(net) = graph.nets.get("net2[12:0]") {
            assert_eq!(net.bus_width, 13);
            assert!(net.is_unnamed);
        }
        Ok(())
    }
}
