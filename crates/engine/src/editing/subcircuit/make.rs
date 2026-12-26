// SPDX-License-Identifier: GPL-3.0-or-later
//! `sch.subcircuit.make`: the selected parts become a sheet of their own with a symbol, and an
//! instance of it takes their place.

use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{
    Document, Instance, PinDirection, Point, Properties, Schematic, Symbol, SymbolResolver,
    parse_template_props, resolve_instance_symbol, transform_symbol_point,
};
use lunarschem_netlist::{ConnectivityGraph, SymbolRole, spice_format::subcircuit_default_params};
use lunarschem_render::{BoundingBox, HasBounds};
use serde_json::{Value, json};

use super::nets::{self, Flat, Naming, Origin};
use super::refused;
use crate::edit::remove_graphics;
use crate::edit_clipboard::copy_graphics_subset;
use crate::editing::placement::{drawing_bounds, free_spot};
use crate::editing::wire_label::NET_LABEL_SYMBOL;
use crate::selection::SelectionSet;
use crate::{
    EngineError, MakeSymbolOptions, PinLayoutMode, Session, generate_symbol_from_schematic,
};

/// From the middle of the symbol to the tip of a pin at its side.
const HALF_WIDTH: f64 = 100.0;
/// Room that a label at a pin takes for each letter, and for its line.
const LETTER: f64 = 6.0;
const LABEL: f64 = 24.0;
/// Between two ports that have no wire.
const PORT_PITCH: f64 = 20.0;
/// Number of a part that was not there before. There is none, so this makes a check fail.
const NOT_THERE: usize = usize::MAX;

/// What goes into the new sheet, by place on the old one.
struct Moved {
    instances: BTreeSet<usize>,
    wires: BTreeSet<usize>,
}

/// The nets at the parts that move.
struct Crossing {
    /// The nets that need a pin on the new symbol, with its direction.
    ports: BTreeMap<String, PinDirection>,
    /// The nets that need their name on every piece.
    named: BTreeSet<String>,
    globals: BTreeMap<String, Instance>,
}

