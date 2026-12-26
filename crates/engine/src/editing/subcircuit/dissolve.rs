// SPDX-License-Identifier: GPL-3.0-or-later
//! `sch.subcircuit.dissolve`: the parts inside a subcircuit take the place of its instance.

use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{
    Instance, LIVE_WIRE_LABEL, Point, Schematic, Symbol, SymbolResolver, resolve_instance_symbol,
    resolve_subcircuit_sheet, transform_symbol_point,
};
use lunarschem_netlist::{ConnectivityGraph, SymbolRole, spice_format::subcircuit_default_params};
use serde_json::{Value, json};

use super::nets::{self, Flat, Naming, Origin};
use super::refused;
use crate::edit_clipboard::{CopyCounts, append_graphics, transform_graphics};
use crate::editing::placement::{drawing_bounds, free_spot};
use crate::editing::wire_label::NET_LABEL_SYMBOL;
use crate::selection::SelectionSet;
use crate::{EngineError, Session};

/// Numbers of the parts inside, after those of the sheet itself.
const FIRST_INSIDE: usize = 1_000_000_000;

impl Session {
    pub(crate) fn cmd_sch_subcircuit_dissolve(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let mut sheet = self.sheet_to_change()?.clone();
        let place = self.instance_to_dissolve(params, &sheet)?;
        self.load_symbols_of(&sheet)?;
        let _ = self.classify_instance_drill(place);
        let Some(inst) = sheet.instances.get(place).cloned() else {
            return Err(refused("instance index out of bounds"));
        };
        let name = inst.instance_name().unwrap_or("the instance").to_owned();
        let (key, mut child) = {
            let resolver = self.resolver();
            let target = resolve_subcircuit_sheet(&inst, &resolver)
                .ok_or_else(|| refused(format!("{name} has no schematic inside")))?;
            (target.name, target.schematic.clone())
        };
        check_can_dissolve(&name, &inst, &child)?;
        self.load_symbols_of(&child)?;
        let resolver = self.resolver();
        let symbol = resolve_instance_symbol(&inst, &resolver)
            .ok_or_else(|| refused(format!("the symbol of {name} is not loaded")))?;

        let outer = nets::connections(&sheet, &resolver)?;
        let inner = nets::connections(&child, &resolver)?;
        let names = Names::new(
            &name, &inst, symbol, &sheet, &resolver, &outer, &inner, place,
        )?;

        let mut before = Flat::default();
        let id = |index: usize| (index != place).then_some(index);
        before.add(&sheet, &resolver, &outer, &id, &str::to_owned);
        let id = |index: usize| Some(FIRST_INSIDE + index);
        before.add(&child, &resolver, &inner, &id, &|net| names.before(net));

        rename_nets(&mut child, &resolver, &inner, &names);
        set_parameters(&mut child, &resolver, &inst, symbol);
        let numbers = keep_parts(&mut child, &resolver);

        // The ends that the instance leaves get their names before anything else is there.
        let at_pins: BTreeSet<String> = (0..symbol.pins.len())
            .filter_map(|pin| outer.net_for_pin(place, pin).map(str::to_owned))
            .collect();
        let pins = symbol.pins.iter();
        let cuts = pins.map(|p| transform_symbol_point(p.pos, inst.pos, inst.rot, inst.flip));
        let mut naming = Naming {
            resolver: &resolver,
            origin: Origin::default(),
            named: at_pins,
            cuts: cuts.collect(),
            globals: BTreeMap::new(),
            ports: BTreeMap::new(),
        };
        let mut gone = lone_labels(&sheet, &resolver, &outer, place)?;
        gone.insert(place);
        let kept = (0..sheet.instances.len()).filter(|i| !gone.contains(i));
        let kept: Vec<usize> = kept.collect();
        let wires: Vec<usize> = (0..sheet.wires.len()).collect();
        naming.origin = Origin::of(&outer, &kept, &wires);
        let mut index = 0..;
        sheet
            .instances
            .retain(|_| index.next().is_none_or(|i| !gone.contains(&i)));
        naming.apply(&mut sheet)?;

        let first = sheet.instances.len();
        let delta = drawing_bounds(&child, &resolver).map_or(Point::new(0.0, 0.0), |area| {
            free_spot(&sheet, &resolver, &area, inst.pos, self.grid_spacing)
        });
        let selected = put_in(&mut sheet, &resolver, child, delta);

        let after_graph = nets::connections(&sheet, &resolver)?;
        let mut after = Flat::default();
        let id = |index: usize| {
            let old = kept.get(index).copied();
            let inside = || numbers.get(index.checked_sub(first)?);
            old.or_else(|| inside().map(|n| FIRST_INSIDE + n))
        };
        after.add(&sheet, &resolver, &after_graph, &id, &str::to_owned);
        before.check_same(&after)?;

        let warnings = self.commands_naming(&sheet, &BTreeSet::from([name.clone()]));
        let answer = json!({
            "instances": selected.instances,
            "schematic": key,
            "warnings": warnings,
        });
        let library = self.unused_new_cell(&sheet, &key, &inst.symbol);
        let label = format!("Dissolve {name}");
        self.finish_subcircuit(sheet, selected, library, label, "sch.subcircuit.dissolve");
        Ok(answer)
    }

