// SPDX-License-Identifier: GPL-3.0-or-later
//! A module as its parts and the nets between them, read from the JSON netlist that Yosys writes, to
//! draw a schematic from.
//!
//! Yosys numbers bits. Here each connection is words again: `count[7:0]`, `done, count[3]` or `4'd5`.

mod look;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

pub use look::{CellLook, LookRow, cell_look};

use crate::{BitRange, HdlError, PortDir};

/// Most parts of a module that can be drawn: more is no schematic to read.
pub const MAX_RTL_CELLS: usize = 400;
/// Notes of Yosys, printing and checks: they are in no circuit.
const NO_PARTS: [&str; 7] = [
    "$scopeinfo",
    "$print",
    "$check",
    "$assert",
    "$assume",
    "$cover",
    "$specify2",
];
/// Most bits followed.
const MAX_BITS: usize = 1 << 20;

/// A stretch of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RtlPiece {
    /// A net, or the bits of it from the left number to the right one.
    Net {
        name: String,
        bits: Option<BitRange>,
    },
    /// Digits `0`, `1`, `x` and `z`, the highest bit first.
    Constant(String),
}

/// A port of the module or a pin of a part, with what is connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtlPin {
    pub name: String,
    pub dir: PortDir,
    pub width: usize,
    /// The range of a port that is a bus.
    pub range: Option<BitRange>,
    /// From the highest bit to the lowest.
    pub pieces: Vec<RtlPiece>,
}

impl RtlPin {
    /// What is connected, as a label names it: `a`, `a[3:0]` or `a,b[1]`. `None` with a constant in it.
    #[must_use]
    pub fn label(&self) -> Option<String> {
        let names: Option<Vec<String>> = self
            .pieces
            .iter()
            .map(|piece| match piece {
                RtlPiece::Net { name, bits: None } => Some(name.clone()),
                RtlPiece::Net {
                    name,
                    bits: Some(b),
                } if b.left == b.right => Some(format!("{name}[{}]", b.left)),
                RtlPiece::Net {
                    name,
                    bits: Some(b),
                } => Some(format!("{name}[{}:{}]", b.left, b.right)),
                RtlPiece::Constant(_) => None,
            })
            .collect();
        names
            .filter(|names| !names.is_empty())
            .map(|names| names.join(","))
    }

    /// The digits when all of it is a constant.
    #[must_use]
    pub fn constant(&self) -> Option<&str> {
        match self.pieces.as_slice() {
            [RtlPiece::Constant(digits)] => Some(digits),
            _ => None,
        }
    }
}

/// A part of the module: an operation, a register or another module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtlCell {
    pub name: String,
    /// The name of the module, or of the operation as Yosys has it, such as `$add`.
    pub kind: String,
    /// For an operation, its widths and polarities in digits; for a module, the parameters given.
    pub params: BTreeMap<String, String>,
    /// The source and line it comes from.
    pub place: Option<(String, u32)>,
    pub pins: Vec<RtlPin>,
    /// What a register starts with.
    pub init: Option<String>,
}

impl RtlCell {
    #[must_use]
    pub fn is_module(&self) -> bool {
        !self.kind.starts_with('$')
    }

    #[must_use]
    pub fn pin(&self, name: &str) -> Option<&RtlPin> {
        self.pins.iter().find(|pin| pin.name == name)
    }

    /// Whether the parameter `name` is not zero.
    #[must_use]
    pub fn is_on(&self, name: &str) -> bool {
        self.params.get(name).is_some_and(|v| v.contains('1'))
    }
}

/// A module as its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtlModule {
    pub name: String,
    pub ports: Vec<RtlPin>,
    pub cells: Vec<RtlCell>,
    /// Nets that have a name in the source.
    pub named: BTreeSet<String>,
}

