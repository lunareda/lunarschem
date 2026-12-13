// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Xschem `.sym` and `.sch` ASCII record parser.
//!
//! Clean-room Rust port of the record grammar in xschem's `src/save.c`
//! (`read_xschem_file`, `load_sym_def`, `load_line`, `load_box`, `load_arc`,
//! `load_polygon`, `load_text`, `load_wire`, `load_inst`) by Stefan Frederik
//! Schippers (GPL-2.0-or-later).

use ferroschem_core::{
    Arc, Document, Graphics, Instance, LayerRole, Line, Pin, PinDirection, Point, Polygon,
    Properties, Rect, Rotation, Schematic, Symbol, Text, Wire,
};

use crate::xschem::{layer_from_xschem, parse_properties, read_braced_string};
use crate::{FormatError, ParseLimits};

/// Zero-copy cursor over an input `&str` slice.
///
/// The lifetime `'a` ties this cursor to the borrowed input string: advancing the
/// cursor only moves the slice pointer forward without copying the underlying text.
struct Cursor<'a> {
    rest: &'a str,
    records_read: usize,
}

impl<'a> Cursor<'a> {
    const fn new(input: &'a str) -> Self {
        Self {
            rest: input,
            records_read: 0,
        }
    }

    /// Skip spaces, tabs, carriage returns, and newlines.
    fn skip_whitespace(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    /// Discard any remaining characters on the current line up to (and including) `'\n'`.
    fn skip_to_end_of_line(&mut self) {
        if let Some(newline_pos) = self.rest.find('\n') {
            self.rest = &self.rest[newline_pos + 1..];
        } else {
            self.rest = "";
        }
    }

    /// Every record goes on with a number or a `{...}` block.
    fn at_record_field(&self) -> bool {
        let rest = self.rest.trim_start_matches([' ', '\t', '\r']);
        let word = rest
            .split([' ', '\t', '\r', '\n', '{'])
            .next()
            .unwrap_or_default();
        rest.starts_with('{') || word.parse::<f64>().is_ok()
    }

    /// Skip the rest of a line, and the whole of any `{...}` block that starts on it.
    fn skip_unknown_record(&mut self) -> Result<(), FormatError> {
        loop {
            match self.rest.find(['\n', '{']) {
                Some(pos) if self.rest[pos..].starts_with('{') => {
                    self.rest = &self.rest[pos..];
                    self.read_braced()?;
                }
                _ => {
                    self.skip_to_end_of_line();
                    return Ok(());
                }
            }
        }
    }

    /// Read the next single-character record tag (`v`, `K`, `L`, `B`, `T`, `N`, `C`, etc.),
    /// returning `None` at end-of-input.
    fn next_tag(&mut self) -> Option<char> {
        self.skip_whitespace();
        let mut chars = self.rest.chars();
        let ch = chars.next()?;
        self.rest = chars.as_str();
        Some(ch)
    }

    /// Read the next whitespace-delimited token (used for integer and float fields).
    fn read_word(&mut self) -> Result<&'a str, FormatError> {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r']);
        let end = self
            .rest
            .find([' ', '\t', '\r', '\n', '{'])
            .unwrap_or(self.rest.len());
        if end == 0 {
            return Err(FormatError::Syntax(
                "expected numeric field, found end of line or '{'".into(),
            ));
        }
        let word = &self.rest[..end];
        self.rest = &self.rest[end..];
        Ok(word)
    }

    /// Parse a finite `f64` coordinate or scale factor.
    fn read_f64(&mut self) -> Result<f64, FormatError> {
        let word = self.read_word()?;
        let val = word
            .parse::<f64>()
            .map_err(|_| FormatError::Syntax(format!("invalid floating-point number '{word}'")))?;
        if !val.is_finite() {
            return Err(FormatError::Syntax(format!(
                "non-finite coordinate '{word}' is not allowed"
            )));
        }
        // Normalize -0.0 to 0.0 so parsed coordinates compare and format cleanly.
        Ok(if val == 0.0 { 0.0 } else { val })
    }

    /// Parse an unsigned 32-bit integer (e.g. CAD layer index).
    fn read_u32(&mut self) -> Result<u32, FormatError> {
        let word = self.read_word()?;
        word.parse::<u32>()
            .map_err(|_| FormatError::Syntax(format!("invalid unsigned integer '{word}'")))
    }

    /// Parse a `usize` count (e.g. polygon vertex count).
    fn read_usize(&mut self) -> Result<usize, FormatError> {
        let word = self.read_word()?;
        word.parse::<usize>()
            .map_err(|_| FormatError::Syntax(format!("invalid count '{word}'")))
    }

    /// Parse an xschem quarter-turn rotation code (`0`, `1`, `2`, `3`).
    fn read_rotation(&mut self) -> Result<Rotation, FormatError> {
        let word = self.read_word()?;
        let turns = word
            .parse::<u16>()
            .map_err(|_| FormatError::Syntax(format!("invalid rotation '{word}'")))?;
        Rotation::from_quarter_turns(turns).ok_or_else(|| {
            FormatError::Syntax(format!("rotation must be 0, 1, 2, or 3 (got {turns})"))
        })
    }

    /// Parse an xschem horizontal flip flag (`0` -> `false`, `1` -> `true`).
    fn read_flip(&mut self) -> Result<bool, FormatError> {
        let word = self.read_word()?;
        match word {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err(FormatError::Syntax(format!(
                "flip flag must be 0 or 1 (got '{word}')"
            ))),
        }
    }

    /// Read a `{...}` braced string and advance the cursor past the closing `}`.
    fn read_braced(&mut self) -> Result<String, FormatError> {
        let (text, rest) = read_braced_string(self.rest)?;
        self.rest = rest;
        Ok(text)
    }

    /// Read a `{...}` braced string and parse its inner `key=value` pairs into [`Properties`].
    fn read_props(&mut self) -> Result<Properties, FormatError> {
        let raw = self.read_braced()?;
        parse_properties(&raw)
    }
}