impl Session {
    pub(crate) fn cmd_sch_subcircuit_make(&mut self, params: &Value) -> Result<Value, EngineError> {
        let name = cell_name(params)?;
        let mut sheet = self.sheet_to_change()?.clone();
        let indices = params.get("indices").filter(|v| !v.is_null());
        let instances = match indices {
            Some(_) => {
                let none = BTreeSet::new();
                let len = sheet.instances.len();
                crate::resolve_target_indices(params, "indices", &none, len, "instance")?
            }
            None => self.selection.instances.clone(),
        };
        // Named parts come with their wires; a selection says which wires it means.
        let selection = match indices {
            Some(_) => SelectionSet::default(),
            None => self.selection.clone(),
        };
        let (sheet_key, symbol_key) = self.new_cell_keys(&name)?;
        self.load_symbols_of(&sheet)?;
        let own_symbol = self.symbol_of_sheet();
        let shared = own_symbol.as_ref().map(subcircuit_default_params);
        let shared = shared.unwrap_or_default();
        let resolver = self.resolver();
        let graph = nets::connections(&sheet, &resolver)?;

        let moved = choose(&sheet, &resolver, &instances, &selection)?;
        check_named_parts(&sheet, &resolver, &moved)?;
        if let Some(symbol) = &own_symbol {
            check_texts_from_above(&sheet, &resolver, &moved, symbol)?;
        }
        let crossing = crossing(&sheet, &resolver, &graph, &moved)?;

        let child = child_sheet(&sheet, &resolver, &graph, &moved, &crossing, &selection)?;
        let options = MakeSymbolOptions {
            symbol_name: symbol_key.clone(),
            pin_layout: PinLayoutMode::PowerTopBottom,
            half_width: Some(HALF_WIDTH),
            preserve_existing_props: false,
            ..MakeSymbolOptions::default()
        };
        let mut symbol = generate_symbol_from_schematic(&child, &resolver, None, &options).symbol;
        let used = pass_parameters(&child, &resolver, &shared, &mut symbol.props);

        let around = middle_of(&sheet, &resolver, &moved);
        let kept = remove(&mut sheet, &resolver, &graph, &moved, &crossing)?;
        remove_graphics(&mut sheet.graphics, &selection);
        let mut props = Properties::new();
        props.set("name", "x1");
        for (key, _) in &used {
            props.set(key, key);
        }
        let labels = crossing.ports.keys().map(|p| p.len()).max().unwrap_or(0);
        #[allow(clippy::cast_precision_loss)] // the length of a name
        let reach = LABEL + LETTER * labels as f64;
        let origin = BoundingBox::from_point(Point::new(0.0, 0.0));
        let Some(area) = symbol.bounds().or(origin).map(|b| b.pad(reach)) else {
            return Err(refused("the new symbol has no size"));
        };
        let pos = free_spot(&sheet, &resolver, &area, around, self.grid_spacing);
        let place = nets::add_instance(
            &mut sheet,
            &resolver,
            nets::upright(&symbol_key, pos, props),
        );
        let body = symbol.graphics.rects.first();
        for pin in &symbol.pins {
            let at = Point::new(pos.x + pin.pos.x, pos.y + pin.pos.y);
            let at_side = body.is_some_and(|b| pin.pos.x < b.a.x || pin.pos.x > b.b.x);
            let away = if at_side {
                Point::new(pin.pos.x, 0.0)
            } else {
                Point::new(0.0, pin.pos.y)
            };
            let label = nets::named(NET_LABEL_SYMBOL, &pin.name, at, away);
            nets::add_instance(&mut sheet, &resolver, label);
        }

        // The new cell is not in the library yet, so the check looks it up beside it.
        let mut library = lunarschem_core::MemoryLibrary::new();
        library.insert_symbol(&symbol_key, symbol.clone());
        let resolver = WithNew {
            new: &library,
            all: &resolver,
        };
        let mut before = Flat::default();
        let old_id = |index| Some(index);
        let old = self.sheet_to_change()?;
        before.add(old, &resolver, &graph, &old_id, &str::to_owned);
        let after = flat_with(&graph, &sheet, &child, &resolver, &kept, &moved, place)?;
        before.check_same(&after)?;

        let parts: BTreeSet<String> = moved
            .instances
            .iter()
            .filter_map(|i| old.instances.get(*i))
            .filter(|inst| nets::role(inst, &resolver).is_some_and(nets::is_part))
            .filter_map(|inst| inst.instance_name().map(str::to_owned))
            .collect();
        let warnings = self.commands_naming(&sheet, &parts);
        let instance = sheet.instances.get(place).and_then(Instance::instance_name);
        let answer = json!({
            "index": place,
            "name": instance,
            "symbol": symbol_key,
            "schematic": sheet_key,
            "pins": symbol.pins.iter().map(|p| &p.name).collect::<Vec<_>>(),
            "parts": parts.len(),
            "warnings": warnings,
        });
        let mut selected = SelectionSet::default();
        selected.instances.insert(place);
        let library = BTreeMap::from([
            (sheet_key, Some(Document::Schematic(child))),
            (symbol_key, Some(Document::Symbol(symbol))),
        ]);
        let label = format!("Make subcircuit {name}");
        self.finish_subcircuit(sheet, selected, library, label, "sch.subcircuit.make");
        Ok(answer)
    }

    /// The library keys of a new cell: its sheet and its symbol, in the format of the sheet shown.
    fn new_cell_keys(&mut self, name: &str) -> Result<(String, String), EngineError> {
        let own = self.document_name.clone().unwrap_or_default();
        let (sheet, symbol) = if own.to_ascii_lowercase().ends_with(".sch") {
            (format!("{name}.sch"), format!("{name}.sym"))
        } else {
            (format!("{name}.lsch"), format!("{name}.lsym"))
        };
        // The sheets above the one shown are cells too, and not in the library.
        let above = self.hierarchy_stack.iter();
        let above = above.filter_map(|level| level.document_name.as_deref());
        let mut shown = std::iter::once(own.as_str()).chain(above);
        let is_shown = shown.any(|sheet| {
            let stem = sheet.rsplit(['/', '\\']).next().unwrap_or_default();
            let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
            stem.eq_ignore_ascii_case(name)
        });
        let taken =
            is_shown || self.ensure_symbol_loaded(&symbol) || self.ensure_schematic_loaded(&sheet);
        if taken {
            return Err(refused(format!(
                "there is a cell `{name}` already; choose another name"
            )));
        }
        Ok((sheet, symbol))
    }

