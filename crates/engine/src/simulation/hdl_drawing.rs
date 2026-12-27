// SPDX-License-Identifier: GPL-3.0-or-later
//! `hdl.schematic.make`: a schematic drawn from a Verilog module.
//!
//! Yosys tells which registers, operations and modules it is made of. Each becomes a part whose symbol is
//! kept in the schematic, together with its Verilog, so the schematic's own netlist is the module again.

mod place;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use lunarschem_core::text_metrics::{measure_text_width, text_font_size};
use lunarschem_core::{
    Document, Instance, Point, Properties, Rotation, Schematic, Symbol, SymbolResolver, Wire,
};
use lunarschem_hdl::{
    CellLook, HdlLanguage, HdlModule, HdlParam, HdlPort, HdlRequest, PortDir, RtlCell, RtlModule,
    RtlPin, Simulator, cell_look, generate_hdl_lsym, hdl_symbol_file_name,
};
use serde_json::{Value, json};

use super::hdl::{invalid, optional_string};
use super::hdl_design::Design;
use super::hdl_layout::leave_out_others;
use crate::{EngineError, Session};
use place::{Net, Part, Pin, Side, Stand, place};

/// The property that names the source a schematic was drawn from. A run then takes the source, not both.
pub const DRAWN_FROM: &str = "hdl_drawn_from";
/// Half the height of a row of a part.
const HALF_ROW: i64 = 10;
/// How far a pin stands out of the body.
const STUB: i64 = 20;
/// The size of the texts in a part.
const TEXT: f64 = 0.2;
/// How much larger the canvas shows a text by default.
const SHOWN_LARGER: f64 = 1.5;
/// The size of a label's text, as the label symbols of the library have it.
const LABEL: f64 = 0.27;

#[cfg(not(target_arch = "wasm32"))]
fn read_design(design: &HdlRequest) -> Result<RtlModule, EngineError> {
    Ok(lunarschem_hdl::native::read_design(design)?)
}

#[cfg(target_arch = "wasm32")]
fn read_design(_design: &HdlRequest) -> Result<RtlModule, EngineError> {
    Err(invalid(
        "not supported yet: drawing a schematic from Verilog in a browser",
    ))
}

impl Session {
    /// `hdl.schematic.make`: the text of the schematic, for whoever asked to open or save.
    pub(super) fn cmd_hdl_schematic_make(&mut self, params: &Value) -> Result<Value, EngineError> {
        let mut sources = self.hdl_sources(params)?;
        let defines = self.hdl_defines(params)?;
        let design = Design::read(&sources, &defines);
        let top = match optional_string(params, "module")? {
            Some(top) => top,
            None => design.top()?,
        };
        let found = design.modules.iter().find(|(_, module)| module.name == top);
        let (path, _) = found.ok_or_else(|| invalid(format!("no module {top} in the sources")))?;
        let path = path.clone();
        if HdlLanguage::from_path(&path) == Some(HdlLanguage::Vhdl) {
            return Err(invalid(format!(
                "{top} is VHDL; a schematic can be drawn from Verilog only"
            )));
        }
        leave_out_others(&mut sources, &design.needed(&top));
        let mut request = HdlRequest::new(Simulator::Verilator);
        request.files = sources.files;
        request.sources = sources.sources;
        request.include_dirs = sources.include_dirs;
        request.defines = defines;
        request.top = Some(top.clone());
        let module = read_design(&request)?;
        let homes: BTreeMap<&str, &str> = design
            .modules
            .iter()
            .map(|(path, module)| (module.name.as_str(), path.as_str()))
            .collect();
        let resolver = self.resolver();
        let drawn = draw(&module, &path, &homes, &resolver)?;
        let text = lunarschem_format::native::write_document(&Document::Schematic(drawn.sheet));
        Ok(json!({
            "module": top,
            "path": path,
            "file_name": format!("{top}.lsch"),
            "lsch": text,
            "parts": module.cells.len(),
            "only_shown": drawn.only_shown,
        }))
    }
}

struct Drawn {
    sheet: Schematic,
    /// Parts that have no Verilog, so the schematic does not work like the module.
    only_shown: Vec<String>,
}

/// A part with its symbol, before it has a place.
struct Draft {
    instance: Instance,
    part: Part,
}

