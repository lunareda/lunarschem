// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `pex` that use its private items.

use super::*;

const LAYOUT: &str = "* NGSPICE file\n\n.subckt inv Y GND\n+ A VDD\nX0 Y A GND GND nfet w=1u l=0.1u\n\
        X1 Y A VDD VDD pfet w=2u l=0.1u\nR0 Y Y.t0 12.5\nC0 Y A 1.5f\nC1 Y GND 0.5f\n.ends\n\n.end\n";

fn pex() -> PexReport {
    report(
        Extracted {
            netlist: LAYOUT.to_owned(),
            problems: Vec::new(),
            notes: Vec::new(),
            duration_ms: 0,
            log: String::new(),
        },
        "inv",
        true,
    )
}

#[test]
fn the_layout_takes_the_place_of_the_cell_with_pins_joined_by_name() -> Result<(), VerifyError> {
    let pex = pex();
    assert_eq!((pex.devices, pex.resistors, pex.capacitors), (2, 1, 2));
    assert!((pex.total_capacitance_ff - 2.0).abs() < 1e-9);

    let deck = "x1 in out vdd 0 inv\n.subckt inv a y\n+ vdd gnd w=1\nM1 y a gnd gnd n\n.ends\n\
            .subckt other a\n.ends\n.end\n";
    let out = splice_extracted(deck, &pex, &BTreeMap::new())?;
    assert!(out.contains(".subckt inv a y\n+ vdd gnd w=1\n"), "{out}");
    assert!(out.contains("Xlayout y gnd a vdd inv__layout"), "{out}");
    assert!(
        out.contains(".subckt inv__layout Y GND\n+ A VDD\n"),
        "{out}"
    );
    assert!(
        !out.contains("M1 y a") && out.contains(".subckt other a"),
        "{out}"
    );
    assert_eq!(out.matches(".end\n").count(), 1);

    // Pins without a partner are an error, not a guess; `port_map` joins them.
    let renamed = deck
        .replace("gnd w=1", "vss w=1")
        .replace("gnd gnd", "vss vss");
    assert!(splice_extracted(&renamed, &pex, &BTreeMap::new()).is_err());
    let map = BTreeMap::from([("GND".to_owned(), "vss".to_owned())]);
    assert!(splice_extracted(&renamed, &pex, &map)?.contains("Xlayout y vss a vdd"));
    assert!(splice_extracted("x1 a b thing\n", &pex, &BTreeMap::new()).is_err());
    Ok(())
}
