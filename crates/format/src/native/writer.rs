// SPDX-License-Identifier: GPL-3.0-or-later
//! Writer serializing FerroSchem's canonical [`core`] domain model into
//! native `.fsym` / `.fsch` S-expression text.
//!
//! Each electrical or graphic primitive is emitted on a single indented line
//! inside `(ferroschem_sym ...)` or `(ferroschem_sch ...)` so schematic changes
//! produce clean line-by-line `git diff`s.

use std::fmt::Write;

use ferroschem_core::{
    Arc, Document, Graphics, Instance, LayerRole, Pin, Point, Polygon, Properties, Schematic,
    Symbol, Text, Wire,
};

use super::NATIVE_FORMAT_VERSION;
use super::s_exp::{is_bare_atom, write_quoted};

/// Serialize a canonical [`Symbol`] into native `.fsym` S-expression text.
#[must_use]
pub fn write_symbol(sym: &Symbol) -> String {
    let mut out = String::new();
    write_symbol_form(&mut out, sym, true);
    out
}

/// Serialize a canonical [`Schematic`] into native `.fsch` S-expression text.
#[must_use]
pub fn write_schematic(sch: &Schematic) -> String {
    let mut out = String::new();
    out.push_str("(ferroschem_sch\n  (version ");
    out.push_str(NATIVE_FORMAT_VERSION);
    out.push_str(")\n");

    write_metadata_children(
        &mut out,
        &sch.comment,
        &sch.props,
        &sch.netlist_blocks,
        true,
    );
    if sch.wire_labels_cached {
        out.push_str("  (wire_labels \"cached\")\n");
    }
    for wire in &sch.wires {
        out.push_str("  ");
        write_wire(&mut out, wire);
        out.push('\n');
    }
    for inst in &sch.instances {
        out.push_str("  ");
        write_instance(&mut out, inst);
        out.push('\n');
    }
    write_graphics_children(&mut out, &sch.graphics, true);

    out.push_str(")\n");
    out
}

/// Serialize a canonical [`Document`] into native `.fsch` or `.fsym` text.
#[must_use]
pub fn write_document(doc: &Document) -> String {
    match doc {
        Document::Schematic(sch) => write_schematic(sch),
        Document::Symbol(sym) => write_symbol(sym),
    }
}