/// The nets by the name on their labels.
#[derive(Default)]
struct Nets {
    numbers: BTreeMap<String, usize>,
    list: Vec<Net>,
}

impl Nets {
    fn number(&mut self, label: &str) -> usize {
        if let Some(number) = self.numbers.get(label) {
            return *number;
        }
        self.list.push(Net {
            named: false,
            width: text_width(label, LABEL) + STUB,
            shown: false,
        });
        self.numbers.insert(label.to_owned(), self.list.len() - 1);
        self.list.len() - 1
    }
}

/// How wide `text` is at most: the canvas shows texts larger than they are, as the user has set it.
fn text_width(text: &str, scale: f64) -> i64 {
    ceil(measure_text_width(text, text_font_size(scale, scale)) * SHOWN_LARGER)
}

fn ceil(value: f64) -> i64 {
    // The width of a text.
    #[allow(clippy::cast_possible_truncation)]
    let value = value.ceil() as i64;
    value
}

fn draw(
    module: &RtlModule,
    path: &str,
    homes: &BTreeMap<&str, &str>,
    library: &dyn SymbolResolver,
) -> Result<Drawn, EngineError> {
    let mut nets = Nets::default();
    let mut drafts = Vec::new();
    let mut only_shown = Vec::new();
    for port in &module.ports {
        drafts.push(port_draft(port, &mut nets));
    }
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut taken: BTreeSet<String> = module.cells.iter().map(|cell| cell.name.clone()).collect();
    for cell in &module.cells {
        if cell.is_module() {
            drafts.push(module_draft(cell, homes, &mut nets)?);
            continue;
        }
        let look = cell_look(cell);
        let name = loop {
            let count = counts.entry(look.word).or_default();
            *count += 1;
            let name = format!("{}{count}", look.word);
            if taken.insert(name.clone()) {
                break name;
            }
        };
        if look.verilog.is_none() {
            only_shown.push(format!("{name} ({})", look.title));
        }
        drafts.push(cell_draft(cell, &look, name, library, &mut nets)?);
    }
    for (label, number) in &nets.numbers {
        let whole = label.split('[').next().unwrap_or(label);
        if let Some(net) = nets.list.get_mut(*number) {
            net.shown = module.named.contains(whole);
        }
    }

    let parts: Vec<Part> = drafts.iter().map(|draft| draft.part.clone()).collect();
    let placed = place(&parts, &nets.list);
    let labels: BTreeMap<usize, &str> =
        nets.numbers.iter().map(|(l, n)| (*n, l.as_str())).collect();
    let label = |net: usize| labels.get(&net).copied().unwrap_or_default();
    let mut sheet = Schematic::default();
    sheet.props.set(DRAWN_FROM, path);
    let point = |(x, y): place::At| Point::new(x as f64, y as f64);
    for (net, a, b) in &placed.wires {
        let mut props = Properties::default();
        props.set("lab", label(*net));
        sheet.wires.push(Wire {
            a: point(*a),
            b: point(*b),
            props,
        });
    }
    let mut names = Vec::new();
    for (at, (part, pin)) in placed.named.iter().enumerate() {
        let (Some(draft), Some((x, y))) = (drafts.get(*part), placed.at.get(*part)) else {
            continue;
        };
        let Some(pin) = draft.part.pins.get(*pin) else {
            continue;
        };
        let mut props = Properties::default();
        props.set("name", format!("l{}", at + 1));
        props.set("lab", label(pin.net));
        let at = (x + pin.at.0, y + pin.at.1);
        names.push(instance(
            "devices/lab_pin.sym",
            point(at),
            pin.side != Side::In,
            props,
            None,
        ));
    }
    for (draft, at) in drafts.into_iter().zip(&placed.at) {
        sheet.instances.push(Instance {
            pos: point(*at),
            ..draft.instance
        });
    }
    sheet.instances.append(&mut names);
    Ok(Drawn { sheet, only_shown })
}

fn instance(
    symbol: &str,
    pos: Point,
    flip: bool,
    props: Properties,
    embedded_symbol: Option<Symbol>,
) -> Instance {
    Instance {
        symbol: symbol.to_owned(),
        pos,
        rot: Rotation::default(),
        flip,
        props,
        raw_text: None,
        embedded_symbol,
        label_offsets: BTreeMap::new(),
        hidden_labels: BTreeSet::new(),
    }
}