    /// The symbol that stands for the sheet shown on the sheet above.
    fn symbol_of_sheet(&mut self) -> Option<Symbol> {
        let above = self.hierarchy_stack.last();
        let symbol = above.and_then(|above| {
            let sheet = above.document.as_schematic()?;
            sheet.instances.get(above.instance_index).cloned()
        });
        let symbol = symbol.or_else(|| {
            let own = self.document_name.as_deref()?;
            let (stem, ending) = own.rsplit_once('.')?;
            let ending = if ending == "sch" { "sym" } else { "lsym" };
            let symbol = format!("{stem}.{ending}");
            let origin = Point::new(0.0, 0.0);
            Some(nets::upright(&symbol, origin, Properties::new()))
        });
        let inst = symbol?;
        self.ensure_symbol_loaded(&inst.symbol);
        resolve_instance_symbol(&inst, &self.resolver()).cloned()
    }
}

fn cell_name(params: &Value) -> Result<String, EngineError> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| refused("missing string parameter `name`"))?
        .trim();
    let endings = [".sch", ".lsch", ".sym", ".lsym", ".fsym"];
    let plain = endings.iter().find_map(|e| name.strip_suffix(e));
    let name = plain.unwrap_or(name);
    let usable = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    if usable {
        Ok(name.to_owned())
    } else {
        Err(refused(
            "the name of a subcircuit has letters, digits, `_` and `-` only",
        ))
    }
}

/// The symbols of a library that is not part of the session yet, then all others.
struct WithNew<'a> {
    new: &'a lunarschem_core::MemoryLibrary,
    all: &'a dyn SymbolResolver,
}

impl SymbolResolver for WithNew<'_> {
    fn resolve_symbol(&self, symbol_ref: &str) -> Option<&lunarschem_core::Symbol> {
        let new = self.new.resolve_symbol(symbol_ref);
        new.or_else(|| self.all.resolve_symbol(symbol_ref))
    }
}

/// What moves: the selected parts, the selected wires at them, and what would hang loose without them.
fn choose(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
    chosen: &BTreeSet<usize>,
    selection: &SelectionSet,
) -> Result<Moved, EngineError> {
    let role = |i: &usize| {
        let inst = sheet.instances.get(*i)?;
        nets::role(inst, resolver)
    };
    let parts: BTreeSet<usize> = chosen
        .iter()
        .copied()
        .filter(|i| role(i).is_some_and(nets::is_part))
        .collect();
    if !parts.iter().any(|i| role(i) == Some(SymbolRole::Device)) {
        return Err(refused("select the parts that go into the subcircuit"));
    }
    // A label or wire that is selected goes along when it hangs at a selected part.
    let label = |i: &usize| matches!(role(i), Some(SymbolRole::Label | SymbolRole::NoConn));
    let at_parts = {
        let mut some = sheet.clone();
        hide_wires(&mut some, |w| !selection.wires.contains(&w));
        hide_instances(&mut some, |i| {
            !(parts.contains(&i) || (chosen.contains(&i) && label(&i)))
        });
        nets::islands(&some, resolver)?
    };
    let mut moved = Moved {
        instances: parts.clone(),
        wires: BTreeSet::new(),
    };
    let with_parts: BTreeSet<&str> = at_parts
        .pin_to_net
        .iter()
        .filter(|((i, _), _)| parts.contains(i))
        .map(|(_, island)| island.as_str())
        .collect();
    let at_part = |island: &str| with_parts.contains(island);
    for (wire, island) in &at_parts.wire_to_net {
        if selection.wires.contains(wire) && at_part(island) {
            moved.wires.insert(*wire);
        }
    }
    for ((i, _), island) in &at_parts.pin_to_net {
        if label(i) && at_part(island) {
            moved.instances.insert(*i);
        }
    }
    // What is left of a net and has no part and no port on this sheet any more goes along too.
    let whole = nets::islands(sheet, resolver)?;
    let rest = {
        let mut rest = sheet.clone();
        hide_wires(&mut rest, |w| moved.wires.contains(&w));
        hide_instances(&mut rest, |i| moved.instances.contains(&i));
        nets::islands(&rest, resolver)?
    };
    let with_moved: BTreeSet<&str> = parts
        .iter()
        .flat_map(|i| whole.pin_to_net.range((*i, 0)..(*i + 1, 0)))
        .map(|(_, net)| net.as_str())
        .collect();
    let anchored: BTreeSet<&str> = rest
        .pin_to_net
        .iter()
        .filter(|((i, _), _)| role(i).is_some_and(|r| nets::is_part(r) || r.is_port()))
        .map(|(_, net)| net.as_str())
        .collect();
    let goes = |net: &str, whole_net: Option<&str>| {
        !anchored.contains(net) && whole_net.is_some_and(|w| with_moved.contains(w))
    };
    for (wire, net) in &rest.wire_to_net {
        if !moved.wires.contains(wire) && goes(net, whole.net_for_wire(*wire)) {
            moved.wires.insert(*wire);
        }
    }
    for ((i, pin), net) in &rest.pin_to_net {
        if goes(net, whole.net_for_pin(*i, *pin)) {
            moved.instances.insert(*i);
        }
    }
    Ok(moved)
}

