// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_format::xschem::writer` through the public API.

use lunarschem_core::{Document, Point};
use lunarschem_format::xschem::writer::{write_document, write_schematic, write_symbol};
use lunarschem_format::xschem::{parse_document, parse_schematic, parse_symbol};
use lunarschem_format::{FormatError, parse_document_file};
use std::path::Path;

#[test]
fn round_trips_res_sym_and_preserves_idempotent_output() -> Result<(), FormatError> {
    let res_sym = r#"v {xschem version=3.4.8RC file_version=1.2
* Copyright (C) 2026 Example Designer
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

    let sym1 = parse_symbol(res_sym)?;
    let written1 = write_symbol(&sym1);
    assert!(
        written1
            .contains("B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout propag=1 pinnumber=1 goto=1}")
    );
    assert!(written1.contains("T {@#0:pinnumber} -10 -26.25 0 1 0.2 0.2 {layer=13}"));

    let sym2 = parse_symbol(&written1)?;
    let written2 = write_symbol(&sym2);
    assert_eq!(sym1, sym2);
    assert_eq!(written1, written2);
    Ok(())
}

#[test]
fn round_trips_schematic_with_wires_instances_and_embedded_symbol() -> Result<(), FormatError> {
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

    let sch1 = parse_schematic(sch_text)?;
    let written1 = write_schematic(&sch1);
    let sch2 = parse_schematic(&written1)?;
    let written2 = write_schematic(&sch2);

    assert_eq!(sch1, sch2);
    assert_eq!(written1, written2);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn round_trips_local_xschem_library_files_if_present() -> Result<(), Box<dyn std::error::Error>> {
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
    ];

    for rel in files {
        let path = lib_root.join(rel);
        let raw = std::fs::read_to_string(&path)?;
        let doc1 = parse_document(&raw)?;
        let written1 = write_document(&doc1);
        let doc2 = parse_document(&written1)?;
        let written2 = write_document(&doc2);

        assert_eq!(doc1, doc2, "structural round-trip failed for {rel}");
        assert_eq!(written1, written2, "idempotent write failed for {rel}");
    }

    Ok(())
}

/// Labels moved or hidden by hand, the text of a part that holds text, and symbol names without an
/// ending, which only the first files of xschem left off.
#[test]
fn a_saved_sheet_reads_back_as_it_was() -> Result<(), FormatError> {
    let text = "v {xschem version=3.4.5 file_version=1.2}\n\
        C {my_generator} 0 0 0 0 {name=x1}\n\
        C {use.sym} 100 0 0 0 {library ieee;}\n";
    let mut sheet = parse_schematic(text)?;
    assert_eq!(sheet.instances[0].symbol, "my_generator");
    sheet.instances[0]
        .label_offsets
        .insert(1, Point::new(10.0, -2.5));
    sheet.instances[0].hidden_labels.insert(3);
    let again = parse_schematic(&write_schematic(&sheet))?;
    assert_eq!(again, sheet);

    // Placed from a library, the text is the value.
    sheet.instances[1].raw_text = None;
    sheet.instances[1].props.set("name", "u1");
    sheet.instances[1].props.set("value", "library work;");
    let again = parse_schematic(&write_schematic(&sheet))?;
    let text = again.instances[1].raw_text.as_deref();
    assert_eq!(text, Some("library work;"));
    Ok(())
}

#[test]
fn the_name_of_a_file_says_what_it_is() -> Result<(), FormatError> {
    let head = "v {xschem version=3.4.5 file_version=1.2}\n";
    let is_symbol = |name: &str, records: &str| {
        let document = parse_document_file(name, &format!("{head}{records}"));
        document.map(|document| matches!(document, Document::Symbol(_)))
    };
    let drawing = "L 4 0 0 10 0 {}\nN 0 0 10 0 {}\n";
    assert!(is_symbol("title.SYM", drawing)?);
    assert!(!is_symbol("title", drawing)?);
    let typed = "K {type=subcircuit}\nB 5 0 0 5 5 {name=A dir=in}\n";
    assert!(!is_symbol("empty.sch", typed)?);
    assert!(is_symbol("", typed)?);
    // A symbol has no place for parts, which must not be lost.
    assert!(!is_symbol("odd.sym", "C {res.sym} 0 0 0 0 {name=R1}\n")?);
    Ok(())
}
