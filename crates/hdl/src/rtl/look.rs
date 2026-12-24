// SPDX-License-Identifier: GPL-3.0-or-later
//! How an operation or register of a netlist looks as a part, and what it is in Verilog.
//!
//! A constant that goes into an operation is written in it, so `count + 1` is one box with one wire.

use super::{RtlCell, RtlPin, verilog_constant};
use crate::PortDir;

/// A line on the left side of a part: a pin, a text, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookRow {
    pub text: String,
    /// The pin of the cell.
    pub pin: Option<usize>,
}

/// A part that is not a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellLook {
    /// A short word that names such parts, such as `add`.
    pub word: &'static str,
    /// What stands in the middle.
    pub title: String,
    /// A symbol of the library that looks the same, when no input is a constant.
    pub gate: Option<&'static str>,
    pub left: Vec<LookRow>,
    /// The pins on the right.
    pub right: Vec<usize>,
    /// It holds its value until a clock or a latch lets a new one in.
    pub holds: bool,
    /// Its Verilog, in which `@#0` is the first pin of `left` and `right` together. `None` for a part that
    /// can only be shown.
    pub verilog: Option<String>,
}

impl CellLook {
    /// The pins of the cell in the order the Verilog counts them.
    pub fn pins(&self) -> impl Iterator<Item = usize> + '_ {
        let left = self.left.iter().filter_map(|row| row.pin);
        left.chain(self.right.iter().copied())
    }
}

/// Collects the pins while the Verilog is put together.
struct Sketch<'a> {
    cell: &'a RtlCell,
    left: Vec<LookRow>,
}

impl Sketch<'_> {
    /// Add the input `name` on the left, and return what stands for it in Verilog.
    fn input(&mut self, name: &str, text: &str) -> String {
        let at = self.cell.pins.iter().position(|pin| pin.name == name);
        let pin = at.and_then(|at| self.cell.pins.get(at));
        match (pin.and_then(RtlPin::constant), at) {
            (Some(digits), _) => {
                let value = verilog_constant(digits);
                let short = match value.split_once("'d") {
                    Some((_, number)) => number,
                    None if digits.chars().all(|c| c == 'x') => "x",
                    None => value.as_str(),
                };
                let text = if text.is_empty() {
                    short.to_owned()
                } else {
                    format!("{text} = {short}")
                };
                self.left.push(LookRow { text, pin: None });
                value
            }
            (None, Some(at)) => {
                let before = self.left.iter().filter(|row| row.pin.is_some()).count();
                self.left.push(LookRow {
                    text: text.to_owned(),
                    pin: Some(at),
                });
                format!(" @#{before} ")
            }
            // Not connected.
            (None, None) => "1'bx".to_owned(),
        }
    }

    /// Input `A` or `B` of an operation, signed when the operation is.
    fn operand(&mut self, name: &str) -> String {
        let plain = self.input(name, "");
        if self.cell.is_on("A_SIGNED") && self.cell.is_on("B_SIGNED") {
            format!("$signed({plain})")
        } else {
            plain
        }
    }
}

/// The word, sign and library gate of an operation on two values.
fn binary(kind: &str) -> Option<(&'static str, &'static str, Option<&'static str>)> {
    Some(match kind {
        "$and" => ("and", "&", Some("digital/and2.sym")),
        "$or" => ("or", "|", Some("digital/or2.sym")),
        "$xor" => ("xor", "^", Some("digital/xor2.sym")),
        "$xnor" => ("xnor", "~^", None),
        "$logic_and" => ("and", "&&", Some("digital/and2.sym")),
        "$logic_or" => ("or", "||", Some("digital/or2.sym")),
        "$add" => ("add", "+", None),
        "$sub" => ("sub", "-", None),
        "$mul" => ("mul", "*", None),
        "$div" => ("div", "/", None),
        "$mod" => ("mod", "%", None),
        "$pow" => ("pow", "**", None),
        "$eq" => ("eq", "==", None),
        "$ne" => ("ne", "!=", None),
        "$eqx" => ("eqx", "===", None),
        "$nex" => ("nex", "!==", None),
        "$lt" => ("lt", "<", None),
        "$le" => ("le", "<=", None),
        "$gt" => ("gt", ">", None),
        "$ge" => ("ge", ">=", None),
        "$shl" => ("shl", "<<", None),
        "$shr" => ("shr", ">>", None),
        "$sshl" => ("shl", "<<<", None),
        "$sshr" => ("shr", ">>>", None),
        _ => return None,
    })
}

