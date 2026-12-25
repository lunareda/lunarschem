// SPDX-License-Identifier: GPL-3.0-or-later
//! What the parts of a sheet connect to, and naming the pieces of a net that was cut.

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_core::{
    Instance, PinDirection, Point, Properties, Rotation, Schematic, Symbol, SymbolResolver,
    parse_template_props, resolve_instance_symbol, transform_symbol_point,
};
use ferroschem_netlist::{
    COORD_EPSILON, ConnectivityDiagnostic, ConnectivityGraph, SymbolRole, expand_label,
    extract_connectivity, point_on_segment,
};
use ferroschem_render::HasBounds;

use super::refused;
use crate::EngineError;
use crate::edit_instance::next_auto_designator;
use crate::editing::wire_label::NET_LABEL_SYMBOL;

/// The properties that PDKs keep the net under a part in.
const BULK: [&str; 5] = ["body", "bulk", "gnd", "sub", "substrate"];
/// Where the supplies of a part are kept in [`Flat`], after its pins.
const FIRST_SUPPLY: usize = 1_000_000;

pub(super) fn role(inst: &Instance, resolver: &dyn SymbolResolver) -> Option<SymbolRole> {
    resolve_instance_symbol(inst, resolver).map(SymbolRole::classify)
}

/// Whether it is in the netlist, or takes bits out of a bus.
pub(super) const fn is_part(role: SymbolRole) -> bool {
    matches!(role, SymbolRole::Device | SymbolRole::BusTap)
}

/// The single nets of a net name: `D[1:0]` is `D[1]` and `D[0]`.
pub(super) fn bits(net: &str) -> Vec<String> {
    expand_label(net).map_or_else(|_| vec![net.to_owned()], |label| label.items)
}

/// The nets of `sheet`; refused when a net has two names, because a cut would part them.
pub(super) fn connections(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
) -> Result<ConnectivityGraph, EngineError> {
    let graph = extract_connectivity(sheet, resolver)?;
    let short = graph.diagnostics.iter().find_map(|d| match d {
        ConnectivityDiagnostic::NetShort { shorted_labels, .. } => Some(shorted_labels),
        _ => None,
    });
    match short {
        Some(names) => Err(refused(format!(
            "the nets {} are joined on this sheet; give them one name first",
            names.join(" and ")
        ))),
        None => Ok(graph),
    }
}

/// Whether the net is the same one on every sheet.
pub(super) fn is_global(graph: &ConnectivityGraph, net: &str) -> bool {
    net == "0" || graph.net(net).is_some_and(|n| n.is_global)
}

/// The nets a part connects by property instead of by pin, with the property: `VGND=VGND` of a logic
/// cell and `body=VDD` of a transistor with three pins. They are what the line in the netlist has
/// between the name of the part and that of its model, beside the pins.
pub(super) fn supplies(
    inst: &Instance,
    symbol: &Symbol,
    graph: &ConnectivityGraph,
) -> Vec<(String, String)> {
    let template = symbol.props.get("template").map(parse_template_props);
    let extra = symbol.props.get("extra").unwrap_or_default();
    let extra: Vec<&str> = extra.split_whitespace().collect();
    let format = symbol.props.get("format").unwrap_or_default();
    let nodes = format.split_whitespace().filter(|word| !word.contains('='));
    let nodes: Vec<&str> = nodes.collect();
    let mut keys = extra.clone();
    if let Some((_, nodes)) = nodes.split_last().filter(|_| !symbol.pins.is_empty()) {
        let nodes = nodes.iter().filter_map(|word| word.strip_prefix('@'));
        keys.extend(nodes.filter(|key| !extra.contains(key)));
    }
    keys.into_iter()
        .filter(|key| !matches!(*key, "name" | "pinlist" | "symname"))
        .filter(|key| !key.contains("prefix") && !key.starts_with("model"))
        .filter_map(|key| {
            let default = || template.as_ref().and_then(|t| t.get(key));
            let net = inst.props.get(key).or_else(default)?.trim();
            // Any other property holds a net when there is a net of that name.
            let known = net == "0" || graph.net(net).is_some();
            let sure = extra.contains(&key) || BULK.contains(&key) || known;
            (sure && !net.is_empty()).then(|| (key.to_owned(), net.to_owned()))
        })
        .collect()
}

/// Whether a property holds a value that may name nets, parts and parameters.
fn is_value(key: &str) -> bool {
    !matches!(key, "name" | "lab" | "schematic" | "symbol")
}