/// A port of the module: a port symbol with its name.
fn port_draft(port: &RtlPin, nets: &mut Nets) -> Draft {
    let label = port.label().unwrap_or_else(|| port.name.clone());
    let net = nets.number(&label);
    let width = nets.list.get(net).map_or(0, |net| net.width);
    let (symbol, side, stand) = match port.dir {
        PortDir::In => ("devices/ipin.sym", Side::Out, Stand::First),
        PortDir::Out => ("devices/opin.sym", Side::In, Stand::Last),
        PortDir::InOut => ("devices/iopin.sym", Side::Other, Stand::Last),
    };
    let mut props = Properties::default();
    props.set("name", format!("p_{}", port.name));
    props.set("lab", label);
    let out = 34 + width;
    Draft {
        instance: instance(symbol, Point::default(), false, props, None),
        part: Part {
            left: if stand == Stand::First { -out } else { 0 },
            right: if stand == Stand::First { 0 } else { out },
            top: -HALF_ROW,
            bottom: HALF_ROW,
            pins: vec![Pin {
                net,
                side,
                at: (0, 0),
            }],
            holds: false,
            stand,
        },
    }
}

fn whole(value: f64) -> i64 {
    ceil(value.abs()) * if value < 0.0 { -1 } else { 1 }
}

/// The outline of `symbol`, texts included, with its pins on `nets`.
fn part_of(symbol: &Symbol, label: impl Fn(usize) -> Option<String>, nets: &mut Nets) -> Part {
    let mut part = Part {
        left: -STUB,
        right: STUB,
        top: -2 * HALF_ROW,
        bottom: 2 * HALF_ROW,
        pins: Vec::new(),
        holds: false,
        stand: Stand::Between,
    };
    let mut reach = |x: f64, y: f64| {
        part.left = part.left.min(whole(x));
        part.right = part.right.max(whole(x));
        part.top = part.top.min(whole(y));
        part.bottom = part.bottom.max(whole(y));
    };
    for pin in &symbol.pins {
        reach(pin.pos.x, pin.pos.y);
    }
    for line in &symbol.graphics.lines {
        reach(line.a.x, line.a.y);
        reach(line.b.x, line.b.y);
    }
    for rect in &symbol.graphics.rects {
        reach(rect.a.x, rect.a.y);
        reach(rect.b.x, rect.b.y);
    }
    let middle = f64::from(i32::try_from((part.left + part.right) / 2).unwrap_or(0));
    for (i, pin) in symbol.pins.iter().enumerate() {
        let Some(label) = label(i) else { continue };
        let side = match pin.dir {
            lunarschem_core::PinDirection::In if pin.pos.x < middle => Side::In,
            lunarschem_core::PinDirection::Out if pin.pos.x > middle => Side::Out,
            _ => Side::Other,
        };
        part.pins.push(Pin {
            net: nets.number(&label),
            side,
            at: (whole(pin.pos.x), whole(pin.pos.y)),
        });
    }
    part
}

fn place_props(props: &mut Properties, cell: &RtlCell) {
    if let Some((path, line)) = &cell.place {
        props.set("hdl_src", format!("{path}:{line}"));
    }
}