/// Leave wires out of the nets, by a place that is none, and keep the places of the others.
fn hide_wires(sheet: &mut Schematic, hidden: impl Fn(usize) -> bool) {
    for (index, wire) in sheet.wires.iter_mut().enumerate() {
        if hidden(index) {
            wire.a = Point::new(f64::NAN, f64::NAN);
        }
    }
}

/// Leave instances out of the nets and keep the places of the others.
fn hide_instances(sheet: &mut Schematic, hidden: impl Fn(usize) -> bool) {
    for (index, inst) in sheet.instances.iter_mut().enumerate() {
        if hidden(index) {
            inst.pos = Point::new(f64::NAN, f64::NAN);
        }
    }
}

/// Refuse a part that works on this sheet only, and one that names another part that would be on the
/// other sheet: the two coils of a coupling, or a source that follows the current of another.
fn check_named_parts(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
    moved: &Moved,
) -> Result<(), EngineError> {
    let part = |inst: &Instance| nets::role(inst, resolver) == Some(SymbolRole::Device);
    let names: BTreeMap<String, bool> = sheet
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| part(inst))
        .filter_map(|(i, inst)| {
            let name = inst.instance_name()?.to_ascii_lowercase();
            Some((name, moved.instances.contains(&i)))
        })
        .collect();
    for (i, inst) in sheet.instances.iter().enumerate() {
        let Some(symbol) = resolve_instance_symbol(inst, resolver).filter(|_| part(inst)) else {
            continue;
        };
        let moves = moved.instances.contains(&i);
        if moves
            && inst
                .props
                .get("only_toplevel")
                .is_some_and(|v| v.trim() == "true")
        {
            let name = inst.instance_name().unwrap_or(&inst.symbol);
            return Err(refused(format!(
                "{name} is in the netlist of a top sheet only (only_toplevel)"
            )));
        }
        let named = nets::named_parts(inst, symbol);
        if let Some(other) = named.iter().find(|n| names.get(*n) == Some(&!moves)) {
            let name = inst.instance_name().unwrap_or(&inst.symbol);
            let other = other.to_ascii_uppercase();
            return Err(refused(format!(
                "{name} depends on {other}; select both or neither"
            )));
        }
    }
    Ok(())
}