    fn instance_to_dissolve(
        &self,
        params: &Value,
        sheet: &Schematic,
    ) -> Result<usize, EngineError> {
        if let Some(name) = params.get("instance").and_then(Value::as_str) {
            let place = sheet
                .instances
                .iter()
                .position(|inst| inst.instance_name() == Some(name));
            return place.ok_or_else(|| refused(format!("instance `{name}` not found")));
        }
        if let Some(index) = params.get("index").and_then(Value::as_u64) {
            let index = usize::try_from(index).ok();
            return index
                .filter(|i| *i < sheet.instances.len())
                .ok_or_else(|| refused("instance index out of bounds"));
        }
        let mut selected = self.selection.instances.iter();
        match (selected.next(), selected.next()) {
            (Some(one), None) => Ok(*one),
            _ => Err(refused("select one subcircuit")),
        }
    }

    /// The sheet and symbol of a cell that was made here, is in no file yet, and that nothing uses
    /// after this: they go, or the next save would write files that nobody needs.
    fn unused_new_cell(
        &self,
        sheet: &Schematic,
        key: &str,
        symbol: &str,
    ) -> BTreeMap<String, Option<lunarschem_core::Document>> {
        let is_new = |key: &str| self.unsaved_sheets.contains(key);
        let below = self.library.schematics().filter(|(k, _)| *k != key);
        let above = self.hierarchy_stack.iter();
        let above = above.filter_map(|level| level.document.as_schematic());
        let mut sheets = std::iter::once(sheet)
            .chain(above)
            .chain(below.map(|(_, sheet)| sheet));
        let used = sheets.any(|s| s.instances.iter().any(|inst| inst.symbol == symbol));
        if used || !is_new(key) || !is_new(symbol) {
            return BTreeMap::new();
        }
        BTreeMap::from([(key.to_owned(), None), (symbol.to_owned(), None)])
    }
}

/// The labels that sit right on the pins of the instance at `place` and would name nothing without it.
fn lone_labels(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
    graph: &ConnectivityGraph,
    place: usize,
) -> Result<BTreeSet<usize>, EngineError> {
    let islands = nets::islands(sheet, resolver)?;
    let mut on: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for ((index, _), island) in &islands.pin_to_net {
        on.entry(island).or_default().insert(*index);
    }
    let mut lone = BTreeSet::new();
    for (island, mut there) in on {
        let has_wire = islands
            .net(island)
            .is_some_and(|n| !n.wire_indices.is_empty());
        let at_place = there.remove(&place);
        let is_label = |index: &usize| {
            let inst = sheet.instances.get(*index);
            // A supply symbol also makes its net the same one on every sheet, so it stays.
            let global = graph.net_for_pin(*index, 0);
            let global = global.is_some_and(|net| nets::is_global(graph, net));
            inst.is_some_and(|inst| {
                let role = nets::role(inst, resolver);
                !global && matches!(role, Some(SymbolRole::Label | SymbolRole::NoConn))
            })
        };
        if at_place && !has_wire && there.iter().all(is_label) {
            lone.extend(there);
        }
    }
    Ok(lone)
}