/// The word and sign of an operation on one value.
fn unary(kind: &str) -> Option<(&'static str, &'static str, Option<&'static str>)> {
    Some(match kind {
        "$not" => ("not", "~", Some("digital/not.sym")),
        "$logic_not" => ("not", "!", Some("digital/not.sym")),
        "$pos" | "$buf" => ("buf", "", None),
        "$neg" => ("neg", "-", None),
        "$reduce_and" => ("all", "&", None),
        "$reduce_or" | "$reduce_bool" => ("any", "|", None),
        "$reduce_xor" => ("parity", "^", None),
        "$reduce_xnor" => ("parity", "~^", None),
        _ => return None,
    })
}

/// How `cell`, which is no module, is drawn.
#[must_use]
pub fn cell_look(cell: &RtlCell) -> CellLook {
    let mut sketch = Sketch {
        cell,
        left: Vec::new(),
    };
    let known = operation(&mut sketch)
        .or_else(|| joined(&mut sketch))
        .or_else(|| choice(&mut sketch))
        .or_else(|| register(&mut sketch));
    let outputs = |cell: &RtlCell| -> Vec<usize> {
        let pins = cell.pins.iter().enumerate();
        pins.filter(|(_, pin)| pin.dir == PortDir::Out)
            .map(|(at, _)| at)
            .collect()
    };
    let right = outputs(cell);
    if let Some((word, title, gate, holds, verilog)) = known {
        let gate = gate.filter(|_| sketch.left.iter().all(|row| row.pin.is_some()));
        // The output is the pin after those on the left.
        let output = sketch.left.iter().filter(|row| row.pin.is_some()).count();
        return CellLook {
            word,
            title,
            gate,
            verilog: Some(verilog.replace("@OUT", &format!("@#{output}"))),
            left: sketch.left,
            right,
            holds,
        };
    }
    // Something without a drawing of its own: a memory, for one.
    let inputs = cell.pins.iter().enumerate();
    let left = inputs.filter(|(_, pin)| pin.dir != PortDir::Out);
    let left = left.map(|(at, pin)| LookRow {
        text: pin.constant().map_or_else(
            || pin.name.clone(),
            |digits| format!("{} = {}", pin.name, verilog_constant(digits)),
        ),
        pin: pin.constant().is_none().then_some(at),
    });
    CellLook {
        word: "part",
        title: cell.kind.trim_start_matches('$').to_owned(),
        gate: None,
        left: left.collect(),
        right,
        holds: true,
        verilog: None,
    }
}

type Known = (&'static str, String, Option<&'static str>, bool, String);

fn operation(sketch: &mut Sketch<'_>) -> Option<Known> {
    let kind = sketch.cell.kind.clone();
    // `a[b]`: a bit or some bits chosen by a number.
    if matches!(kind.as_str(), "$shiftx" | "$shift") && !sketch.cell.is_on("B_SIGNED") {
        let (a, b) = (sketch.input("A", ""), sketch.input("B", "at"));
        let verilog = format!("assign @OUT  = {a} >> {b};");
        return Some(("pick", "[ ]".to_owned(), None, false, verilog));
    }
    if let Some((word, sign, gate)) = binary(&kind) {
        // Yosys keeps a shift's sign apart from that of its distance.
        let shift = matches!(word, "shl" | "shr");
        let a = if shift && sketch.cell.is_on("A_SIGNED") {
            format!("$signed({})", sketch.input("A", ""))
        } else {
            sketch.operand("A")
        };
        let b = if shift {
            sketch.input("B", "")
        } else {
            sketch.operand("B")
        };
        let verilog = format!("assign @OUT  = {a} {sign} {b};");
        return Some((word, sign.to_owned(), gate, false, verilog));
    }
    let (word, sign, gate) = unary(&kind)?;
    let a = sketch.input("A", "");
    let a = if sketch.cell.is_on("A_SIGNED") {
        format!("$signed({a})")
    } else {
        a
    };
    let verilog = format!("assign @OUT  = {sign}{a};");
    Some((word, sign.to_owned(), gate, false, verilog))
}

/// Nets and constants put together.
fn joined(sketch: &mut Sketch<'_>) -> Option<Known> {
    if sketch.cell.kind != super::JOIN {
        return None;
    }
    let inputs = sketch.cell.pins.iter();
    let inputs = inputs.filter(|pin| pin.dir != PortDir::Out);
    let names: Vec<String> = inputs.map(|pin| pin.name.clone()).collect();
    let parts: Vec<String> = names.iter().map(|name| sketch.input(name, "")).collect();
    let title = match (parts.len(), sketch.left.first()) {
        (1, Some(LookRow { pin: None, .. })) => "",
        (1, _) => "=",
        _ => "{ }",
    };
    let verilog = format!("assign @OUT  = {{{}}};", parts.join(", "));
    Some(("join", title.to_owned(), None, false, verilog))
}