/// Digits as Verilog writes them: `4'd5`, or in binary when a bit is not known.
#[must_use]
pub fn verilog_constant(digits: &str) -> String {
    let width = digits.len();
    match u64::from_str_radix(digits, 2) {
        Ok(value) if value < 1024 => format!("{width}'d{value}"),
        Ok(value) => format!("{width}'h{value:x}"),
        Err(_) => format!("{width}'b{digits}"),
    }
}

fn bad(what: &str) -> HdlError {
    HdlError::Invalid(format!("what Yosys wrote cannot be read: {what}"))
}

/// A name that Verilog and a label both take.
fn plain(name: &str) -> String {
    let name = name.strip_prefix('\\').unwrap_or(name);
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if !out.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        out.insert(0, '_');
    }
    out
}

/// A bit of the JSON: a number, or a constant.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bit {
    Net(u64),
    Digit(char),
}

fn bits(value: &Value) -> Result<Vec<Bit>, HdlError> {
    let list = value.as_array().ok_or_else(|| bad("no list of bits"))?;
    list.iter()
        .map(|bit| match (bit.as_u64(), bit.as_str()) {
            (Some(number), _) => Ok(Bit::Net(number)),
            (_, Some(digit @ ("0" | "1" | "x" | "z"))) => {
                Ok(Bit::Digit(digit.chars().next().unwrap_or('x')))
            }
            _ => Err(bad("an unknown kind of bit")),
        })
        .collect()
}

/// A net with a name: what its bits are called.
struct Named {
    name: String,
    width: i64,
    /// The number of the lowest bit.
    offset: i64,
    /// The highest bit has the lowest number, as in `[0:7]`.
    upto: bool,
    /// Better names first.
    rank: (bool, bool, i64, bool, std::cmp::Reverse<usize>),
}

impl Named {
    /// What the bit at `place`, from the lowest, is called.
    const fn number(&self, place: i64) -> i64 {
        if self.upto {
            self.offset + self.width - 1 - place
        } else {
            self.offset + place
        }
    }

    const fn is_bus(&self) -> bool {
        self.width > 1 || self.offset != 0
    }

    const fn range(&self) -> Option<BitRange> {
        if self.is_bus() {
            Some(BitRange {
                left: self.number(self.width - 1),
                right: self.number(0),
            })
        } else {
            None
        }
    }
}

struct Names {
    nets: Vec<Named>,
    /// The net that names a bit, and the bit's place in it.
    of: HashMap<u64, (usize, i64)>,
}

impl Names {
    fn read(module: &Value) -> Result<Self, HdlError> {
        let empty = serde_json::Map::new();
        let ports = module["ports"].as_object().unwrap_or(&empty);
        let listed = module["netnames"].as_object().unwrap_or(&empty);
        let mut nets = Vec::new();
        let mut taken = BTreeSet::new();
        let mut all: Vec<(Vec<Bit>, usize)> = Vec::new();
        let mut count = 0usize;
        let mut hidden = 0usize;
        // Names of the source first, so that a made up one never takes theirs.
        let mut order: Vec<(&String, &Value)> = listed.iter().collect();
        order.sort_by_key(|(_, net)| net["hide_name"] == 1);
        for (name, net) in order {
            let bits = bits(&net["bits"])?;
            count = count.saturating_add(bits.len());
            if count > MAX_BITS {
                return Err(HdlError::TooLarge(
                    "the module has too many bits".to_owned(),
                ));
            }
            let public = net["hide_name"] != 1;
            let mut called = plain(name);
            if !public {
                hidden += 1;
                called = format!("n{hidden}");
            }
            while !taken.insert(called.clone()) {
                called.push('_');
            }
            let dir = ports.get(name).and_then(|port| port["direction"].as_str());
            let width = i64::try_from(bits.len()).unwrap_or(i64::MAX);
            nets.push(Named {
                rank: (
                    dir.is_some_and(|dir| dir != "output"),
                    public,
                    width,
                    dir.is_some(),
                    std::cmp::Reverse(called.len()),
                ),
                name: called,
                width,
                offset: net["offset"].as_i64().unwrap_or(0),
                upto: net["upto"] == 1,
            });
            all.push((bits, nets.len() - 1));
        }
        let mut of: HashMap<u64, (usize, i64)> = HashMap::new();
        for (bits, net) in all {
            for (place, bit) in (0i64..).zip(bits) {
                let Bit::Net(number) = bit else { continue };
                let rank = |at: usize| nets.get(at).map(|n: &Named| n.rank);
                let better = of
                    .get(&number)
                    .is_none_or(|(old, _)| rank(net) > rank(*old));
                if better {
                    of.insert(number, (net, place));
                }
            }
        }
        Ok(Self { nets, of })
    }

