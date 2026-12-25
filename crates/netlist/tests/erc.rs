// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_netlist::erc` through the public API.

use ferroschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
    Wire,
};
use ferroschem_netlist::NetlistError;
use ferroschem_netlist::erc::{ErcOptions, ErcRule, ErcSeverity, run_erc, run_erc_hierarchical};
use std::collections::BTreeSet;

fn make_symbol(sym_type: &str, pins: &[(&str, PinDirection, Point)], tmpl: Option<&str>) -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", sym_type);
    if let Some(t) = tmpl {
        sym.props.set("template", t);
    }
    for (name, dir, pos) in pins {
        sym.pins.push(Pin::new(*name, dir.clone(), *pos));
    }
    sym
}

fn make_inst(symbol: &str, pos: Point, pairs: &[(&str, &str)]) -> Instance {
    let mut props = Properties::new();
    for &(k, v) in pairs {
        props.set(k, v);
    }
    Instance {
        symbol: symbol.to_owned(),
        pos,
        rot: Rotation::Deg0,
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    }
}

fn make_wire(a: Point, b: Point, lab: Option<&str>) -> Wire {
    let mut props = Properties::new();
    if let Some(l) = lab {
        props.set("lab", l);
    }
    Wire { a, b, props }
}

fn base_library() -> MemoryLibrary {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol(
        "res.sym",
        make_symbol(
            "resistor",
            &[
                ("P", PinDirection::InOut, Point::new(0.0, -20.0)),
                ("M", PinDirection::InOut, Point::new(0.0, 20.0)),
            ],
            Some("name=R1 value=1k"),
        ),
    );
    lib.insert_symbol(
        "buf.sym",
        make_symbol(
            "subcircuit",
            &[
                ("A", PinDirection::In, Point::new(-20.0, 0.0)),
                ("Y", PinDirection::Out, Point::new(20.0, 0.0)),
            ],
            Some("name=U1"),
        ),
    );
    lib.insert_symbol(
        "bus_sink.sym",
        make_symbol(
            "subcircuit",
            &[("D[3:0]", PinDirection::In, Point::new(0.0, 0.0))],
            Some("name=U2"),
        ),
    );
    lib.insert_symbol(
        "ipin.sym",
        make_symbol(
            "ipin",
            &[("p", PinDirection::In, Point::new(0.0, 0.0))],
            None,
        ),
    );
    lib.insert_symbol(
        "opin.sym",
        make_symbol(
            "opin",
            &[("p", PinDirection::Out, Point::new(0.0, 0.0))],
            None,
        ),
    );
    let mut gnd = make_symbol(
        "label",
        &[("p", PinDirection::InOut, Point::new(0.0, 0.0))],
        None,
    );
    gnd.props.set("global", "ground");
    gnd.props.set("template", "name=g1 lab=0");
    lib.insert_symbol("gnd.sym", gnd);
    lib.insert_symbol(
        "noconn.sym",
        make_symbol(
            "noconn",
            &[("p", PinDirection::InOut, Point::new(0.0, 0.0))],
            None,
        ),
    );
    lib
}

#[test]
fn analog_resistor_divider_has_zero_erc_issues() -> Result<(), NetlistError> {
    let lib = base_library();
    let mut sch = Schematic::default();
    sch.instances.push(make_inst(
        "ipin.sym",
        Point::new(0.0, 0.0),
        &[("lab", "VIN")],
    ));
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(40.0, 20.0),
        &[("name", "R1")],
    ));
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(40.0, 80.0),
        &[("name", "R2")],
    ));
    sch.instances.push(make_inst(
        "opin.sym",
        Point::new(80.0, 50.0),
        &[("lab", "VOUT")],
    ));
    sch.instances.push(make_inst(
        "gnd.sym",
        Point::new(40.0, 120.0),
        &[("name", "g1")],
    ));

    sch.wires
        .push(make_wire(Point::new(0.0, 0.0), Point::new(40.0, 0.0), None));
    sch.wires.push(make_wire(
        Point::new(40.0, 40.0),
        Point::new(40.0, 60.0),
        None,
    ));
    sch.wires.push(make_wire(
        Point::new(40.0, 50.0),
        Point::new(80.0, 50.0),
        None,
    ));
    sch.wires.push(make_wire(
        Point::new(40.0, 100.0),
        Point::new(40.0, 120.0),
        None,
    ));

    let report = run_erc(&sch, &lib, None, "divider.fsch", &ErcOptions::default())?;
    assert!(
        report.issues.is_empty(),
        "expected clean analog divider, got: {:?}",
        report.issues
    );
    Ok(())
}

