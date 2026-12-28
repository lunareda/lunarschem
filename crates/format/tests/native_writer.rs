// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_format::native::writer` through the public API.

use lunarschem_core::{
    Arc, Document, Graphics, Instance, LayerRole, Line, Pin, PinDirection, Point, Polygon,
    Properties, Rect, Rotation, Schematic, Symbol, Text, Wire,
};
use lunarschem_format::FormatError;
use lunarschem_format::native::parse_document;
use lunarschem_format::native::writer::write_document;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[test]
fn round_trips_all_primitives_and_embedded_symbol_in_native_format() -> Result<(), FormatError> {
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
            label_offsets: {
                let mut m = std::collections::BTreeMap::new();
                m.insert(0, Point::new(15.0, -10.0));
                m
            },
            hidden_labels: {
                let mut s = std::collections::BTreeSet::new();
                s.insert(2);
                s
            },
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

    let doc_xschem = lunarschem_format::xschem::parse_document(xschem_sch)?;
    let native_text = write_document(&doc_xschem);
    let doc_native = parse_document(&native_text)?;
    assert_eq!(doc_xschem, doc_native);

    let xschem_from_native = lunarschem_format::xschem::write_document(&doc_native);
    assert_eq!(
        lunarschem_format::xschem::write_document(&doc_xschem),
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
        let doc_xschem = lunarschem_format::xschem::parse_document(&raw)?;
        let native_text = write_document(&doc_xschem);
        let doc_native = parse_document(&native_text)?;
        assert_eq!(
            doc_xschem, doc_native,
            "xschem -> native -> core mismatch for {rel}"
        );

        let xschem_roundtrip = lunarschem_format::xschem::write_document(&doc_native);
        assert_eq!(
            lunarschem_format::xschem::write_document(&doc_xschem),
            xschem_roundtrip,
            "xschem -> native -> xschem mismatch for {rel}"
        );
    }

    Ok(())
}

/// Saving a design that nobody changed put its lines into the writer's order, and a symbol's first line
/// behind its last pin.
#[test]
fn an_unchanged_design_keeps_the_text_of_its_file() -> Result<(), lunarschem_format::FormatError> {
    use lunarschem_format::{parse_document, text_to_write};
    let file = "(lunarschem_sym\n  (version 1)\n  (pin \"A\" (dir in) (at 0 0) (size 5 5))\n  \
        (rect (layer symbol_body) (from 0 0) (to 9 9))\n  \
        (line (layer symbol_body) (from 0 0) (to 5 0))\n)\n";
    let written = write_document(&parse_document(file)?);
    assert_eq!(written.lines().count(), file.lines().count(), "{written}");
    assert!(written.lines().all(|line| file.lines().any(|l| l == line)));
    assert_ne!(written, file);

    assert_eq!(text_to_write("a.lsym", Some(file), &written), file);
    assert_eq!(text_to_write("a.lsym", None, &written), written);
    let changed = written.replace("(to 9 9)", "(to 9 8)");
    assert_eq!(text_to_write("a.lsym", Some(file), &changed), changed);
    // Another kind of file is written as it is asked for, whatever a design reader makes of it.
    assert_eq!(
        text_to_write("a.v", Some("module a;"), "module b;"),
        "module b;"
    );
    Ok(())
}