/// Rewrites every name in `v(net)`, `v(net,net)` (`net`) and `i(part)` (`part`) of `text`.
pub(super) fn rewrite_probes(
    text: &str,
    net: &mut dyn FnMut(&str) -> Option<String>,
    part: &mut dyn FnMut(&str) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut before = ' ';
    while let Some(open) = rest.find('(') {
        let (head, tail) = rest.split_at(open);
        let mut last = head.chars().rev();
        let function = last.next().map(|c| c.to_ascii_lowercase());
        let previous = last.next().unwrap_or(before);
        out.push_str(head);
        out.push('(');
        rest = tail.get(1..).unwrap_or_default();
        before = '(';
        let is_probe = matches!(function, Some('v' | 'i'))
            && !previous.is_ascii_alphanumeric()
            && previous != '_';
        let Some(close) = rest.find(')').filter(|_| is_probe) else {
            continue;
        };
        let (inner, after) = rest.split_at(close);
        if inner.contains('(') {
            continue;
        }
        let names = inner.split(',').map(|name| {
            let trimmed = name.trim();
            let new = if function == Some('v') {
                net(trimmed)
            } else {
                part(trimmed)
            };
            new.unwrap_or_else(|| name.to_owned())
        });
        out.push_str(&names.collect::<Vec<_>>().join(","));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The nets that `v(...)` in the values of a part names.
pub(super) fn probed_nets(inst: &Instance) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (_, value) in inst.props.iter().filter(|(key, _)| is_value(key)) {
        rewrite_probes(
            value,
            &mut |net| {
                found.insert(net.to_owned());
                None
            },
            &mut |_| None,
        );
    }
    found
}

/// The parts another part names, in lower case: the coils of a coupling, the source whose current
/// it follows.
pub(super) fn named_parts(inst: &Instance, symbol: &Symbol) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (_, value) in inst.props.iter().filter(|(key, _)| is_value(key)) {
        if symbol.pins.is_empty() {
            found.extend(value.split_whitespace().map(str::to_ascii_lowercase));
        } else {
            found.insert(value.trim().to_ascii_lowercase());
        }
        rewrite_probes(value, &mut |_| None, &mut |part| {
            found.insert(part.to_ascii_lowercase());
            None
        });
    }
    found
}