/// Refuse when a part takes a text from the symbol of its sheet, as in `model=@modeln`: it is filled
/// in one sheet deep only. A parameter, which has no `@`, is handed on instead.
fn check_texts_from_above(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
    moved: &Moved,
    above: &Symbol,
) -> Result<(), EngineError> {
    let template = |symbol: &Symbol| {
        let template = symbol.props.get("template").map(parse_template_props);
        template.unwrap_or_default()
    };
    let above = template(above);
    for inst in moved
        .instances
        .iter()
        .filter_map(|i| sheet.instances.get(*i))
    {
        let Some(symbol) = resolve_instance_symbol(inst, resolver) else {
            continue;
        };
        let own = template(symbol);
        for (_, value) in inst.props.iter() {
            let words = value.split('@').skip(1);
            let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            let mut words = words.filter_map(|rest| rest.split(|c| !is_word(c)).next());
            let from_above = words.find(|word| {
                let is_own = inst.props.get(word).or_else(|| own.get(word)).is_some();
                !is_own && above.get(word).is_some()
            });
            if let Some(word) = from_above {
                let name = inst.instance_name().unwrap_or(&inst.symbol);
                return Err(refused(format!(
                    "{name} takes `@{word}` from the symbol of this sheet and would lose it"
                )));
            }
        }
    }
    Ok(())
}

/// Which nets lead out of the parts that move.
fn crossing(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
    graph: &ConnectivityGraph,
    moved: &Moved,
) -> Result<Crossing, EngineError> {
    let known: BTreeMap<String, &str> = graph
        .nets
        .keys()
        .map(|net| (net.to_ascii_lowercase(), net.as_str()))
        .collect();
    let mut inside: BTreeMap<String, Vec<PinDirection>> = BTreeMap::new();
    let mut by_name = BTreeSet::new();
    let mut outside = BTreeSet::new();
    let mut globals = BTreeMap::new();
    for (i, inst) in sheet.instances.iter().enumerate() {
        let Some(symbol) = resolve_instance_symbol(inst, resolver) else {
            continue;
        };
        let role = SymbolRole::classify(symbol);
        let moves = moved.instances.contains(&i);
        let at_pins = (0..symbol.pins.len()).filter_map(|p| Some((p, graph.net_for_pin(i, p)?)));
        if role == SymbolRole::Ignored {
            // Commands reach a net by its name.
            let words = nets::words_of(inst);
            let named = known.iter().filter(|(net, _)| words.contains(*net));
            outside.extend(named.flat_map(|(_, net)| nets::bits(net)));
        } else if role == SymbolRole::Label {
            for (_, net) in at_pins.filter(|(_, net)| nets::is_global(graph, net)) {
                let template = symbol.props.get("template").map(parse_template_props);
                let props = [Some(&inst.props), template.as_ref(), Some(&symbol.props)];
                if props.iter().flatten().any(|p| p.get("global").is_some()) {
                    globals.insert(net.to_owned(), inst.clone());
                }
            }
        } else if nets::is_part(role) || role.is_port() {
            for (pin, net) in at_pins {
                if moves {
                    let dir = symbol.pins.get(pin).map(|p| p.dir.clone());
                    inside.entry(net.to_owned()).or_default().extend(dir);
                } else {
                    outside.extend(nets::bits(net));
                }
            }
            let probed = nets::probed_nets(inst).into_iter().filter_map(|net| {
                let net = known.get(&net.to_ascii_lowercase())?;
                Some((*net).to_owned())
            });
            let supplies = nets::supplies(inst, symbol, graph)
                .into_iter()
                .map(|(_, net)| net);
            for net in probed.chain(supplies) {
                if moves {
                    inside.entry(net.clone()).or_default();
                    by_name.insert(net);
                } else {
                    outside.extend(nets::bits(&net));
                }
            }
        }
    }

    let mut wanted: Vec<(&String, Vec<String>, &Vec<PinDirection>)> = inside
        .iter()
        .filter(|(net, _)| !nets::is_global(graph, net))
        .map(|(net, dirs)| (net, nets::bits(net), dirs))
        .filter(|(net, bits, _)| by_name.contains(*net) || bits.iter().any(|b| outside.contains(b)))
        .collect();
    // A bit needs no pin of its own beside the bus it belongs to.
    wanted.sort_by_key(|(_, bits, _)| std::cmp::Reverse(bits.len()));
    let mut covered: BTreeSet<String> = BTreeSet::new();
    let mut ports = BTreeMap::new();
    let mut named: BTreeSet<String> = globals.keys().cloned().collect();
    named.extend(
        graph
            .nets
            .values()
            .filter(|n| !n.is_unnamed)
            .map(|n| n.name.clone()),
    );
    for (net, bits, dirs) in wanted {
        named.insert(net.clone());
        let shared = bits.iter().filter(|b| covered.contains(*b)).count();
        if shared == bits.len() {
            continue;
        }
        if shared > 0 {
            return Err(refused(format!(
                "the bus {net} shares some of its bits with another one that leads out as well"
            )));
        }
        covered.extend(bits);
        ports.insert(net.clone(), direction(dirs));
    }
    Ok(Crossing {
        ports,
        named,
        globals,
    })
}