/// A module in the module: the block symbol that "Make Symbol" makes.
fn module_draft(
    cell: &RtlCell,
    homes: &BTreeMap<&str, &str>,
    nets: &mut Nets,
) -> Result<Draft, EngineError> {
    let source = homes.get(cell.kind.as_str()).copied().unwrap_or_default();
    let module = HdlModule {
        name: cell.kind.clone(),
        language: HdlLanguage::from_path(source).unwrap_or(HdlLanguage::Verilog),
        ports: cell
            .pins
            .iter()
            .map(|pin| HdlPort {
                name: pin.name.clone(),
                dir: pin.dir,
                ty: String::new(),
                range_text: pin
                    .range
                    .map(|range| format!("{}:{}", range.left, range.right)),
                range: pin.range,
                is_logic: true,
            })
            .collect(),
        params: cell
            .params
            .iter()
            .map(|(name, digits)| HdlParam {
                name: name.clone(),
                default: parameter(digits),
            })
            .collect(),
        line: cell.place.as_ref().map_or(1, |(_, line)| *line),
        is_testbench_like: false,
    };
    let lsym = generate_hdl_lsym(&module, &[source], &[])?;
    let symbol = lunarschem_format::parse_symbol(&lsym)?;
    let label = |i: usize| {
        let name = symbol.pins.get(i)?.name.split('[').next()?.to_owned();
        cell.pin(&name)?.label()
    };
    let mut part = part_of(&symbol, label, nets);
    // Its name stands above and the module's name below.
    part.top -= 20;
    part.bottom += 20;
    part.holds = true;
    hide_clocks(&part, cell, &symbol, nets);
    let mut props = Properties::default();
    props.set("name", cell.name.clone());
    for param in &module.params {
        props.set(param.name.clone(), param.default.clone());
    }
    place_props(&mut props, cell);
    let file = hdl_symbol_file_name(&cell.kind);
    Ok(Draft {
        instance: instance(&file, Point::default(), false, props, Some(symbol)),
        part,
    })
}

/// A parameter's digits as a number when it is one of 32 bits, which is how a plain number comes.
fn parameter(digits: &str) -> String {
    if digits.len() == 32
        && let Ok(value) = u32::from_str_radix(digits, 2)
    {
        return value.cast_signed().to_string();
    }
    if !digits.is_empty() && digits.chars().all(|c| "01xz".contains(c)) {
        return lunarschem_hdl::verilog_constant(digits);
    }
    format!("\"{digits}\"")
}

/// Clocks and resets go everywhere: they are named, and not wired.
fn hide_clocks(part: &Part, cell: &RtlCell, symbol: &Symbol, nets: &mut Nets) {
    for pin in &part.pins {
        // A pin without a net is not in `part`.
        let mut drawn = symbol.pins.iter();
        let Some(drawn) = drawn.find(|d| (whole(d.pos.x), whole(d.pos.y)) == pin.at) else {
            continue;
        };
        let name = drawn.name.to_ascii_lowercase();
        let clock = if cell.is_module() {
            ["clk", "clock", "rst", "reset"]
                .iter()
                .any(|word| name.contains(word))
        } else {
            matches!(name.as_str(), "clk" | "arst" | "srst")
        };
        if clock
            && drawn.dir == lunarschem_core::PinDirection::In
            && let Some(net) = nets.list.get_mut(pin.net)
        {
            net.named = true;
        }
    }
}

/// An operation or a register.
fn cell_draft(
    cell: &RtlCell,
    look: &CellLook,
    name: String,
    library: &dyn SymbolResolver,
    nets: &mut Nets,
) -> Result<Draft, EngineError> {
    let pin_name = |pin: &RtlPin| match pin.width {
        1 => pin.name.clone(),
        width => format!("{}[{}:0]", pin.name, width - 1),
    };
    let own: Vec<&RtlPin> = look.pins().filter_map(|at| cell.pins.get(at)).collect();
    let gate = look.gate.and_then(|gate| library.resolve_symbol(gate));
    let gate = gate.filter(|gate| gate.pins.len() == own.len());
    let mut symbol = match gate {
        Some(gate) => {
            let mut symbol = Symbol {
                pins: gate.pins.clone(),
                graphics: gate.graphics.clone(),
                ..Symbol::default()
            };
            symbol.graphics.texts.clear();
            for (drawn, pin) in symbol.pins.iter_mut().zip(&own) {
                drawn.name = pin_name(pin);
            }
            symbol
        }
        None => lunarschem_format::parse_symbol(&boxed(cell, look, &pin_name))?,
    };
    symbol.props.set("type", "primitive");
    symbol.props.set("template", "name=u1");
    let what = format!("{} from Verilog", look.word);
    symbol.props.set("description", what);
    if let Some(verilog) = &look.verilog {
        symbol.props.set("verilog_primitive", "true");
        symbol.props.set("verilog_format", verilog.clone());
    }
    let label = |i: usize| own.get(i)?.label();
    let mut part = part_of(&symbol, label, nets);
    part.holds = look.holds;
    hide_clocks(&part, cell, &symbol, nets);
    let mut props = Properties::default();
    props.set("name", name);
    place_props(&mut props, cell);
    let file = format!("rtl/{}.sym", look.word);
    Ok(Draft {
        instance: instance(&file, Point::default(), false, props, Some(symbol)),
        part,
    })
}

