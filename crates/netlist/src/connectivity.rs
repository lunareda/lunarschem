// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Spatial and named net connectivity extraction over [`ferroschem_core::Schematic`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use ferroschem_core::{
    Instance, PinDirection, Point, Properties, Schematic, Symbol, SymbolResolver,
    parse_template_props, transform_symbol_point,
};

use crate::NetlistError;
use crate::geometry::{COORD_EPSILON, point_on_segment, points_coincident, wires_touch};
use crate::union_find::DisjointSet;

/// Upper bound on total wires + resolved symbol pins processed by [`extract_connectivity`].
pub const MAX_CONNECTIVITY_ENTITIES: usize = 100_000;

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
            Some("ipin") => Self::InputPort,
            Some("opin") => Self::OutputPort,
            Some("iopin") => Self::InOutPort,
            Some("noconn") => Self::NoConn,
            Some(
                "title" | "netlist_commands" | "netlist_options" | "architecture"
                | "arch_declarations" | "attributes" | "package" | "port_attributes" | "use"
                | "logo",
            ) => Self::Ignored,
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
            Self::Device | Self::Label | Self::NoConn | Self::Ignored => None,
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

/// Extract the spatial and named [`ConnectivityGraph`] from `schematic`, resolving
/// external symbols via `resolver`.
///
/// Follows xschem's connectivity semantics:
/// - Touching wire endpoints and T-junctions connect; interior `X`-crossings do not.
/// - Transformed symbol pins connect to touching wire segments (including mid-wire)
///   and to coincident pins by abutment.
/// - Explicit `lab=` properties on `label`/`ipin`/`opin`/`iopin` instances and wires
///   merge across disconnected islands, while cached `#netN` wire labels are ignored.
/// - Conflicting explicit labels on one net emit [`ConnectivityDiagnostic::NetShort`].
pub fn extract_connectivity(
    schematic: &Schematic,
    resolver: &dyn SymbolResolver,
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

    for (wire_index, wire) in schematic.wires.iter().enumerate() {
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
            explicit_label: clean_explicit_label(wire.label()),
        });
    }

    for (instance_index, inst) in schematic.instances.iter().enumerate() {
        let Some(sym) = inst
            .embedded_symbol
            .as_ref()
            .or_else(|| resolver.resolve_symbol(&inst.symbol))
        else {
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
        if !inst.pos.is_finite() {
            diagnostics.push(ConnectivityDiagnostic::NonFiniteGeometry {
                kind: "instance".to_owned(),
                index: instance_index,
            });
            continue;
        }

        let template_props = sym
            .props
            .get("template")
            .map(parse_template_props)
            .unwrap_or_default();
        let explicit_label = if role == SymbolRole::Label || role.is_port() {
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
            if let Some(direction) = role.port_direction()
                && pin_index == 0
            {
                port_stubs.push((instance_index, direction, explicit_label.clone(), node_id));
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
    }

    union_spatial_touches(&wires, &pins, &mut dsu);
    union_virtual_labels(&wires, &pins, &mut dsu);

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
            SymbolRole::Label => {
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
        claimed_names.insert(canonical.clone());
        named_entries.push((root, canonical, false));
    }

    unnamed_roots.sort_by_key(|&(_, order_key)| order_key);
    let mut next_unnamed = 1usize;
    for (root, _) in unnamed_roots {
        let mut candidate = format!("net{next_unnamed}");
        while claimed_names.contains(&candidate) {
            next_unnamed += 1;
            candidate = format!("net{next_unnamed}");
        }
        next_unnamed += 1;
        claimed_names.insert(candidate.clone());
        named_entries.push((root, candidate, true));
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

        let net = Net {
            name: name.clone(),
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
}