/// A net that something inside drives is an output, and one that is only read an input.
fn direction(pins: &[PinDirection]) -> PinDirection {
    if pins.contains(&PinDirection::Out) {
        PinDirection::Out
    } else if !pins.is_empty() && pins.iter().all(|p| *p == PinDirection::In) {
        PinDirection::In
    } else {
        PinDirection::InOut
    }
}

fn child_sheet(
    sheet: &Schematic,
    resolver: &dyn SymbolResolver,
    graph: &ConnectivityGraph,
    moved: &Moved,
    crossing: &Crossing,
    selection: &SelectionSet,
) -> Result<Schematic, EngineError> {
    let instances: Vec<usize> = moved.instances.iter().copied().collect();
    let wires: Vec<usize> = moved.wires.iter().copied().collect();
    let mut child = Schematic {
        instances: instances
            .iter()
            .filter_map(|i| sheet.instances.get(*i).cloned())
            .collect(),
        wires: wires
            .iter()
            .filter_map(|w| sheet.wires.get(*w).cloned())
            .collect(),
        graphics: copy_graphics_subset(&sheet.graphics, selection).0,
        wire_labels_cached: sheet.wire_labels_cached,
        ..Schematic::default()
    };
    let mut ports = crossing.ports.clone();
    // A label of a net that leads out becomes its port.
    for (place, old) in instances.iter().enumerate() {
        let Some(inst) = child.instances.get_mut(place) else {
            continue;
        };
        if nets::role(inst, resolver) == Some(SymbolRole::Label)
            && let Some(net) = graph.net_for_pin(*old, 0)
            && let Some(dir) = ports.remove(net)
        {
            let left = Point::new(-10.0, 0.0);
            let origin = Point::new(0.0, 0.0);
            let away = transform_symbol_point(left, origin, inst.rot, inst.flip);
            *inst = nets::named(nets::port_symbol(&dir), net, inst.pos, away);
        }
    }
    let mut naming = Naming {
        resolver,
        origin: Origin::of(graph, &instances, &wires),
        named: crossing.named.clone(),
        cuts: Vec::new(),
        globals: crossing.globals.clone(),
        ports,
    };
    naming.apply(&mut child)?;
    // Nets that no pin touches, the supplies of logic cells: their ports stand by themselves.
    if let Some(bounds) = drawing_bounds(&child, resolver) {
        let mut at = Point::new(bounds.min.x, bounds.max.y + 2.0 * PORT_PITCH);
        for (net, dir) in naming.ports {
            let port = nets::named(nets::port_symbol(&dir), &net, at, Point::new(1.0, 0.0));
            nets::add_instance(&mut child, resolver, port);
            at.y += PORT_PITCH;
        }
    }
    // A label that became a port may have the name of another one.
    let all = std::mem::take(&mut child.instances);
    for inst in all {
        nets::add_instance(&mut child, resolver, inst);
    }
    Ok(child)
}