/// Extract the user/license comment from an xschem `v {...}` header block.
///
/// Xschem writes `v {xschem version=3.4.8RC file_version=1.2\n<comment>}`.
/// We strip the leading `xschem version=...` line so `comment` holds only the
/// document's actual header comment.
fn extract_version_comment(raw: &str) -> String {
    let trimmed = raw.trim_start_matches([' ', '\t']);
    if trimmed.starts_with("xschem") {
        if let Some(nl) = trimmed.find('\n') {
            return trimmed[nl + 1..].to_owned();
        }
        return String::new();
    }
    raw.to_owned()
}

/// Was this file last written by xschem? It writes the net a wire was on into `lab=` and never
/// reads it back. FerroSchem writes version 3.4.8 with file version 1.2, where xschem has 1.3
/// since 3.4.8; a header without file version was written by hand or by another tool.
fn is_written_by_xschem(header: &str) -> bool {
    let first = header.lines().next().unwrap_or_default();
    let field = |key: &str| first.split_whitespace().find_map(|w| w.strip_prefix(key));
    match field("file_version=") {
        None => false,
        Some("1.2") => !field("version=").is_some_and(|v| v.starts_with("3.4.8")),
        Some(_) => true,
    }
}

/// Files of version 1.0, and files without a version, leave `.sym` off the symbol names. We save
/// a newer version, where the name must be complete.
fn complete_symbol_names(records: &mut RawRecordSet) {
    let first = records.comment.lines().next().unwrap_or_default();
    let version = first
        .split_whitespace()
        .find_map(|w| w.strip_prefix("file_version="));
    if !matches!(version, None | Some("1.0")) {
        return;
    }
    for inst in &mut records.instances {
        let name = inst.symbol.trim();
        let base = name.rsplit('/').next().unwrap_or(name);
        if !base.is_empty() && !base.contains(['.', '(', '[', '$', '@']) {
            inst.symbol = format!("{name}.sym");
        }
    }
}