#[test]
fn detects_all_core_erc_rules_and_respects_erc_ignore() -> Result<(), NetlistError> {
    let lib = base_library();
    let mut sch = Schematic::default();

    // Duplicate designator R1 + unconnected pins on R1_dup
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(0.0, 20.0),
        &[("name", "R1")],
    ));
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(100.0, 20.0),
        &[("name", "R1")],
    ));
    // Ignored duplicate should NOT trigger
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(200.0, 20.0),
        &[("name", "R1"), ("erc_ignore", "true")],
    ));

    // Unresolved symbol
    sch.instances.push(make_inst(
        "missing.sym",
        Point::new(0.0, 100.0),
        &[("name", "Xmiss")],
    ));

    // Unnamed port + duplicate port
    sch.instances
        .push(make_inst("ipin.sym", Point::new(0.0, 160.0), &[]));
    sch.instances.push(make_inst(
        "ipin.sym",
        Point::new(20.0, 160.0),
        &[("lab", "CLK")],
    ));
    sch.instances.push(make_inst(
        "ipin.sym",
        Point::new(40.0, 160.0),
        &[("lab", "CLK")],
    ));

    // Multiple output drivers (buf1.Y + buf2.Y shorted) and UndrivenInput (buf1.A + buf2.A on wire)
    sch.instances.push(make_inst(
        "buf.sym",
        Point::new(300.0, 40.0),
        &[("name", "U1")],
    ));
    sch.instances.push(make_inst(
        "buf.sym",
        Point::new(300.0, 80.0),
        &[("name", "U2")],
    ));
    // Tie outputs U1.Y (320,40) and U2.Y (320,80)
    sch.wires.push(make_wire(
        Point::new(320.0, 40.0),
        Point::new(320.0, 80.0),
        Some("OUT_BUS"),
    ));
    // Conflicting short on OUT_BUS
    sch.wires.push(make_wire(
        Point::new(320.0, 80.0),
        Point::new(340.0, 80.0),
        Some("ALT_BUS"),
    ));
    // Wire connecting only input pins U1.A (280,40) and U2.A (280,80) -> UndrivenInput
    sch.wires.push(make_wire(
        Point::new(280.0, 40.0),
        Point::new(280.0, 80.0),
        Some("IN_NET"),
    ));

    // Floating wire
    sch.wires.push(make_wire(
        Point::new(500.0, 0.0),
        Point::new(540.0, 0.0),
        None,
    ));

    // Bus width mismatch: 3-bit net on 4-bit pin (4 % 3 != 0)
    sch.instances.push(make_inst(
        "bus_sink.sym",
        Point::new(600.0, 0.0),
        &[("name", "Ubus")],
    ));
    sch.wires.push(make_wire(
        Point::new(600.0, 0.0),
        Point::new(640.0, 0.0),
        Some("D[2:0]"),
    ));

    // Off-grid wire
    sch.wires.push(make_wire(
        Point::new(703.5, 0.0),
        Point::new(740.0, 0.0),
        Some("OFFG"),
    ));

    let opts = ErcOptions {
        check_grid: Some(10.0),
        strict_drivers: true,
        ..ErcOptions::default()
    };
    let report = run_erc(&sch, &lib, None, "top.fsch", &opts)?;
    let rules: BTreeSet<ErcRule> = report.issues.iter().map(|i| i.rule).collect();

    assert!(rules.contains(&ErcRule::DuplicateDesignator));
    assert!(rules.contains(&ErcRule::UnresolvedSymbol));
    assert!(rules.contains(&ErcRule::UnnamedPort));
    assert!(rules.contains(&ErcRule::DuplicatePort));
    assert!(rules.contains(&ErcRule::MultipleOutputDrivers));
    assert!(rules.contains(&ErcRule::NetShort));
    assert!(rules.contains(&ErcRule::UndrivenInput));
    assert!(rules.contains(&ErcRule::FloatingNet));
    assert!(rules.contains(&ErcRule::UnconnectedPin));
    assert!(rules.contains(&ErcRule::BusWidthMismatch));
    assert!(rules.contains(&ErcRule::OffGridEndpoint));
    Ok(())
}