    /// The words for `bits`, given from the lowest to the highest.
    fn pieces(&self, bits: &[Bit]) -> Vec<RtlPiece> {
        let mut out: Vec<RtlPiece> = Vec::new();
        let mut last: Option<(usize, i64)> = None;
        for bit in bits.iter().rev() {
            match bit {
                Bit::Digit(digit) => {
                    last = None;
                    if let Some(RtlPiece::Constant(digits)) = out.last_mut() {
                        digits.push(*digit);
                    } else {
                        out.push(RtlPiece::Constant(digit.to_string()));
                    }
                }
                Bit::Net(number) => {
                    let Some(&(net, place)) = self.of.get(number) else {
                        last = None;
                        out.push(RtlPiece::Net {
                            name: format!("unnamed{number}"),
                            bits: None,
                        });
                        continue;
                    };
                    let Some(named) = self.nets.get(net) else {
                        continue;
                    };
                    let at = named.number(place);
                    let follows = last == Some((net, place + 1));
                    last = Some((net, place));
                    if let (
                        true,
                        Some(RtlPiece::Net {
                            bits: Some(bits), ..
                        }),
                    ) = (follows, out.last_mut())
                    {
                        bits.right = at;
                        continue;
                    }
                    out.push(RtlPiece::Net {
                        name: named.name.clone(),
                        bits: named.is_bus().then_some(BitRange {
                            left: at,
                            right: at,
                        }),
                    });
                }
            }
        }
        out
    }
}