/// `text` with every word that `new` knows replaced. `@word` is the same word. The names of functions
/// stay, and so do the nets and parts that `v(...)` and `i(...)` name.
pub(super) fn rewrite_words(text: &str, new: &dyn Fn(&str) -> Option<String>) -> String {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(is_word) {
        let (head, tail) = rest.split_at(start);
        let end = tail.find(|c| !is_word(c)).unwrap_or(tail.len());
        let (word, after) = tail.split_at(end);
        if after.starts_with('(') {
            let is_probe = word.eq_ignore_ascii_case("v") || word.eq_ignore_ascii_case("i");
            let close = after.find(')').filter(|_| is_probe).map_or(0, |at| at + 1);
            let (names, after) = after.split_at(close);
            out.push_str(head);
            out.push_str(word);
            out.push_str(names);
            rest = after;
            continue;
        }
        match new(word) {
            // `W=2` in a value names a parameter of another part, `x.W` one inside it.
            Some(value) if !after.starts_with('=') && !head.ends_with('.') => {
                out.push_str(head.strip_suffix('@').unwrap_or(head));
                out.push_str(&value);
            }
            _ => {
                out.push_str(head);
                out.push_str(word);
            }
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Change every value of a part with `new`.
pub(super) fn change_values(props: &mut Properties, new: &mut dyn FnMut(&str) -> String) {
    let values: Vec<(String, String)> = props
        .iter()
        .filter(|(key, _)| is_value(key))
        .map(|(key, value)| (key.to_owned(), new(value)))
        .collect();
    for (key, value) in values {
        props.set(key, value);
    }
}

/// Every word of a block of commands, in lower case; `r2[i]` also names `r2`.
pub(super) fn words_of(inst: &Instance) -> BTreeSet<String> {
    let is_name = |c: char| c.is_alphanumeric() || "_[]:$#".contains(c);
    let values = inst.props.iter().map(|(_, value)| value);
    values
        .chain(inst.raw_text.as_deref())
        .flat_map(|text| text.split(|c| !is_name(c)))
        .flat_map(|word| [Some(word), word.split_once('[').map(|(name, _)| name)])
        .flatten()
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// One place where a part connects to a net.
struct Joint {
    net: String,
    /// The part and its pin, to tell the user.
    place: String,
}

/// The net of each pin and supply of each part, over all sheets: part, pin, bit.
///
/// Two of these describe the same circuit when they differ in the names of the nets only.
#[derive(Default)]
pub(super) struct Flat(BTreeMap<(usize, usize, usize), Joint>);

impl Flat {
    /// Add the parts of a sheet. `id` numbers them over all sheets (`None` leaves one out), `name`
    /// gives the name of a single net of this sheet over all sheets.
    pub(super) fn add(
        &mut self,
        sheet: &Schematic,
        resolver: &dyn SymbolResolver,
        graph: &ConnectivityGraph,
        id: &dyn Fn(usize) -> Option<usize>,
        name: &dyn Fn(&str) -> String,
    ) {
        for (index, inst) in sheet.instances.iter().enumerate() {
            let symbol = resolve_instance_symbol(inst, resolver);
            let Some(symbol) = symbol.filter(|s| is_part(SymbolRole::classify(s))) else {
                continue;
            };
            let Some(id) = id(index) else { continue };
            let pins = symbol.pins.iter().enumerate().filter_map(|(i, pin)| {
                let net = graph.net_for_pin(index, i)?;
                Some((i, pin.name.clone(), net.to_owned()))
            });
            let supplies = supplies(inst, symbol, graph).into_iter().enumerate();
            let supplies = supplies.map(|(i, (key, net))| (FIRST_SUPPLY + i, key, net));
            let part = inst.instance_name().unwrap_or(&inst.symbol);
            for (pin, pin_name, net) in pins.chain(supplies) {
                for (bit, net) in bits(&net).iter().enumerate() {
                    let joint = Joint {
                        net: name(net),
                        place: format!("{part} {pin_name}"),
                    };
                    self.0.insert((id, pin, bit), joint);
                }
            }
        }
    }

    /// Refuse unless both connect the same pins.
    pub(super) fn check_same(&self, other: &Self) -> Result<(), EngineError> {
        let refuse = |place: &str| {
            Err(refused(format!(
                "this would change what {place} is connected to, so nothing was changed"
            )))
        };
        if let Some((_, extra)) = other.0.iter().find(|(pin, _)| !self.0.contains_key(pin)) {
            return refuse(&extra.place);
        }
        let mut there: BTreeMap<&str, &str> = BTreeMap::new();
        let mut back: BTreeMap<&str, &str> = BTreeMap::new();
        for (pin, Joint { net, place }) in &self.0 {
            let new = other.0.get(pin).map(|joint| joint.net.as_str());
            let same = new.is_some_and(|new| {
                *there.entry(net).or_insert(new) == new && *back.entry(new).or_insert(net) == net
            });
            if !same {
                return refuse(place);
            }
        }
        Ok(())
    }
}

/// Which single net outside each single net at the pins of an instance is.
pub(super) fn pin_bits(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
    graph: &ConnectivityGraph,
    index: usize,
) -> BTreeMap<String, String> {
    let inst = sheet.instances.get(index);
    let symbol = inst.and_then(|inst| resolve_instance_symbol(inst, resolver));
    let pins = symbol.into_iter().flat_map(|s| s.pins.iter().enumerate());
    pins.filter_map(|(i, pin)| Some((bits(&pin.name), bits(graph.net_for_pin(index, i)?))))
        .flat_map(|(inside, outside)| inside.into_iter().zip(outside))
        .collect()
}

/// The net that each wire and pin was on before the sheet was cut.
#[derive(Default)]
pub(super) struct Origin {
    pub(super) wires: Vec<Option<String>>,
    pub(super) pins: BTreeMap<(usize, usize), String>,
}

impl Origin {
    /// `instances` and `wires` are the places the kept ones had on the sheet of `graph`.
    pub(super) fn of(graph: &ConnectivityGraph, instances: &[usize], wires: &[usize]) -> Self {
        let places: BTreeMap<usize, usize> =
            instances.iter().enumerate().map(|(i, o)| (*o, i)).collect();
        Self {
            wires: wires
                .iter()
                .map(|w| graph.net_for_wire(*w).map(str::to_owned))
                .collect(),
            pins: graph
                .pin_to_net
                .iter()
                .filter_map(|((i, pin), net)| Some(((*places.get(i)?, *pin), net.clone())))
                .collect(),
        }
    }
}

/// What hangs together by wires and touching pins alone, whatever the names say.
pub(super) fn islands(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
) -> Result<ConnectivityGraph, EngineError> {
    let mut bare = sheet.clone();
    for wire in &mut bare.wires {
        wire.props.remove("lab");
    }
    for (index, inst) in bare.instances.iter_mut().enumerate() {
        if role(inst, resolver).is_some_and(|r| r != SymbolRole::Device) {
            // A name of its own joins nothing.
            inst.props.set("lab", format!("island{index}"));
        }
    }
    Ok(extract_connectivity(&bare, resolver)?)
}

/// Puts names on the pieces of the nets that were cut.
pub(super) struct Naming<'a> {
    pub(super) resolver: &'a dyn SymbolResolver,
    pub(super) origin: Origin,
    /// Nets that need their name wherever they are. Others get it only when they are in pieces.
    pub(super) named: BTreeSet<String>,
    /// Places where a wire or pin was taken away.
    pub(super) cuts: Vec<Point>,
    /// The supply symbol of each global net.
    pub(super) globals: BTreeMap<String, Instance>,
    /// Ports still to be placed.
    pub(super) ports: BTreeMap<String, PinDirection>,
}

impl Naming<'_> {
    pub(super) fn apply(&mut self, sheet: &mut Schematic) -> Result<(), EngineError> {
        let graph = islands(sheet, self.resolver)?;
        let mut pins_of: BTreeMap<&str, Vec<(usize, usize)>> = BTreeMap::new();
        for (pin, island) in &graph.pin_to_net {
            pins_of.entry(island).or_default().push(*pin);
        }
        let mut pieces = Vec::new();
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for (name, island) in &graph.nets {
            let pins = pins_of.remove(name.as_str()).unwrap_or_default();
            let wire = |w: &usize| self.origin.wires.get(*w).cloned().flatten();
            let pin = |p: &(usize, usize)| self.origin.pins.get(p).cloned();
            let of_wire = island.wire_indices.iter().find_map(wire);
            let Some(net) = of_wire.or_else(|| pins.iter().find_map(pin)) else {
                continue;
            };
            *count.entry(net.clone()).or_default() += 1;
            pieces.push((net, &island.wire_indices, pins));
        }
        let mut new = Vec::new();
        // A label alone does not say that a net is the same in every sheet; a supply symbol does.
        let has_supply = |net: &String, supply: &Instance| {
            let mut here = pieces.iter().filter(|(of, ..)| of == net);
            here.any(|(_, _, pins)| {
                let mut parts = pins.iter().filter_map(|(i, _)| sheet.instances.get(*i));
                parts.any(|part| part.symbol == supply.symbol)
            })
        };
        let globals = self.globals.iter();
        let bare = globals.filter(|(net, supply)| !has_supply(net, supply));
        let mut bare: BTreeSet<String> = bare.map(|(net, _)| net.clone()).collect();
        for (net, wires, pins) in pieces {
            let in_pieces = count.get(&net).is_some_and(|n| *n > 1);
            let bare = bare.remove(&net);
            if !(in_pieces || self.named.contains(&net))
                || (!bare && self.has_name(sheet, wires, &pins))
            {
                continue;
            }
            if let Some((at, away)) = self.spot(sheet, wires, &pins) {
                new.push(self.label(&net, at, away));
            }
        }
        for inst in new {
            add_instance(sheet, self.resolver, inst);
        }
        Ok(())
    }

    fn has_name(&self, sheet: &Schematic, wires: &[usize], pins: &[(usize, usize)]) -> bool {
        let names_net = |inst: &Instance| {
            role(inst, self.resolver).is_some_and(|r| r == SymbolRole::Label || r.is_port())
        };
        let mut wires = wires.iter().filter_map(|w| sheet.wires.get(*w));
        wires.any(|w| {
            let label = sheet.wire_net_label(w).map(str::trim);
            label.is_some_and(|l| !l.is_empty() && !l.starts_with('#'))
        }) || pins
            .iter()
            .filter_map(|(i, _)| sheet.instances.get(*i))
            .any(names_net)
    }

    /// Where a label fits best on a piece, and which way it can reach: at the cut, else at an open
    /// end, else anywhere.
    fn spot(
        &self,
        sheet: &Schematic,
        wires: &[usize],
        pins: &[(usize, usize)],
    ) -> Option<(Point, Point)> {
        let wires: Vec<_> = wires.iter().filter_map(|w| sheet.wires.get(*w)).collect();
        let pins: Vec<(Point, Point)> = pins
            .iter()
            .filter_map(|(i, pin)| {
                let inst = sheet.instances.get(*i)?;
                let symbol = resolve_instance_symbol(inst, self.resolver)?;
                let at = symbol.pins.get(*pin)?.pos;
                let at = transform_symbol_point(at, inst.pos, inst.rot, inst.flip);
                Some((at, away_from_middle(inst, symbol, at)))
            })
            .collect();
        let ends = wires.iter().flat_map(|w| {
            let along = |from: Point, to: Point| Point::new(to.x - from.x, to.y - from.y);
            [(w.a, along(w.b, w.a)), (w.b, along(w.a, w.b))]
        });
        let near = |a: Point, b: Point| {
            (a.x - b.x).abs() < COORD_EPSILON && (a.y - b.y).abs() < COORD_EPSILON
        };
        let rank = |at: Point| {
            let here = pins.iter().filter(|(p, _)| near(*p, at)).count()
                + wires
                    .iter()
                    .filter(|w| point_on_segment(w.a, w.b, at, COORD_EPSILON))
                    .count();
            if self.cuts.iter().any(|cut| near(*cut, at)) {
                0
            } else if here == 1 {
                1
            } else {
                2
            }
        };
        ends.chain(pins.iter().copied())
            .min_by_key(|(at, _)| rank(*at))
    }

    fn label(&mut self, net: &str, at: Point, away: Point) -> Instance {
        if let Some(supply) = self.globals.get(net) {
            return Instance {
                pos: at,
                ..supply.clone()
            };
        }
        match self.ports.remove(net) {
            Some(dir) => named(port_symbol(&dir), net, at, away),
            None => named(NET_LABEL_SYMBOL, net, at, away),
        }
    }
}

pub(super) const fn port_symbol(dir: &PinDirection) -> &'static str {
    match dir {
        PinDirection::In => "devices/ipin.sym",
        PinDirection::Out => "devices/opin.sym",
        PinDirection::InOut | PinDirection::Custom(_) => "devices/iopin.sym",
    }
}

/// The direction from the middle of a symbol to its pin at `at`.
pub(super) fn away_from_middle(inst: &Instance, symbol: &Symbol, at: Point) -> Point {
    let middle = symbol
        .bounds()
        .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
        .map_or(inst.pos, |b| b.center());
    Point::new(at.x - middle.x, at.y - middle.y)
}

/// An instance as a symbol is drawn, neither turned nor mirrored.
pub(super) fn upright(symbol: &str, pos: Point, props: Properties) -> Instance {
    Instance {
        symbol: symbol.to_owned(),
        pos,
        rot: Rotation::Deg0,
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: BTreeMap::new(),
        hidden_labels: BTreeSet::new(),
    }
}

/// A label or port that names `net` at `at` and reaches `away` from there.
pub(super) fn named(symbol: &str, net: &str, at: Point, away: Point) -> Instance {
    // The label and the input are drawn to the left of their pin, the other ports to the right.
    let to_left = symbol == NET_LABEL_SYMBOL || symbol == port_symbol(&PinDirection::In);
    let reach = Point::new(if to_left { -10.0 } else { 10.0 }, 0.0);
    let away = if away.x.abs() >= away.y.abs() {
        Point::new(away.x, 0.0)
    } else {
        Point::new(0.0, away.y)
    };
    let origin = Point::new(0.0, 0.0);
    let turns = (0..4).filter_map(Rotation::from_quarter_turns);
    let mut best = (Rotation::Deg0, false, f64::MIN);
    for (rot, flip) in turns.flat_map(|rot| [(rot, false), (rot, true)]) {
        let to = transform_symbol_point(reach, origin, rot, flip);
        // The first of two equal turns stays: it keeps the text upright.
        let fits = to.x * away.x + to.y * away.y;
        if fits > best.2 {
            best = (rot, flip, fits);
        }
    }
    let mut props = Properties::new();
    props.set(
        "name",
        if symbol == NET_LABEL_SYMBOL {
            "l1"
        } else {
            "p1"
        },
    );
    props.set("lab", net);
    Instance {
        rot: best.0,
        flip: best.1,
        ..upright(symbol, at, props)
    }
}

/// Add a part or label, with the next free name when another one has its own. A part and a label may
/// have the same name, because the name of a label is not in the netlist.
pub(super) fn add_instance(
    sheet: &mut Schematic,
    resolver: &dyn SymbolResolver,
    mut inst: Instance,
) -> usize {
    // The symbol of a new subcircuit is not in the library yet.
    let is_device =
        |inst: &Instance| role(inst, resolver).is_none_or(|role| role == SymbolRole::Device);
    let device = is_device(&inst);
    let same = |other: &Instance, name: &str| {
        let named = other.instance_name();
        named.is_some_and(|n| n.eq_ignore_ascii_case(name)) && is_device(other) == device
    };
    if let Some(name) = inst.instance_name().map(str::to_owned)
        && sheet.instances.iter().any(|other| same(other, &name))
    {
        let free = next_auto_designator(&name, &sheet.instances);
        inst.props.set("name", free);
    }
    sheet.instances.push(inst);
    sheet.instances.len() - 1
}