/// A bus pin wired to a list of nets, and to a bus with one undriven bit.
#[test]
fn a_bus_is_judged_by_the_nets_it_is_made_of() -> Result<(), NetlistError> {
    let lib = base_library();
    let warnings = |bus: &str| -> Result<Vec<ErcRule>, NetlistError> {
        let mut sch = Schematic::default();
        for (index, net) in ["a", "b", "c"].iter().enumerate() {
            let y = index as f64 * 200.0;
            let name = format!("R{index}");
            sch.instances.push(make_inst(
                "res.sym",
                Point::new(0.0, y),
                &[("name", name.as_str()), ("value", "1k")],
            ));
            sch.instances.push(make_inst(
                "gnd.sym",
                Point::new(0.0, y + 20.0),
                &[("lab", "0")],
            ));
            sch.wires.push(make_wire(
                Point::new(0.0, y - 20.0),
                Point::new(40.0, y - 20.0),
                Some(net),
            ));
        }
        sch.instances.push(make_inst(
            "bus_sink.sym",
            Point::new(400.0, 0.0),
            &[("name", "U2")],
        ));
        sch.wires.push(make_wire(
            Point::new(400.0, 0.0),
            Point::new(440.0, 0.0),
            Some(bus),
        ));
        let report = run_erc(&sch, &lib, None, "bus.sch", &ErcOptions::default())?;
        Ok(report
            .issues
            .iter()
            .filter(|i| i.net.as_deref() == Some(bus))
            .map(|i| i.rule)
            .collect())
    };
    assert_eq!(warnings("0,a,b,c")?, []);
    let undriven = warnings("0,a,b,nowhere")?;
    assert!(undriven.contains(&ErcRule::UndrivenInput), "{undriven:?}");
    let alone = warnings("4*nowhere")?;
    assert!(alone.contains(&ErcRule::FloatingNet), "{alone:?}");
    Ok(())
}

#[test]
fn hierarchical_erc_tracks_subcircuit_hier_path() -> Result<(), NetlistError> {
    let mut lib = base_library();
    let mut sub_sym = make_symbol(
        "subcircuit",
        &[("A", PinDirection::In, Point::new(0.0, 0.0))],
        Some("name=X1"),
    );
    sub_sym.props.set("schematic", "sub.fsch");
    lib.insert_symbol("sub.fsym", sub_sym);

    let mut sub_sch = Schematic::default();
    sub_sch
        .instances
        .push(make_inst("ipin.sym", Point::new(0.0, 0.0), &[("lab", "A")]));
    // Floating wire inside subcircuit
    sub_sch.wires.push(make_wire(
        Point::new(40.0, 40.0),
        Point::new(80.0, 40.0),
        Some("DEAD"),
    ));
    lib.insert_schematic("sub.fsch", sub_sch);

    let mut top = Schematic::default();
    top.instances.push(make_inst(
        "ipin.sym",
        Point::new(0.0, 0.0),
        &[("lab", "TOP_IN")],
    ));
    top.instances.push(make_inst(
        "sub.fsym",
        Point::new(40.0, 0.0),
        &[("name", "Xsub")],
    ));
    top.wires
        .push(make_wire(Point::new(0.0, 0.0), Point::new(40.0, 0.0), None));

    let opts = ErcOptions {
        hierarchy: true,
        ..ErcOptions::default()
    };
    let report = run_erc_hierarchical(&top, &lib, None, "top.fsch", &opts)?;
    assert_eq!(report.sheets_checked, 2);
    let sub_issue = report
        .issues
        .iter()
        .find(|i| i.sheet == "sub.fsch" && i.rule == ErcRule::FloatingNet);
    assert!(sub_issue.is_some());
    assert_eq!(
        sub_issue.map(|i| i.hier_path.clone()),
        Some(vec!["Xsub".to_owned()])
    );
    Ok(())
}

#[test]
fn hierarchical_erc_reports_subcircuit_cycle_as_error_without_aborting() -> Result<(), NetlistError>
{
    let mut lib = base_library();
    for name in ["cyc_a", "cyc_b"] {
        let sym = make_symbol("subcircuit", &[], Some("name=X1"));
        lib.insert_symbol(format!("{name}.sym"), sym);
    }
    let mut sch_a = Schematic::default();
    sch_a.instances.push(make_inst(
        "cyc_b.sym",
        Point::new(0.0, 0.0),
        &[("name", "xb")],
    ));
    let mut sch_b = Schematic::default();
    sch_b.instances.push(make_inst(
        "cyc_a.sym",
        Point::new(0.0, 0.0),
        &[("name", "xa")],
    ));
    lib.insert_schematic("cyc_a.sch", sch_a.clone());
    lib.insert_schematic("cyc_b.sch", sch_b);

    let opts = ErcOptions {
        hierarchy: true,
        ..ErcOptions::default()
    };
    let report = run_erc_hierarchical(&sch_a, &lib, None, "cyc_a.sch", &opts)?;
    assert_eq!(report.error_count, 1);
    assert!(report.issues.iter().any(|i| {
        i.severity == ErcSeverity::Error
            && i.rule == ErcRule::SubcircuitCycle
            && i.message.contains("cyc_a -> cyc_b -> cyc_a")
    }));
    Ok(())
}