/// Intermediate accumulator capable of collecting records for either a [`Symbol`]
/// or a [`Schematic`].
#[derive(Default)]
struct RawRecordSet {
    comment: String,
    props: Properties,
    netlist_blocks: Properties,
    pins: Vec<Pin>,
    pin_rects: Vec<Rect>,
    graphics: Graphics,
    wires: Vec<Wire>,
    wire_labels_cached: bool,
    instances: Vec<Instance>,
}

impl RawRecordSet {
    fn into_symbol(mut self) -> Symbol {
        // Legacy pre-1.2 xschem symbols stored symbol attributes in `G {...}` when `K` was empty.
        if self.props.is_empty()
            && let Some(vhdl) = self.netlist_blocks.get("vhdl")
            && vhdl.contains("type=")
            && let Ok(legacy_props) = parse_properties(vhdl)
        {
            self.props = legacy_props;
            self.netlist_blocks.remove("vhdl");
        }

        // In a Symbol, any `N` wire records (from LCC schematics-as-symbols) become lines on Wire layer.
        for wire in self.wires {
            self.graphics.lines.push(Line {
                layer: LayerRole::Wire,
                a: wire.a,
                b: wire.b,
                props: wire.props,
            });
        }

        Symbol {
            pins: self.pins,
            graphics: self.graphics,
            props: self.props,
            comment: self.comment,
            netlist_blocks: self.netlist_blocks,
        }
    }

    fn into_schematic(mut self) -> Schematic {
        // In a Schematic, any `B 5` boxes are kept as graphic rectangles on `LayerRole::Pin`
        // (since schematic electrical ports are `C {ipin.sym}` / `opin.sym` / `iopin.sym` instances).
        self.graphics.rects.extend(self.pin_rects);

        Schematic {
            wires: self.wires,
            instances: self.instances,
            graphics: self.graphics,
            props: self.props,
            comment: self.comment,
            netlist_blocks: self.netlist_blocks,
            wire_labels_cached: self.wire_labels_cached,
        }
    }
}