fn check_can_dissolve(name: &str, inst: &Instance, child: &Schematic) -> Result<(), EngineError> {
    if name.contains(['[', ',', '*']) {
        return Err(refused(format!("{name} is an array of subcircuits")));
    }
    if inst.props.get("m").is_some_and(|m| m.trim() != "1") {
        return Err(refused(format!(
            "{name} stands for several in parallel (m); set m to 1 first"
        )));
    }
    if !child.netlist_blocks.is_empty() {
        return Err(refused(format!(
            "{name} has netlist code of its own inside"
        )));
    }
    Ok(())
}

/// What the nets inside are called outside.
struct Names {
    /// The single nets that lead out.
    at_pins: BTreeMap<String, String>,
    global: BTreeSet<String>,
    unnamed: BTreeSet<String>,
    /// The new names of the nets and buses inside whose own names the sheet outside uses, all without
    /// the number of a bit, and the old ones in lower case.
    renamed: BTreeMap<String, String>,
}

fn base(net: &str) -> String {
    let base = net.split_once('[').map_or(net, |(base, _)| base);
    base.to_ascii_lowercase()
}

impl Names {
    #[allow(clippy::too_many_arguments)]
    fn new(
        name: &str,
        inst: &Instance,
        symbol: &Symbol,
        sheet: &Schematic,
        resolver: &dyn SymbolResolver,
        outer: &ConnectivityGraph,
        inner: &ConnectivityGraph,
        place: usize,
    ) -> Result<Self, EngineError> {
        for (i, pin) in symbol.pins.iter().enumerate() {
            let net = outer.net_for_pin(place, i).unwrap_or_default();
            if nets::bits(&pin.name).len() != nets::bits(net).len() {
                let pin = &pin.name;
                return Err(refused(format!(
                    "the pin {pin} of {name} and the net {net} at it have different widths"
                )));
            }
        }
        let mut at_pins = nets::pin_bits(sheet, resolver, outer, place);
        at_pins.extend(nets::supplies(inst, symbol, outer));
        let bits = |unnamed: bool| {
            let nets = inner.nets.values().filter(move |n| n.is_unnamed == unnamed);
            nets.flat_map(|n| nets::bits(&n.name))
        };
        let global = |graph: &ConnectivityGraph| {
            let nets = graph.nets.keys().filter(|n| nets::is_global(graph, n));
            nets.cloned().collect::<BTreeSet<_>>()
        };
        let global = &global(inner) | &global(outer);
        let outside = outer.nets.keys().flat_map(|net| nets::bits(net));
        let outside: BTreeSet<String> = outside.map(|net| base(&net)).collect();
        let inside: BTreeMap<String, String> = bits(false)
            .filter(|net| !at_pins.contains_key(net) && !global.contains(net))
            .map(|net| (base(&net), net.split('[').next().unwrap_or(&net).to_owned()))
            .collect();
        let mut taken: BTreeSet<String> = outside.iter().chain(inside.keys()).cloned().collect();
        let mut renamed = BTreeMap::new();
        for (key, net) in inside.iter().filter(|(key, _)| outside.contains(*key)) {
            let mut free = (1..).map(|n| match n {
                1 => format!("{name}_{net}"),
                n => format!("{name}_{net}_{n}"),
            });
            if let Some(free) = free.find(|free| taken.insert(free.to_ascii_lowercase())) {
                renamed.insert(key.clone(), free);
            }
        }
        Ok(Self {
            at_pins,
            global,
            unnamed: bits(true).collect(),
            renamed,
        })
    }

    /// What tells the net apart from all others, to compare the circuit with. It does not use the new
    /// names, or two nets that got the same one would go unseen.
    fn before(&self, net: &str) -> String {
        if let Some(outer) = self.at_pins.get(net) {
            outer.clone()
        } else if net == "0" || self.global.contains(net) {
            net.to_owned()
        } else {
            format!("inside {net}")
        }
    }

