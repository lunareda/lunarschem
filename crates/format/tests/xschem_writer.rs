// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_format::xschem::writer` through the public API.

use ferroschem_format::FormatError;
use ferroschem_format::xschem::writer::{write_document, write_schematic, write_symbol};
use ferroschem_format::xschem::{parse_document, parse_schematic, parse_symbol};
use std::path::Path;

#[test]
fn round_trips_res_sym_and_preserves_idempotent_output() -> Result<(), FormatError> {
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