/// Parse xschem records from `cursor` at nesting `depth` (`0` = top-level document,
/// `> 0` = inside a `[...]` inline embedded symbol block).
fn parse_records(cursor: &mut Cursor<'_>, depth: usize) -> Result<RawRecordSet, FormatError> {
    let mut out = RawRecordSet::default();
    let mut has_header = false;

    while let Some(tag) = cursor.next_tag() {
        cursor.records_read += 1;
        if cursor.records_read > ParseLimits::DEFAULT.max_records {
            return Err(FormatError::InputTooLarge {
                size: cursor.records_read,
                max: ParseLimits::DEFAULT.max_records,
            });
        }

        if has_header && tag != ']' && tag != '[' && tag != '#' && !cursor.at_record_field() {
            // A line of text that happens to start with `T` or `N`.
            cursor.skip_unknown_record()?;
            continue;
        }
        match tag {
            ']' if depth > 0 => {
                cursor.skip_to_end_of_line();
                return Ok(out);
            }
            '#' => {
                cursor.skip_to_end_of_line();
                continue;
            }
            'v' => {
                let raw = cursor.read_braced()?;
                out.comment = extract_version_comment(&raw);
                out.wire_labels_cached = is_written_by_xschem(&raw);
                has_header = true;
            }
            'K' => {
                out.props = cursor.read_props()?;
            }
            'G' => {
                let text = cursor.read_braced()?;
                if !text.is_empty() {
                    out.netlist_blocks.set("vhdl", text);
                }
            }
            'V' => {
                let text = cursor.read_braced()?;
                if !text.is_empty() {
                    out.netlist_blocks.set("verilog", text);
                }
            }
            'S' => {
                let text = cursor.read_braced()?;
                if !text.is_empty() {
                    out.netlist_blocks.set("spice", text);
                }
            }
            'F' => {
                let text = cursor.read_braced()?;
                if !text.is_empty() {
                    out.netlist_blocks.set("spectre", text); // brand-check: allow (xschem format key)
                }
            }
            'E' => {
                let text = cursor.read_braced()?;
                if !text.is_empty() {
                    out.netlist_blocks.set("tedax", text);
                }
            }
            'L' => {
                let layer = layer_from_xschem(cursor.read_u32()?);
                let x1 = cursor.read_f64()?;
                let y1 = cursor.read_f64()?;
                let x2 = cursor.read_f64()?;
                let y2 = cursor.read_f64()?;
                let props = cursor.read_props()?;
                out.graphics.lines.push(Line {
                    layer,
                    a: Point::new(x1, y1),
                    b: Point::new(x2, y2),
                    props,
                });
            }
            'B' => {
                let raw_layer = cursor.read_u32()?;
                let x1 = cursor.read_f64()?;
                let y1 = cursor.read_f64()?;
                let x2 = cursor.read_f64()?;
                let y2 = cursor.read_f64()?;
                let mut props = cursor.read_props()?;

                if raw_layer == 5 {
                    // Save a copy of the raw rect in case this file is parsed as a Schematic,
                    // and also construct a first-class `core::Pin` for Symbol parsing.
                    out.pin_rects.push(Rect {
                        layer: LayerRole::Pin,
                        a: Point::new(x1, y1),
                        b: Point::new(x2, y2),
                        props: props.clone(),
                    });

                    let name = props.remove("name").unwrap_or_default();
                    let dir = props
                        .remove("dir")
                        .map(|d| PinDirection::from_str_lossless(&d))
                        .unwrap_or_default();
                    let pos = Point::new((x1 + x2) * 0.5, (y1 + y2) * 0.5);
                    let size = Point::new((x2 - x1).abs(), (y2 - y1).abs());
                    out.pins.push(Pin {
                        name,
                        dir,
                        pos,
                        size,
                        props,
                    });
                } else {
                    out.graphics.rects.push(Rect {
                        layer: layer_from_xschem(raw_layer),
                        a: Point::new(x1, y1),
                        b: Point::new(x2, y2),
                        props,
                    });
                }
            }
            'A' => {
                let layer = layer_from_xschem(cursor.read_u32()?);
                let x = cursor.read_f64()?;
                let y = cursor.read_f64()?;
                let radius = cursor.read_f64()?;
                let start_angle = cursor.read_f64()?;
                let arc_angle = cursor.read_f64()?;
                let props = cursor.read_props()?;
                out.graphics.arcs.push(Arc {
                    layer,
                    center: Point::new(x, y),
                    radius,
                    start_angle,
                    arc_angle,
                    props,
                });
            }
            'P' => {
                let layer = layer_from_xschem(cursor.read_u32()?);
                let npoints = cursor.read_usize()?;
                if npoints > ParseLimits::DEFAULT.max_polygon_points {
                    return Err(FormatError::InputTooLarge {
                        size: npoints,
                        max: ParseLimits::DEFAULT.max_polygon_points,
                    });
                }
                let mut points = Vec::with_capacity(npoints);
                for _ in 0..npoints {
                    let x = cursor.read_f64()?;
                    let y = cursor.read_f64()?;
                    points.push(Point::new(x, y));
                }
                let props = cursor.read_props()?;
                out.graphics.polygons.push(Polygon {
                    layer,
                    points,
                    props,
                });
            }
            'T' => {
                let text = cursor.read_braced()?;
                if has_header && !cursor.at_record_field() {
                    // A `}` inside the text has ended it too early. xschem leaves it out too.
                    cursor.skip_unknown_record()?;
                    continue;
                }
                let x = cursor.read_f64()?;
                let y = cursor.read_f64()?;
                let rot = cursor.read_rotation()?;
                let flip = cursor.read_flip()?;
                let xscale = cursor.read_f64()?;
                let yscale = cursor.read_f64()?;
                let mut props = cursor.read_props()?;

                let layer = match props.remove("layer") {
                    Some(raw_layer) => {
                        let num = raw_layer.parse::<u32>().map_err(|_| {
                            FormatError::Syntax(format!("invalid text layer '{raw_layer}'"))
                        })?;
                        layer_from_xschem(num)
                    }
                    None => LayerRole::Text,
                };

                out.graphics.texts.push(Text {
                    text,
                    pos: Point::new(x, y),
                    rot,
                    flip,
                    xscale,
                    yscale,
                    layer,
                    props,
                });
            }
            'N' => {
                let x1 = cursor.read_f64()?;
                let y1 = cursor.read_f64()?;
                let x2 = cursor.read_f64()?;
                let y2 = cursor.read_f64()?;
                let props = cursor.read_props()?;
                out.wires.push(Wire {
                    a: Point::new(x1, y1),
                    b: Point::new(x2, y2),
                    props,
                });
            }
            'C' => {
                let symbol = cursor.read_braced()?;
                let x = cursor.read_f64()?;
                let y = cursor.read_f64()?;
                let rot = cursor.read_rotation()?;
                let flip = cursor.read_flip()?;
                let raw_props = cursor.read_braced()?;
                let (props, raw_text) = if is_raw_instance_block(&symbol, &raw_props) {
                    (Properties::new(), Some(raw_props))
                } else {
                    (parse_properties(&raw_props)?, None)
                };
                out.instances.push(Instance {
                    symbol,
                    pos: Point::new(x, y),
                    rot,
                    flip,
                    props,
                    raw_text,
                    embedded_symbol: None,
                });
            }
            '[' => {
                let next_depth = depth + 1;
                if next_depth > ParseLimits::DEFAULT.max_nesting_depth {
                    return Err(FormatError::InputTooLarge {
                        size: next_depth,
                        max: ParseLimits::DEFAULT.max_nesting_depth,
                    });
                }
                let Some(last_inst) = out.instances.last_mut() else {
                    return Err(FormatError::Syntax(
                        "encountered '[' embedded symbol block without a preceding 'C' instance"
                            .into(),
                    ));
                };
                cursor.skip_to_end_of_line();
                let embedded_records = parse_records(cursor, next_depth)?;
                last_inst.embedded_symbol = Some(embedded_records.into_symbol());
                continue;
            }
            // xschem skips lines it does not know, such as notes typed into the file. Without
            // a header before them this is some other kind of file.
            '{' if has_header => {
                return Err(FormatError::Syntax(
                    "a `{...}` block without a record tag".into(),
                ));
            }
            _ if has_header => {
                cursor.skip_unknown_record()?;
                continue;
            }
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown xschem record tag '{other}'"
                )));
            }
        }

        cursor.skip_to_end_of_line();
    }

    if depth > 0 {
        return Err(FormatError::Syntax(
            "unterminated '[' embedded symbol block (missing closing ']')".into(),
        ));
    }

    Ok(out)
}