/// One of several values.
fn choice(sketch: &mut Sketch<'_>) -> Option<Known> {
    match sketch.cell.kind.as_str() {
        "$mux" => {
            let a = sketch.input("A", "0");
            let b = sketch.input("B", "1");
            let s = sketch.input("S", "S");
            let verilog = format!("assign @OUT  = {s} ? {b} : {a};");
            Some(("mux", "mux".to_owned(), None, false, verilog))
        }
        "$tribuf" => {
            let a = sketch.input("A", "");
            let enable = sketch.input("EN", "en");
            let width = sketch.cell.pin("Y").map_or(1, |pin| pin.width);
            let verilog = format!("assign @OUT  = {enable} ? {a} : {{{width}{{1'bz}}}};");
            Some(("tri", "tri".to_owned(), None, false, verilog))
        }
        _ => None,
    }
}

/// `$dff` and its relatives: a clock, and maybe an enable, a reset and a start value.
fn register(sketch: &mut Sketch<'_>) -> Option<Known> {
    let cell = sketch.cell;
    let kind = cell.kind.as_str();
    let latch = kind == "$dlatch";
    let known = [
        "$dff", "$dffe", "$adff", "$adffe", "$sdff", "$sdffe", "$sdffce",
    ];
    if !latch && !known.contains(&kind) {
        return None;
    }
    let d = sketch.input("D", "D");
    let active = |name: &str, signal: &str| {
        if cell.is_on(name) {
            signal.to_owned()
        } else {
            format!("!{signal}")
        }
    };
    let shown = |name: &str, text: &str| {
        let low = if cell.is_on(name) { "" } else { "_n" };
        format!("{text}{low}")
    };
    let has = |pin: &str| cell.pin(pin).is_some();
    let enable = has("EN").then(|| {
        let text = shown("EN_POLARITY", "en");
        active("EN_POLARITY", &sketch.input("EN", &text))
    });
    let width = d_width(cell);
    let mut verilog = format!("reg [{}:0] r_@name ;\n", width.saturating_sub(1));
    if let Some(init) = &cell.init {
        verilog.push_str(&format!("initial r_@name = {width}'b{init};\n"));
    }
    let load = format!("r_@name <= {d};");
    let load = enable
        .as_ref()
        .map_or_else(|| load.clone(), |enable| format!("if ({enable}) {load}"));
    if latch {
        verilog.push_str(&format!("always \\@(*) {}\n", load.replace("<=", "=")));
    } else {
        let clock = sketch.input("CLK", "clk");
        let edge = |on: bool| if on { "posedge" } else { "negedge" };
        let mut events = format!("{} {clock}", edge(cell.is_on("CLK_POLARITY")));
        let mut body = load;
        if has("SRST") {
            let text = shown("SRST_POLARITY", "rst");
            let reset = active("SRST_POLARITY", &sketch.input("SRST", &text));
            let value = value_of(cell, "SRST_VALUE", width);
            let clear = format!("if ({reset}) r_@name <= {value}; else {body}");
            // In `$sdffce` the reset waits for the enable too.
            body = match &enable {
                Some(enable) if kind == "$sdffce" => format!("if ({enable}) begin {clear} end"),
                _ => clear,
            };
        }
        if has("ARST") {
            let text = shown("ARST_POLARITY", "rst");
            let signal = sketch.input("ARST", &text);
            let reset = active("ARST_POLARITY", &signal);
            let value = value_of(cell, "ARST_VALUE", width);
            events.push_str(&format!(
                " or {} {signal}",
                edge(cell.is_on("ARST_POLARITY"))
            ));
            body = format!("if ({reset}) r_@name <= {value}; else {body}");
        }
        // `@(` would start a token of the netlister.
        verilog.push_str(&format!("always \\@({events}) {body}\n"));
    }
    verilog.push_str("assign @OUT  = r_@name ;");
    let title = if latch { "latch" } else { "reg" };
    Some((title, title.to_owned(), None, true, verilog))
}

fn d_width(cell: &RtlCell) -> usize {
    cell.pin("Q").map_or(1, |pin| pin.width)
}

fn value_of(cell: &RtlCell, param: &str, width: usize) -> String {
    let digits = cell.params.get(param).map_or("x", String::as_str);
    let digits = digits.trim_matches(|c: char| !"01xz".contains(c));
    let digits = if digits.is_empty() { "x" } else { digits };
    format!("{width}'b{digits}")
}