/// Hand on the parameters of the old sheet that the new one uses.
fn pass_parameters(
    child: &Schematic,
    resolver: &dyn SymbolResolver,
    shared: &[(String, String)],
    symbol: &mut Properties,
) -> Vec<(String, String)> {
    let part = |inst: &&Instance| nets::role(inst, resolver) == Some(SymbolRole::Device);
    let values: Vec<BTreeSet<String>> = child
        .instances
        .iter()
        .filter(part)
        .map(|inst| {
            let mut words = BTreeSet::new();
            let mut props = inst.props.clone();
            nets::change_values(&mut props, &mut |value| {
                let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
                words.extend(value.split(|c| !is_word(c)).map(str::to_ascii_lowercase));
                String::new()
            });
            words
        })
        .collect();
    let used: Vec<(String, String)> = shared
        .iter()
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            values.iter().any(|words| words.contains(&key))
        })
        .cloned()
        .collect();
    if !used.is_empty() {
        let mut template = "name=x1".to_owned();
        let mut format = "@name @pinlist @symname".to_owned();
        for (key, value) in &used {
            template.push_str(&format!(" {key}=\"{value}\""));
            format.push_str(&format!(" {key}=@{key}"));
        }
        symbol.set("template", template);
        symbol.set("format", format);
    }
    used
}

fn middle_of(sheet: &Schematic, resolver: &dyn SymbolResolver, moved: &Moved) -> Point {
    let parts = Schematic {
        instances: moved
            .instances
            .iter()
            .filter_map(|i| sheet.instances.get(*i).cloned())
            .collect(),
        ..Schematic::default()
    };
    drawing_bounds(&parts, resolver).map_or(Point::new(0.0, 0.0), |b| b.center())
}

/// Take what moves off the sheet and name the ends it leaves. Answers which instances stayed.
fn remove(
    sheet: &mut Schematic,
    resolver: &dyn SymbolResolver,
    graph: &ConnectivityGraph,
    moved: &Moved,
    crossing: &Crossing,
) -> Result<Vec<usize>, EngineError> {
    let mut cuts = Vec::new();
    for inst in moved
        .instances
        .iter()
        .filter_map(|i| sheet.instances.get(*i))
    {
        let symbol = resolve_instance_symbol(inst, resolver);
        let pins = symbol.into_iter().flat_map(|s| &s.pins);
        cuts.extend(pins.map(|p| transform_symbol_point(p.pos, inst.pos, inst.rot, inst.flip)));
    }
    let gone = moved.wires.iter().filter_map(|w| sheet.wires.get(*w));
    cuts.extend(gone.flat_map(|w| [w.a, w.b]));
    let kept: Vec<usize> = (0..sheet.instances.len())
        .filter(|i| !moved.instances.contains(i))
        .collect();
    let wires: Vec<usize> = (0..sheet.wires.len())
        .filter(|w| !moved.wires.contains(w))
        .collect();
    let mut index = 0;
    sheet.instances.retain(|_| {
        index += 1;
        !moved.instances.contains(&(index - 1))
    });
    index = 0;
    sheet.wires.retain(|_| {
        index += 1;
        !moved.wires.contains(&(index - 1))
    });
    let mut naming = Naming {
        resolver,
        origin: Origin::of(graph, &kept, &wires),
        named: crossing.named.clone(),
        cuts,
        globals: crossing.globals.clone(),
        ports: BTreeMap::new(),
    };
    naming.apply(sheet)?;
    Ok(kept)
}

/// The circuit of the sheet together with the new one inside it. `old` are the nets before.
fn flat_with(
    old: &ConnectivityGraph,
    sheet: &Schematic,
    child: &Schematic,
    resolver: &dyn SymbolResolver,
    kept: &[usize],
    moved: &Moved,
    place: usize,
) -> Result<Flat, EngineError> {
    let graph = nets::connections(sheet, resolver)?;
    let mut flat = Flat::default();
    let id = |index: usize| {
        let old = kept.get(index).copied();
        old.or((index != place).then_some(NOT_THERE))
    };
    flat.add(sheet, resolver, &graph, &id, &str::to_owned);
    let inside = nets::connections(child, resolver)?;
    let pins = nets::pin_bits(sheet, resolver, &graph, place);
    let global = |net: &str| nets::is_global(&inside, net) || nets::is_global(old, net);
    let name = |net: &str| match pins.get(net) {
        Some(outer) => outer.clone(),
        None if global(net) => net.to_owned(),
        None => format!("inside {net}"),
    };
    let moved: Vec<usize> = moved.instances.iter().copied().collect();
    let id = |index: usize| moved.get(index).copied().or(Some(NOT_THERE));
    flat.add(child, resolver, &inside, &id, &name);
    Ok(flat)
}