fn digits(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// `rtl/timer.v:9.3-12.32|...`: the first file, line and column.
fn position(attributes: &Value) -> Option<(String, u32, u32)> {
    let first = attributes["src"].as_str()?.split('|').next()?;
    let (path, at) = first.rsplit_once(':')?;
    let (line, column) = at.split('-').next()?.split_once('.')?;
    Some((path.to_owned(), line.parse().ok()?, column.parse().ok()?))
}

fn place(attributes: &Value) -> Option<(String, u32)> {
    position(attributes).map(|(path, line, _)| (path, line))
}

fn dir(value: &Value) -> PortDir {
    match value.as_str() {
        Some("input") => PortDir::In,
        Some("output") => PortDir::Out,
        _ => PortDir::InOut,
    }
}

/// The module `top` of the JSON netlist `text`.
///
/// # Errors
/// The text is no such netlist, has no module `top`, or the module is too large to draw.
pub fn read_rtl(text: &str, top: &str) -> Result<RtlModule, HdlError> {
    let json: Value = serde_json::from_str(text).map_err(|e| bad(&e.to_string()))?;
    let modules = json["modules"]
        .as_object()
        .ok_or_else(|| bad("it has no modules"))?;
    let module = modules
        .get(top)
        .ok_or_else(|| bad(&format!("it has no module {top}")))?;
    let names = Names::read(module)?;
    let empty = serde_json::Map::new();

    // What the registers start with, by the bits they drive.
    let mut starts: HashMap<u64, char> = HashMap::new();
    for net in module["netnames"].as_object().unwrap_or(&empty).values() {
        let Some(init) = net["attributes"]["init"].as_str() else {
            continue;
        };
        for (bit, digit) in bits(&net["bits"])?.into_iter().zip(init.chars().rev()) {
            if let Bit::Net(number) = bit {
                starts.insert(number, digit);
            }
        }
    }

    let mut ports = Vec::new();
    let mut listed: Vec<(&String, &Value)> = module["ports"]
        .as_object()
        .unwrap_or(&empty)
        .iter()
        .collect();
    listed.sort_by_key(|(name, _)| position(&module["netnames"][name.as_str()]["attributes"]));
    for (name, port) in listed {
        let bits = bits(&port["bits"])?;
        let own = names.nets.iter().find(|net| net.name == plain(name));
        ports.push(RtlPin {
            name: plain(name),
            dir: dir(&port["direction"]),
            width: bits.len(),
            range: own.and_then(Named::range),
            pieces: names.pieces(&bits),
        });
    }

    let listed = module["cells"].as_object().unwrap_or(&empty);
    let drawn = |cell: &&Value| !NO_PARTS.contains(&cell["type"].as_str().unwrap_or_default());
    let count = listed.values().filter(drawn).count();
    if count > MAX_RTL_CELLS {
        return Err(HdlError::TooLarge(format!(
            "{top} has {count} parts, which is too many to read in one schematic (at most {MAX_RTL_CELLS}). Draw one of the modules in it"
        )));
    }
    let mut cells = Vec::with_capacity(count);
    for (name, cell) in listed.iter().filter(|(_, cell)| drawn(cell)) {
        cells.push(read_cell(name, cell, modules, &names, &starts)?);
    }
    // In the order of the source.
    cells.sort_by(|a: &RtlCell, b| a.place.cmp(&b.place));
    join_pieces(&mut ports, &mut cells, &names);
    let named = names.nets.iter().filter(|net| net.rank.1);
    Ok(RtlModule {
        name: top.to_owned(),
        ports,
        cells,
        named: named.map(|net| net.name.clone()).collect(),
    })
}

/// The kind of a part that puts several nets and constants together, or gives a net another name.
pub(crate) const JOIN: &str = "$join";

/// A label can name nets, but no constants, and one net has one name. Where more is needed a part is
/// put in: before an input with constants, and where an output port is a net of another name.
fn join_pieces(ports: &mut [RtlPin], cells: &mut Vec<RtlCell>, names: &Names) {
    let mut joins = Vec::new();
    let mut join = |place: Option<(String, u32)>, pieces: Vec<RtlPiece>, out: RtlPiece| {
        let width = pieces.iter().map(piece_width).sum();
        let pin = |name: String, dir, width, piece| RtlPin {
            name,
            dir,
            width,
            range: None,
            pieces: vec![piece],
        };
        let inputs = pieces.into_iter().enumerate();
        let inputs = inputs.map(|(i, p)| pin(format!("A{i}"), PortDir::In, piece_width(&p), p));
        let mut pins: Vec<RtlPin> = inputs.collect();
        pins.push(pin("Y".to_owned(), PortDir::Out, width, out));
        joins.push(RtlCell {
            name: format!("join{}", joins.len() + 1),
            kind: JOIN.to_owned(),
            params: BTreeMap::new(),
            place,
            pins,
            init: None,
        });
    };
    let mut made = 0usize;
    for cell in cells.iter_mut() {
        let (module, place) = (cell.is_module(), cell.place.clone());
        for pin in cell.pins.iter_mut().filter(|pin| pin.dir != PortDir::Out) {
            // An operation writes a constant in itself.
            if pin.label().is_some() || (pin.constant().is_some() && !module) {
                continue;
            }
            made += 1;
            while names.nets.iter().any(|net| net.name == format!("j{made}")) {
                made += 1;
            }
            let left = i64::try_from(pin.width).unwrap_or(1) - 1;
            let net = RtlPiece::Net {
                name: format!("j{made}"),
                bits: (pin.width > 1).then_some(BitRange { left, right: 0 }),
            };
            let pieces = std::mem::replace(&mut pin.pieces, vec![net.clone()]);
            join(place.clone(), pieces, net);
        }
    }
    for port in ports.iter_mut().filter(|port| port.dir != PortDir::In) {
        let whole = RtlPiece::Net {
            name: port.name.clone(),
            bits: port.range,
        };
        let step = |range: BitRange, by: usize| {
            let by = i64::try_from(by).unwrap_or(0);
            if range.left >= range.right {
                range.left - by
            } else {
                range.left + by
            }
        };
        let mut before = 0usize;
        for piece in std::mem::replace(&mut port.pieces, vec![whole]) {
            let width = piece_width(&piece);
            let last = before + width - 1;
            let out = RtlPiece::Net {
                name: port.name.clone(),
                bits: port.range.map(|range| BitRange {
                    left: step(range, before),
                    right: step(range, last),
                }),
            };
            // A bit of the port can also be another bit of it, as in a number with its sign repeated.
            if piece != out {
                join(None, vec![piece], out);
            }
            before += width;
        }
    }
    cells.append(&mut joins);
}

fn piece_width(piece: &RtlPiece) -> usize {
    match piece {
        RtlPiece::Net { bits: None, .. } => 1,
        RtlPiece::Net { bits: Some(b), .. } => usize::try_from(b.width()).unwrap_or(1),
        RtlPiece::Constant(digits) => digits.len(),
    }
}

fn read_cell(
    name: &str,
    cell: &Value,
    modules: &serde_json::Map<String, Value>,
    names: &Names,
    starts: &HashMap<u64, char>,
) -> Result<RtlCell, HdlError> {
    let kind = cell["type"]
        .as_str()
        .ok_or_else(|| bad("a part without a type"))?;
    // A module with parameters given is a copy of its own, which knows its first name.
    let own = modules.get(kind);
    let first = own.and_then(|module| module["attributes"]["hdlname"].as_str());
    let values = match own {
        Some(module) if first.is_some() => &module["parameter_default_values"],
        _ => &cell["parameters"],
    };
    let params = values.as_object().into_iter().flatten();
    let mut pins = Vec::new();
    let mut init = String::new();
    for (pin, connected) in cell["connections"].as_object().into_iter().flatten() {
        let bits = bits(connected)?;
        if pin == "Q" {
            let start = bits.iter().rev().map(|bit| match bit {
                Bit::Net(number) => starts.get(number).copied().unwrap_or('x'),
                Bit::Digit(_) => 'x',
            });
            init = start.collect();
        }
        if bits.is_empty() {
            continue;
        }
        // Of a module that no file has, what is connected tells how wide the port is.
        let unknown = Value::Null;
        let port = match own {
            Some(module) => Some(&module["netnames"][pin]),
            None => (!kind.starts_with('$')).then_some(&unknown),
        };
        let range = port.map(|net| Named {
            name: String::new(),
            width: i64::try_from(bits.len()).unwrap_or(i64::MAX),
            offset: net["offset"].as_i64().unwrap_or(0),
            upto: net["upto"] == 1,
            rank: (false, false, 0, false, std::cmp::Reverse(0)),
        });
        pins.push(RtlPin {
            name: pin.clone(),
            dir: dir(&cell["port_directions"][pin]),
            width: bits.len(),
            range: range.and_then(|net| net.range()),
            pieces: names.pieces(&bits),
        });
    }
    Ok(RtlCell {
        name: plain(name),
        kind: first.unwrap_or(kind).to_owned(),
        params: params
            .map(|(name, value)| (name.clone(), digits(value)))
            .collect(),
        place: place(&cell["attributes"]),
        pins,
        init: init.contains(['0', '1']).then_some(init),
    })
}

#[cfg(test)]
mod tests;
