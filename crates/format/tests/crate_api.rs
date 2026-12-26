// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_format` through the public API.

use lunarschem_format::{FormatError, parse_document, parse_schematic, parse_symbol};

#[test]
fn parses_minimal_schematic_and_symbol_headers() -> Result<(), FormatError> {
    let sch = parse_schematic("v {xschem version=3.4.0}\nN 0 0 100 0 {lab=GND}\n")?;
    assert_eq!(sch.wires.len(), 1);

    let sym = parse_symbol(
        "v {xschem version=3.4.0}\nK {type=resistor}\nB 5 -2.5 -2.5 2.5 2.5 {name=P dir=inout}\n",
    )?;
    assert_eq!(sym.pins.len(), 1);
    Ok(())
}

#[test]
fn auto_detects_xschem_and_native_formats() -> Result<(), FormatError> {
    let native_sch = "; leading comment\n(lunarschem_sch (version 1) (wire (from 0 0) (to 50 0) (prop \"lab\" \"IN\")))\n";
    let doc_native = parse_document(native_sch)?;
    assert_eq!(doc_native.as_schematic().map(|s| s.wires.len()), Some(1));

    let xschem_sym =
        "v {xschem version=3.4.0}\nK {type=resistor}\nB 5 -2.5 -2.5 2.5 2.5 {name=P dir=inout}\n";
    let doc_xschem = parse_document(xschem_sym)?;
    assert_eq!(doc_xschem.as_symbol().map(|s| s.pins.len()), Some(1));
    Ok(())
}