    /// The name outside of a single net inside.
    fn bit(&self, net: &str) -> String {
        if let Some(outer) = self.at_pins.get(net) {
            outer.clone()
        } else if net == "0" || self.global.contains(net) {
            net.to_owned()
        } else if self.unnamed.contains(net) {
            // It gets no label, so it needs no name that could be read.
            format!("inside {net}")
        } else if let Some(new) = self.renamed.get(&base(net)) {
            let bit = net.find('[').and_then(|at| net.get(at..));
            format!("{new}{}", bit.unwrap_or_default())
        } else {
            net.to_owned()
        }
    }

    fn net(&self, net: &str) -> String {
        let inside = nets::bits(net);
        let outside: Vec<String> = inside.iter().map(|bit| self.bit(bit)).collect();
        if inside == outside {
            net.to_owned()
        } else {
            short_name(&outside)
        }
    }
}

/// `D[3:0]` for the four bits in order, else the bits with commas.
fn short_name(bits: &[String]) -> String {
    let parts: Option<Vec<(&str, i64)>> = bits
        .iter()
        .map(|bit| {
            let (base, number) = bit.strip_suffix(']')?.split_once('[')?;
            Some((base, number.parse().ok()?))
        })
        .collect();
    if let Some(parts) = parts
        && let [(base, first), .., (_, last)] = parts[..]
    {
        let range = format!("{base}[{first}:{last}]");
        if nets::bits(&range) == bits {
            return range;
        }
    }
    bits.join(",")
}

/// Give the labels, ports and values inside the names that their nets have outside.
fn rename_nets(
    child: &mut Schematic,
    resolver: &dyn SymbolResolver,
    inner: &ConnectivityGraph,
    names: &Names,
) {
    let known: BTreeMap<String, &String> = inner
        .nets
        .keys()
        .map(|net| (net.to_ascii_lowercase(), net))
        .collect();
    for (i, inst) in child.instances.iter_mut().enumerate() {
        let Some(symbol) = resolve_instance_symbol(inst, resolver).cloned() else {
            continue;
        };
        let role = SymbolRole::classify(&symbol);
        match role {
            SymbolRole::Label | SymbolRole::BusTap => {
                let whole = |lab: &str| lab.starts_with(|c: char| c == '[' || c.is_ascii_digit());
                let lab = inst
                    .props
                    .get("lab")
                    .filter(|lab| !whole(lab) && *lab != "0");
                let lab = lab.map(|lab| names.net(lab));
                let supply = inner
                    .net_for_pin(i, 0)
                    .filter(|n| nets::is_global(inner, n));
                if let Some(lab) = lab.filter(|_| supply.is_none()) {
                    inst.props.set("lab", lab);
                }
            }
            _ if role.is_port() => {
                let Some(net) = inner.net_for_pin(i, 0) else {
                    continue;
                };
                let left = if role == SymbolRole::InputPort {
                    -10.0
                } else {
                    10.0
                };
                let origin = Point::new(0.0, 0.0);
                let reach = Point::new(left, 0.0);
                let away = transform_symbol_point(reach, origin, inst.rot, inst.flip);
                *inst = nets::named(NET_LABEL_SYMBOL, &names.net(net), inst.pos, away);
            }
            SymbolRole::Device => {
                for (key, net) in nets::supplies(inst, &symbol, inner) {
                    inst.props.set(key, names.net(&net));
                }
                let mut net = |net: &str| {
                    let net = known.get(&net.to_ascii_lowercase())?;
                    Some(names.net(net)).filter(|new| new != *net)
                };
                nets::change_values(&mut inst.props, &mut |value| {
                    nets::rewrite_probes(value, &mut net, &mut |_| None)
                });
            }
            _ => {}
        }
    }
    for i in 0..child.wires.len() {
        let label = child.wires.get(i).and_then(|w| child.wire_net_label(w));
        let label = label.map(|lab| names.net(lab.trim()));
        if let Some(wire) = child.wires.get_mut(i) {
            wire.props.remove(LIVE_WIRE_LABEL);
            match label {
                Some(label) => wire.props.set("lab", label),
                None => {
                    wire.props.remove("lab");
                }
            }
        }
    }
}