fn is_raw_instance_block(symbol: &str, raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let stem = symbol.rsplit(['/', '\\']).next().unwrap_or(symbol);
    let stem = stem
        .strip_suffix(".sym")
        .or_else(|| stem.strip_suffix(".fsym"))
        .unwrap_or(stem);
    if matches!(
        stem,
        "use"
            | "package"
            | "package_not_shown"
            | "arch_declarations"
            | "attributes"
            | "port_attributes"
    ) {
        return true;
    }
    matches!(parse_properties(raw), Ok(p) if p.is_empty())
}

/// Parse an xschem `.sym` text buffer into a canonical [`Symbol`].
pub fn parse_symbol(input: &str) -> Result<Symbol, FormatError> {
    let mut cursor = Cursor::new(input);
    let records = parse_records(&mut cursor, 0)?;
    Ok(records.into_symbol())
}

/// Parse an xschem `.sch` text buffer into a canonical [`Schematic`].
pub fn parse_schematic(input: &str) -> Result<Schematic, FormatError> {
    let mut cursor = Cursor::new(input);
    let mut records = parse_records(&mut cursor, 0)?;
    complete_symbol_names(&mut records);
    Ok(records.into_schematic())
}

/// Parse an xschem buffer into a [`Document`], automatically classifying it as a
/// [`Document::Symbol`] or [`Document::Schematic`] based on its records.
pub fn parse_document(input: &str) -> Result<Document, FormatError> {
    let mut cursor = Cursor::new(input);
    let mut records = parse_records(&mut cursor, 0)?;
    complete_symbol_names(&mut records);
    let is_symbol = records.wires.is_empty()
        && records.instances.is_empty()
        && (!records.pins.is_empty() || records.props.get("type").is_some());
    if is_symbol {
        Ok(Document::Symbol(records.into_symbol()))
    } else {
        Ok(Document::Schematic(records.into_schematic()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_res_sym_into_first_class_pins_and_semantic_layers() -> Result<(), FormatError> {
        let res_sym = r#"v {xschem version=3.4.8RC file_version=1.2
* Copyright (C) 1998-2026 Stefan Frederik Schippers
}
G {}
K {type=resistor
format="@name @pinlist @value m=@m"
template="name=R1
value=1k
footprint=1206
device=resistor
m=1"
}
V {}
S {}
F {}
E {}
L 4 0 20 0 30 {}
L 4 0 20 7.5 17.5 {}
B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout propag=1 pinnumber=1 goto=1}
B 5 -2.5 27.5 2.5 32.5 {name=M dir=inout propag=0 pinnumber=2 goto=0}
T {@#0:pinnumber} -10 -26.25 0 1 0.2 0.2 {layer=13}
T {@#0:net_name} 10 -28.75 0 0 0.15 0.15 {layer=15 hide=instance}
T {@name} 15 -18.75 0 0 0.2 0.2 {}
T {@spice_get_current} -10 5 0 1 0.2 0.2 {layer=17}
"#;

        let sym = parse_symbol(res_sym)?;
        assert_eq!(
            sym.comment,
            "* Copyright (C) 1998-2026 Stefan Frederik Schippers\n"
        );
        assert_eq!(sym.props.get("type"), Some("resistor"));
        assert_eq!(sym.graphics.lines.len(), 2);
        assert_eq!(sym.graphics.lines[0].layer, LayerRole::SymbolBody);
        assert!(sym.graphics.rects.is_empty());

        // Layer-5 boxes became first-class Pins!
        assert_eq!(sym.pins.len(), 2);
        assert_eq!(sym.pins[0].name, "P");
        assert_eq!(sym.pins[0].dir, PinDirection::InOut);
        assert_eq!(sym.pins[0].pos, Point::new(0.0, -30.0));
        assert_eq!(sym.pins[0].size, Point::new(5.0, 5.0));
        assert_eq!(sym.pins[0].props.get("pinnumber"), Some("1"));
        assert_eq!(sym.pins[0].props.get("propag"), Some("1"));
        assert_eq!(
            sym.pins[0].bounds(),
            (Point::new(-2.5, -32.5), Point::new(2.5, -27.5))
        );

        // Text layers were extracted from `layer=` properties into `LayerRole`
        assert_eq!(sym.graphics.texts.len(), 4);
        assert_eq!(sym.graphics.texts[0].layer, LayerRole::PinAnnotation);
        assert!(sym.graphics.texts[0].props.is_empty());
        assert_eq!(sym.graphics.texts[1].layer, LayerRole::NetAnnotation);
        assert_eq!(sym.graphics.texts[1].props.get("hide"), Some("instance"));
        assert_eq!(sym.graphics.texts[2].layer, LayerRole::Text);
        assert_eq!(sym.graphics.texts[3].layer, LayerRole::SimAnnotation);
        Ok(())
    }

    #[test]
    fn parses_polygons_arcs_wires_instances_and_embedded_symbols() -> Result<(), FormatError> {
        let sch_text = r#"v {xschem version=3.4.4 file_version=1.2}
G {}
K {}
V {}
S {.tran 1n 100n}
E {}
A 4 0 0 15 270 360 {}
P 4 4 20 30 13.75 13.75 3.75 23.75 20 30 {fill=true}
N 440 -160 440 -100 {lab=P1}
C {res.sym} 190 -380 3 1 {name=Rbx value=3.723}
[
v {xschem version=3.4.4 file_version=1.2}
K {type=resistor}
G {}
V {}
S {}
E {}
L 4 0 -30 0 30 {}
B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}
]
"#;

        let doc = parse_document(sch_text)?;
        let Some(sch) = doc.as_schematic() else {
            return Err(FormatError::Syntax("expected schematic".into()));
        };

        assert_eq!(sch.netlist_blocks.get("spice"), Some(".tran 1n 100n"));
        assert_eq!(sch.graphics.arcs.len(), 1);
        assert_eq!(sch.graphics.arcs[0].radius, 15.0);
        assert_eq!(sch.graphics.polygons.len(), 1);
        assert_eq!(sch.graphics.polygons[0].points.len(), 4);
        assert_eq!(sch.wires.len(), 1);
        assert_eq!(sch.wires[0].label(), Some("P1"));
        assert_eq!(sch.instances.len(), 1);
        assert_eq!(sch.instances[0].symbol, "res.sym");
        assert_eq!(sch.instances[0].rot, Rotation::Deg270);
        assert!(sch.instances[0].flip);
        assert_eq!(sch.instances[0].instance_name(), Some("Rbx"));

        let Some(embedded) = &sch.instances[0].embedded_symbol else {
            return Err(FormatError::Syntax("expected embedded symbol".into()));
        };
        assert_eq!(embedded.props.get("type"), Some("resistor"));
        assert_eq!(embedded.pins.len(), 1);
        assert_eq!(embedded.pins[0].name, "P");
        Ok(())
    }

    #[test]
    fn rejects_malformed_or_hostile_records_without_panicking() {
        assert!(parse_schematic("L 4 0 20 0 not_a_float {}").is_err());
        assert!(parse_schematic("L 4 0 20 0 NaN {}").is_err());
        assert!(parse_schematic("C {res.sym} 0 0 9 0 {}").is_err());
        assert!(parse_schematic("C {res.sym} 0 0 0 2 {}").is_err());
        assert!(parse_schematic("P 4 99999999 0 0 {}").is_err());
        assert!(parse_schematic("[\nv {}\n]").is_err());
        assert!(parse_schematic("C {res.sym} 0 0 0 0 {}\n[\nv {}").is_err());

        let mut deeply_nested = String::new();
        for _ in 0..=ParseLimits::DEFAULT.max_nesting_depth {
            deeply_nested.push_str("C {sub.sym} 0 0 0 0 {}\n[\n");
        }
        assert_eq!(
            parse_schematic(&deeply_nested),
            Err(FormatError::InputTooLarge {
                size: ParseLimits::DEFAULT.max_nesting_depth + 1,
                max: ParseLimits::DEFAULT.max_nesting_depth,
            })
        );
    }

    #[test]
    fn parses_apache_header_quotes_and_stray_trailing_property_quote() -> Result<(), FormatError> {
        let sch_text = r#"v {xschem version=3.4.8RC file_version=1.3
* Licensed under the Apache License, Version 2.0 (the "License");
* distributed under the License is distributed on an "AS IS" BASIS,
}
G {}
K {}
V {}
S {}
F {}
E {}
C {simulator_commands_shown.sym} 1120 -970 0 0 {name=Simulator
simulator=xyce
value="
.op
"
"}
"#;
        let sch = parse_schematic(sch_text)?;
        assert!(sch.comment.contains(r#""AS IS""#));
        assert_eq!(sch.instances.len(), 1);
        assert_eq!(sch.instances[0].instance_name(), Some("Simulator"));
        assert_eq!(sch.instances[0].props.get("value"), Some("\n.op\n"));
        Ok(())
    }

    #[test]
    fn skips_notes_typed_into_a_file_but_not_other_files() -> Result<(), FormatError> {
        let text = "v {xschem version=3.4.7 file_version=1.2}\n* a note {of two\nlines}\n}\n\
                    The supply is here.\nN 0 0 10 0 {lab=A}\n";
        let sch = parse_schematic(text)?;
        assert_eq!(sch.wires.len(), 1);
        // Labels on wires in such a file are notes, also after saving it.
        assert!(sch.wire_labels_cached);
        let again = parse_schematic(&crate::xschem::write_schematic(&sch))?;
        assert_eq!(again, sch);
        // The header FerroSchem writes, which an early 3.4.8 of xschem also wrote: labels stay
        // labels, as the developer decided for the 17 downloaded files of this kind.
        let ours =
            parse_schematic("v {xschem version=3.4.8RC file_version=1.2}\nN 0 0 10 0 {lab=A}\n")?;
        assert!(!ours.wire_labels_cached);
        // Files of the first version leave `.sym` off, and the version we save does not.
        let old = parse_schematic("V {}\nC {devices/ipin} 0 0 0 0 {name=p1 lab=A}\n")?;
        assert_eq!(old.instances[0].symbol, "devices/ipin.sym");
        assert!(parse_schematic("* not a schematic\n").is_err());
        assert!(parse_schematic("v {xschem version=3.4.7}\nN 0 0 x 0 {}\n").is_err());
        Ok(())
    }

    #[test]
    fn preserves_raw_verbatim_vhdl_directive_blocks_on_round_trip() -> Result<(), FormatError> {
        let sch_text = "v {xschem version=3.4.8}\n\
G {}\nK {}\nV {}\nS {}\nE {}\n\
C {use.sym} 360 -130 0 0 {library ieee;\n  use ieee.std_logic_1164.all;}\n\
C {arch_declarations.sym} 750 -630 0 0 {constant RAM_DEPTH :integer := 2**dim;\nsignal data : std_logic_vector(width-1 downto 0);}\n";
        let sch = parse_schematic(sch_text)?;
        assert_eq!(sch.instances.len(), 2);
        assert!(sch.instances[0].props.is_empty());
        assert_eq!(
            sch.instances[0].raw_text.as_deref(),
            Some("library ieee;\n  use ieee.std_logic_1164.all;")
        );
        assert_eq!(
            sch.instances[1].raw_text.as_deref(),
            Some(
                "constant RAM_DEPTH :integer := 2**dim;\nsignal data : std_logic_vector(width-1 downto 0);"
            )
        );
        let rewritten = crate::xschem::write_schematic(&sch);
        let reparsed = parse_schematic(&rewritten)?;
        assert_eq!(sch, reparsed);
        Ok(())
    }

    #[test]
    fn parses_legacy_pinless_g_type_subcircuit_symbol_without_k_record() -> Result<(), FormatError>
    {
        let sym_text = "\
v {xschem version=2.9.8 file_version=1.2}
G {type=subcircuit
format=\"@name @pinlist @symname\"
template=\"name=x1\"
}
L 4 -130 -10 130 -10 {}
";
        let sym = parse_symbol(sym_text)?;
        assert_eq!(sym.props.get("type"), Some("subcircuit"));
        assert_eq!(sym.props.get("format"), Some("@name @pinlist @symname"));
        assert!(sym.pins.is_empty());
        assert!(sym.netlist_blocks.get("vhdl").is_none());
        Ok(())
    }
}