fn norm(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

fn push_sep(out: &mut String, multiline: bool) {
    if multiline {
        out.push_str("\n  ");
    } else {
        out.push(' ');
    }
}

fn write_symbol_form(out: &mut String, sym: &Symbol, multiline: bool) {
    out.push_str("(ferroschem_sym");
    push_sep(out, multiline);
    let _ = write!(out, "(version {NATIVE_FORMAT_VERSION})");

    write_metadata_children(
        out,
        &sym.comment,
        &sym.props,
        &sym.netlist_blocks,
        multiline,
    );
    for pin in &sym.pins {
        push_sep(out, multiline);
        write_pin(out, pin);
    }
    write_graphics_children(out, &sym.graphics, multiline);

    if multiline {
        out.push_str("\n)\n");
    } else {
        out.push(')');
    }
}

fn write_metadata_children(
    out: &mut String,
    comment: &str,
    props: &Properties,
    netlist_blocks: &Properties,
    multiline: bool,
) {
    if !comment.is_empty() {
        push_sep(out, multiline);
        out.push_str("(comment ");
        write_quoted(out, comment);
        out.push(')');
    }
    for (k, v) in props.iter() {
        push_sep(out, multiline);
        write_tagged_kv(out, "prop", k, v);
    }
    for (k, v) in netlist_blocks.iter() {
        push_sep(out, multiline);
        write_tagged_kv(out, "netlist_block", k, v);
    }
}

fn write_tagged_kv(out: &mut String, tag: &str, key: &str, value: &str) {
    out.push('(');
    out.push_str(tag);
    out.push(' ');
    write_quoted(out, key);
    out.push(' ');
    write_quoted(out, value);
    out.push(')');
}

fn write_inline_props(out: &mut String, props: &Properties) {
    for (k, v) in props.iter() {
        out.push(' ');
        write_tagged_kv(out, "prop", k, v);
    }
}

fn write_layer_clause(out: &mut String, role: LayerRole) {
    out.push_str(" (layer ");
    match role {
        LayerRole::Wire => out.push_str("wire"),
        LayerRole::Text => out.push_str("text"),
        LayerRole::SymbolBody => out.push_str("symbol_body"),
        LayerRole::Pin => out.push_str("pin"),
        LayerRole::PinAnnotation => out.push_str("pin_annotation"),
        LayerRole::NetAnnotation => out.push_str("net_annotation"),
        LayerRole::SimAnnotation => out.push_str("sim_annotation"),
        LayerRole::Custom(n) => {
            let _ = write!(out, "(custom {n})");
        }
    }
    out.push(')');
}

fn write_pin(out: &mut String, pin: &Pin) {
    out.push_str("(pin ");
    write_quoted(out, &pin.name);
    out.push_str(" (dir ");
    write_quoted_if_needed(out, pin.dir.as_str());
    let _ = write!(
        out,
        ") (at {} {}) (size {} {})",
        norm(pin.pos.x),
        norm(pin.pos.y),
        norm(pin.size.x),
        norm(pin.size.y)
    );
    write_inline_props(out, &pin.props);
    out.push(')');
}

fn write_quoted_if_needed(out: &mut String, value: &str) {
    if is_bare_atom(value) {
        out.push_str(value);
    } else {
        write_quoted(out, value);
    }
}

fn write_wire(out: &mut String, wire: &Wire) {
    let _ = write!(
        out,
        "(wire (from {} {}) (to {} {})",
        norm(wire.a.x),
        norm(wire.a.y),
        norm(wire.b.x),
        norm(wire.b.y)
    );
    write_inline_props(out, &wire.props);
    out.push(')');
}

fn write_instance(out: &mut String, inst: &Instance) {
    out.push_str("(instance ");
    write_quoted(out, &inst.symbol);
    let _ = write!(
        out,
        " (at {} {}) (rot {}) (flip {})",
        norm(inst.pos.x),
        norm(inst.pos.y),
        inst.rot.degrees(),
        inst.flip
    );
    write_inline_props(out, &inst.props);
    if let Some(raw) = &inst.raw_text {
        out.push_str(" (raw ");
        write_quoted(out, raw);
        out.push(')');
    }
    if let Some(embedded) = &inst.embedded_symbol {
        out.push_str(" (embedded_sym ");
        write_symbol_form(out, embedded, false);
        out.push(')');
    }
    out.push(')');
}

fn write_graphics_children(out: &mut String, graphics: &Graphics, multiline: bool) {
    for line in &graphics.lines {
        emit_graphic_child(out, multiline, |buf| {
            write_two_point_shape(buf, "line", line.layer, line.a, line.b, &line.props);
        });
    }
    for rect in &graphics.rects {
        emit_graphic_child(out, multiline, |buf| {
            write_two_point_shape(buf, "rect", rect.layer, rect.a, rect.b, &rect.props);
        });
    }
    for arc in &graphics.arcs {
        emit_graphic_child(out, multiline, |buf| write_arc(buf, arc));
    }
    for polygon in &graphics.polygons {
        emit_graphic_child(out, multiline, |buf| write_polygon(buf, polygon));
    }
    for text in &graphics.texts {
        emit_graphic_child(out, multiline, |buf| write_text(buf, text));
    }
}

fn emit_graphic_child(out: &mut String, multiline: bool, writer: impl FnOnce(&mut String)) {
    if multiline {
        out.push_str("  ");
    } else {
        out.push(' ');
    }
    writer(out);
    if multiline {
        out.push('\n');
    }
}

fn write_two_point_shape(
    out: &mut String,
    tag: &str,
    layer: LayerRole,
    a: Point,
    b: Point,
    props: &Properties,
) {
    out.push('(');
    out.push_str(tag);
    write_layer_clause(out, layer);
    let _ = write!(
        out,
        " (from {} {}) (to {} {})",
        norm(a.x),
        norm(a.y),
        norm(b.x),
        norm(b.y)
    );
    write_inline_props(out, props);
    out.push(')');
}

fn write_arc(out: &mut String, arc: &Arc) {
    out.push_str("(arc");
    write_layer_clause(out, arc.layer);
    let _ = write!(
        out,
        " (center {} {}) (radius {}) (start {}) (sweep {})",
        norm(arc.center.x),
        norm(arc.center.y),
        norm(arc.radius),
        norm(arc.start_angle),
        norm(arc.arc_angle)
    );
    write_inline_props(out, &arc.props);
    out.push(')');
}

fn write_polygon(out: &mut String, poly: &Polygon) {
    out.push_str("(polygon");
    write_layer_clause(out, poly.layer);
    out.push_str(" (pts");
    for pt in &poly.points {
        let _ = write!(out, " (pt {} {})", norm(pt.x), norm(pt.y));
    }
    out.push(')');
    write_inline_props(out, &poly.props);
    out.push(')');
}

fn write_text(out: &mut String, text: &Text) {
    out.push_str("(text ");
    write_quoted(out, &text.text);
    write_layer_clause(out, text.layer);
    let _ = write!(
        out,
        " (at {} {}) (rot {}) (flip {}) (scale {} {})",
        norm(text.pos.x),
        norm(text.pos.y),
        text.rot.degrees(),
        text.flip,
        norm(text.xscale),
        norm(text.yscale)
    );
    write_inline_props(out, &text.props);
    out.push(')');
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_arch = "wasm32"))]
    use std::path::Path;

    use ferroschem_core::{Line, PinDirection, Rect, Rotation};

    use super::super::parse_document;
    use super::*;
    use crate::FormatError;

    #[test]
    fn round_trips_all_primitives_and_embedded_symbol_in_native_format() -> Result<(), FormatError>
    {
        let mut sym_props = Properties::new();
        sym_props.set("type", "nmos");
        sym_props.set("template", "name=M1\nW=10u\nL=0.18u");

        let mut sym_blocks = Properties::new();
        sym_blocks.set("spice", "* subckt model\nM1 D G S B nch");
        sym_blocks.set("verilog", "");

        let mut pin_props = Properties::new();
        pin_props.set("pinnumber", "1");

        let mut embedded = Symbol {
            pins: vec![Pin {
                name: "D".into(),
                dir: PinDirection::Custom("bidir_hv".into()),
                pos: Point::new(20.0, -30.0),
                size: Point::new(6.0, 6.0),
                props: pin_props,
            }],
            graphics: Graphics {
                lines: vec![Line {
                    layer: LayerRole::SymbolBody,
                    a: Point::new(0.0, 0.0),
                    b: Point::new(20.0, 0.0),
                    props: Properties::new(),
                }],
                rects: vec![Rect {
                    layer: LayerRole::Custom(8),
                    a: Point::new(-10.0, -10.0),
                    b: Point::new(10.0, 10.0),
                    props: Properties::new(),
                }],
                arcs: vec![Arc {
                    layer: LayerRole::SymbolBody,
                    center: Point::new(0.0, 0.0),
                    radius: 15.0,
                    start_angle: 0.0,
                    arc_angle: 180.0,
                    props: Properties::new(),
                }],
                polygons: vec![Polygon {
                    layer: LayerRole::SymbolBody,
                    points: vec![
                        Point::new(0.0, 0.0),
                        Point::new(10.0, 5.0),
                        Point::new(0.0, 10.0),
                    ],
                    props: {
                        let mut p = Properties::new();
                        p.set("fill", "true");
                        p
                    },
                }],
                texts: vec![Text {
                    text: "@name".into(),
                    pos: Point::new(5.0, -12.0),
                    rot: Rotation::Deg180,
                    flip: true,
                    xscale: 0.25,
                    yscale: 0.25,
                    layer: LayerRole::PinAnnotation,
                    props: {
                        let mut p = Properties::new();
                        p.set("hcenter", "true");
                        p
                    },
                }],
            },
            props: sym_props,
            comment: "Sample device symbol".into(),
            netlist_blocks: sym_blocks,
        };

        // Ensure Document::Symbol round-trips as well as embedded_symbol inside Schematic.
        let sym_doc1 = Document::Symbol(embedded.clone());
        let sym_written1 = write_document(&sym_doc1);
        let sym_doc2 = parse_document(&sym_written1)?;
        let sym_written2 = write_document(&sym_doc2);
        assert_eq!(sym_doc1, sym_doc2);
        assert_eq!(sym_written1, sym_written2);

        embedded.props.set("name", "M_embedded");
        let sch1 = Document::Schematic(Schematic {
            wires: vec![Wire {
                a: Point::new(0.0, 0.0),
                b: Point::new(100.0, 0.0),
                props: {
                    let mut p = Properties::new();
                    p.set("lab", "OUT");
                    p
                },
            }],
            instances: vec![Instance {
                symbol: "devices/nmos.sym".into(),
                pos: Point::new(100.0, -20.0),
                rot: Rotation::Deg270,
                flip: true,
                props: {
                    let mut p = Properties::new();
                    p.set("name", "M1");
                    p.set("W", "10u");
                    p
                },
                raw_text: None,
                embedded_symbol: Some(embedded),
            }],
            graphics: Graphics::default(),
            props: Properties::new(),
            comment: "Top schematic".into(),
            wire_labels_cached: false,
            netlist_blocks: {
                let mut b = Properties::new();
                b.set("spice", ".tran 1n 100n");
                b
            },
        });

        let sch_written1 = write_document(&sch1);
        let sch2 = parse_document(&sch_written1)?;
        let sch_written2 = write_document(&sch2);
        assert_eq!(sch1, sch2);
        assert_eq!(sch_written1, sch_written2);
        Ok(())
    }

    #[test]
    fn cross_codec_round_trips_inline_xschem_to_native_and_back() -> Result<(), FormatError> {
        let xschem_sch = r#"v {xschem version=3.4.4 file_version=1.2}
G {}
K {}
V {}
S {.tran 1n 100n}
E {}
A 4 0 0 15 270 360 {}
P 4 3 20 30 13.75 13.75 3.75 23.75 {fill=true}
T {Hello World} 10 20 1 0 0.3 0.3 {layer=15}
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

        let doc_xschem = crate::xschem::parse_document(xschem_sch)?;
        let native_text = write_document(&doc_xschem);
        let doc_native = parse_document(&native_text)?;
        assert_eq!(doc_xschem, doc_native);

        let xschem_from_native = crate::xschem::write_document(&doc_native);
        assert_eq!(
            crate::xschem::write_document(&doc_xschem),
            xschem_from_native
        );
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cross_codec_round_trips_local_xschem_library_files_if_present()
    -> Result<(), Box<dyn std::error::Error>> {
        let lib_root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/xschem/xschem_library");
        if !lib_root.exists() {
            return Ok(());
        }

        let files = [
            "devices/res.sym",
            "devices/capa.sym",
            "devices/npn.sym",
            "devices/vsource.sym",
            "examples/Q1.sch",
            "logic/ram.sch",
        ];

        for rel in files {
            let path = lib_root.join(rel);
            let raw = std::fs::read_to_string(&path)?;
            let doc_xschem = crate::xschem::parse_document(&raw)?;
            let native_text = write_document(&doc_xschem);
            let doc_native = parse_document(&native_text)?;
            assert_eq!(
                doc_xschem, doc_native,
                "xschem -> native -> core mismatch for {rel}"
            );

            let xschem_roundtrip = crate::xschem::write_document(&doc_native);
            assert_eq!(
                crate::xschem::write_document(&doc_xschem),
                xschem_roundtrip,
                "xschem -> native -> xschem mismatch for {rel}"
            );
        }

        Ok(())
    }
}