/// Put the values that this instance gives the parameters of its subcircuit into the parts.
fn set_parameters(
    child: &mut Schematic,
    resolver: &dyn SymbolResolver,
    inst: &Instance,
    symbol: &Symbol,
) {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for (key, default) in subcircuit_default_params(symbol) {
        let value = inst.props.get(&key).unwrap_or(&default).trim();
        let value = value.trim_matches(['\'', '{', '}']);
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_');
        let value = if value.chars().all(plain) {
            value.to_owned()
        } else {
            format!("({value})")
        };
        values.insert(key.to_ascii_lowercase(), value);
    }
    if values.is_empty() {
        return;
    }
    for part in &mut child.instances {
        if nets::role(part, resolver) == Some(SymbolRole::Device) {
            let value_of = |word: &str| values.get(&word.to_ascii_lowercase()).cloned();
            let model = part.props.get("model").map(str::to_owned);
            nets::change_values(&mut part.props, &mut |value| {
                nets::rewrite_words(value, &value_of)
            });
            // A model called like the parameter is another thing, unless `@` says otherwise.
            if let Some(model) = model.filter(|model| !model.contains('@')) {
                part.props.set("model", model);
            }
        }
    }
}

/// Leave out what belongs to a sheet and not to its circuit. Answers which instances stay.
fn keep_parts(child: &mut Schematic, resolver: &dyn SymbolResolver) -> Vec<usize> {
    let of_sheet = |inst: &Instance| {
        let symbol = resolve_instance_symbol(inst, resolver);
        let kind = symbol.and_then(|s| s.props.get("type")).map(str::trim);
        matches!(kind, Some("title" | "logo" | "launcher" | "generic"))
    };
    let numbers: Vec<usize> = child
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| !of_sheet(inst))
        .map(|(i, _)| i)
        .collect();
    child.instances.retain(|inst| !of_sheet(inst));
    numbers
}

/// Move the parts of `child` by `delta` and add them to the sheet, with free names.
fn put_in(
    sheet: &mut Schematic,
    resolver: &dyn SymbolResolver,
    mut child: Schematic,
    delta: Point,
) -> SelectionSet {
    let moved = |p: Point| Point::new(p.x + delta.x, p.y + delta.y);
    let mut selected = SelectionSet::default();
    for mut wire in child.wires {
        (wire.a, wire.b) = (moved(wire.a), moved(wire.b));
        sheet.wires.push(wire);
        let place = sheet.wires.len() - 1;
        sheet.mark_wire_label(place);
        selected.wires.insert(place);
    }
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    for mut inst in child.instances {
        inst.pos = moved(inst.pos);
        let part = nets::role(&inst, resolver) == Some(SymbolRole::Device);
        let old = inst.instance_name().filter(|_| part).map(str::to_owned);
        let place = nets::add_instance(sheet, resolver, inst);
        let new = sheet.instances.get(place).and_then(Instance::instance_name);
        if let (Some(old), Some(new)) = (old, new)
            && old != new
        {
            renamed.insert(old.to_ascii_lowercase(), new.to_owned());
        }
        selected.instances.insert(place);
    }
    // Parts that name another part follow it to its new name.
    for place in &selected.instances {
        if let Some(inst) = sheet.instances.get_mut(*place) {
            let new = |part: &str| renamed.get(&part.to_ascii_lowercase()).cloned();
            nets::change_values(&mut inst.props, &mut |value| {
                let value = nets::rewrite_probes(value, &mut |_| None, &mut |p| new(p));
                let words = value
                    .split_whitespace()
                    .map(|w| new(w).unwrap_or(w.to_owned()));
                if value.split_whitespace().any(|w| new(w).is_some()) {
                    words.collect::<Vec<_>>().join(" ")
                } else {
                    value
                }
            });
        }
    }
    let none = lunarschem_core::Rotation::Deg0;
    let origin = Point::new(0.0, 0.0);
    transform_graphics(&mut child.graphics, origin, none, false, delta, None);
    let mut counts = CopyCounts::default();
    append_graphics(
        &mut sheet.graphics,
        &mut child.graphics,
        &mut selected,
        &mut counts,
    );
    selected
}