/// A box with the operation in it, a row for each input and the constants written in their rows.
/// `text` for between quotes: a name in Verilog can have any character in it.
fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn boxed(cell: &RtlCell, look: &CellLook, pin_name: &dyn Fn(&RtlPin) -> String) -> String {
    let font = text_font_size(TEXT, TEXT);
    let width = |text: &str| text_width(text, TEXT);
    let texts = look
        .left
        .iter()
        .map(|row| width(&row.text))
        .max()
        .unwrap_or(0);
    // The texts of the rows are on the left, the title is behind them.
    let inside = texts + width(&look.title) + 3 * 8;
    let half = (inside / 2).max(STUB);
    let half = (half + 9) / 10 * 10;
    let rows = look.left.len().max(look.right.len()).max(1);
    let row_y = |at: usize, of: usize| {
        let (at, of) = (
            i64::try_from(at).unwrap_or(0),
            i64::try_from(of).unwrap_or(1),
        );
        (2 * at - (of - 1)) * HALF_ROW
    };
    let tall = i64::try_from(rows).unwrap_or(1) * HALF_ROW + HALF_ROW;
    let tall = tall.max(2 * HALF_ROW);
    let mut out = String::from("(lunarschem_sym\n  (version 1)\n");
    let mut line = |x0: i64, y0: i64, x1: i64, y1: i64| {
        let _ = writeln!(
            out,
            "  (line (layer symbol_body) (from {x0} {y0}) (to {x1} {y1}))"
        );
    };
    for (at, row) in look.left.iter().enumerate() {
        let y = row_y(at, look.left.len());
        if row.pin.is_some() {
            line(-half - STUB, y, -half, y);
        }
        if row.text == "clk" {
            line(-half, y - 6, -half + 8, y);
            line(-half + 8, y, -half, y + 6);
        }
    }
    for at in 0..look.right.len() {
        let y = row_y(at, look.right.len());
        line(half, y, half + STUB, y);
    }
    if look.word == "mux" {
        // Narrower where the chosen value comes out.
        line(-half, -tall, half, -tall + HALF_ROW);
        line(half, -tall + HALF_ROW, half, tall - HALF_ROW);
        line(half, tall - HALF_ROW, -half, tall);
        line(-half, tall, -half, -tall);
    } else {
        let _ = writeln!(
            out,
            "  (rect (layer symbol_body) (from {} {}) (to {half} {tall}))",
            -half, -tall
        );
    }
    let mut pin = |at: usize, dir: &str, x: i64, y: i64| {
        if let Some(pin) = cell.pins.get(at) {
            let _ = writeln!(
                out,
                "  (pin \"{}\" (dir {dir}) (at {x} {y}) (size 2.5 2.5))",
                quoted(&pin_name(pin))
            );
        }
    };
    for (at, row) in look.left.iter().enumerate() {
        if let Some(cell_pin) = row.pin {
            pin(cell_pin, "in", -half - STUB, row_y(at, look.left.len()));
        }
    }
    for (at, cell_pin) in look.right.iter().enumerate() {
        pin(*cell_pin, "out", half + STUB, row_y(at, look.right.len()));
    }
    let mut text = |text: &str, x: i64, y: i64| {
        if !text.is_empty() {
            let text = quoted(text);
            let _ = writeln!(
                out,
                "  (text \"{text}\" (layer text) (at {x} {}) (rot 0) (flip false) (scale {TEXT} {TEXT}))",
                y - ceil(font / 2.0)
            );
        }
    };
    for (at, row) in look.left.iter().enumerate() {
        let shown = if row.text == "clk" { "" } else { &row.text };
        text(shown, -half + 6, row_y(at, look.left.len()));
    }
    let free = half - 6 - width(&look.title);
    let title_y = if look.holds { -tall + HALF_ROW } else { 0 };
    let middle = if texts == 0 {
        -width(&look.title) / 2
    } else {
        free
    };
    text(&look.title, middle, title_y);
    out.push_str(")\n");
    out
}
