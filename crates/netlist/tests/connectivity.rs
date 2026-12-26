// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::connectivity` through the public API.

use lunarschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
    Wire,
};
use lunarschem_netlist::NetlistError;
use lunarschem_netlist::connectivity::{
    ConnectivityDiagnostic, ConnectivityOptions, GlobalKind, PortInfo, extract_connectivity,
    extract_connectivity_with_options,
};

fn make_pin_symbol(
    sym_type: &str,
    dir: PinDirection,
    global: Option<&str>,
    default_lab: Option<&str>,
) -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", sym_type);
    if let Some(g) = global {
        sym.props.set("global", g);
    }
    if let Some(lab) = default_lab {
        sym.props.set("template", format!("name=l1 lab={lab}"));
    }
    sym.pins.push(Pin::new("p", dir, Point::new(0.0, 0.0)));
    sym
}

fn make_resistor_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", "resistor");
    sym.props.set("template", "name=R1 value=1k");
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
    sym.pins
        .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
    sym
}

fn make_inst(
    symbol: &str,
    pos: Point,
    rot: Rotation,
    flip: bool,
    pairs: &[(&str, &str)],
) -> Instance {
    let mut props = Properties::new();
    for &(k, v) in pairs {
        props.set(k, v);
    }
    Instance {
        symbol: symbol.to_owned(),
        pos,
        rot,
        flip,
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

#[test]
fn t_junction_merges_while_x_crossing_stays_isolated() -> Result<(), NetlistError> {
    let mut sch = Schematic::default();
    // Horizontal wire 0 + vertical T-junction wire 1 touching at (50, 0)
    sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        None,
    ));
    sch.wires.push(make_wire(
        Point::new(50.0, 0.0),
        Point::new(50.0, 40.0),
        None,
    ));
    // Crossing wire 2 passes through (50, 20) intersecting wire 1's interior (X-crossing)
    sch.wires.push(make_wire(
        Point::new(20.0, 20.0),
        Point::new(80.0, 20.0),
        None,
    ));

    let graph = extract_connectivity(&sch, &MemoryLibrary::new())?;
    assert_eq!(graph.nets.len(), 2);
    assert_eq!(graph.net_for_wire(0), Some("net1"));
    assert_eq!(graph.net_for_wire(1), Some("net1"));
    assert_eq!(graph.net_for_wire(2), Some("net2"));
    assert!(!graph.has_shorts());
    Ok(())
}

#[test]
fn rotated_pins_midwire_labels_globals_ports_and_abutment_connect_accurately()
-> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("devices/res.sym", make_resistor_symbol());
    lib.insert_symbol(
        "devices/ipin.sym",
        make_pin_symbol("ipin", PinDirection::Out, None, None),
    );
    lib.insert_symbol(
        "devices/opin.sym",
        make_pin_symbol("opin", PinDirection::In, None, None),
    );
    lib.insert_symbol(
        "devices/lab_pin.sym",
        make_pin_symbol("label", PinDirection::In, None, None),
    );
    lib.insert_symbol(
        "devices/gnd.sym",
        make_pin_symbol("label", PinDirection::InOut, Some("ground"), Some("0")),
    );

    let mut sch = Schematic::default();
    // Wire 0: (0,0) -> (100,0), cached #net9 must be ignored; mid-wire lab_pin names it IN
    sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(100.0, 0.0),
        Some("#net9"),
    ));
    // Wire 1: disconnected wire on right side from (160,0) -> (200,0)
    sch.wires.push(make_wire(
        Point::new(160.0, 0.0),
        Point::new(200.0, 0.0),
        None,
    ));
    // Wire 2: disconnected island carrying virtual label IN
    sch.wires.push(make_wire(
        Point::new(300.0, 300.0),
        Point::new(340.0, 300.0),
        None,
    ));

    // R1 rotated 90 deg at (130, 0): P(0,-30)->(160,0) [wait: 90 deg maps (0,-30) to (30,0) -> (160,0)],
    // M(0,30)->(100,0).
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(130.0, 0.0),
        Rotation::Deg90,
        false,
        &[("name", "R1")],
    ));
    // R2 at (200, -30) unrotated: M(0,30)->(200,0) touches Wire 1; P(0,-30)->(200,-60) abuts R3 directly!
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(200.0, -30.0),
        Rotation::Deg0,
        false,
        &[("name", "R2")],
    ));
    // R3 flipped at (200, -90) rot 0: M(0,30)->(200,-60) abuts R2.P; P(0,-30)->(200,-120) touches gnd.
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(200.0, -90.0),
        Rotation::Deg0,
        true,
        &[("name", "R3")],
    ));
    // Mid-wire lab_pin at (40, 0) naming Wire 0 "IN"
    sch.instances.push(make_inst(
        "lab_pin.sym",
        Point::new(40.0, 0.0),
        Rotation::Deg0,
        false,
        &[("name", "l1"), ("lab", "IN")],
    ));
    // Virtual ipin at (300, 300) also labeled "IN" -> merges Wire 2 with Wire 0
    sch.instances.push(make_inst(
        "ipin.sym",
        Point::new(300.0, 300.0),
        Rotation::Deg0,
        false,
        &[("name", "p1"), ("lab", "IN")],
    ));
    // Output port at (160, 0) labeled "OUT"
    sch.instances.push(make_inst(
        "opin.sym",
        Point::new(160.0, 0.0),
        Rotation::Deg0,
        false,
        &[("name", "p2"), ("lab", "OUT")],
    ));
    // Ground symbol at (200, -120) using template default lab=0 and global=ground
    sch.instances.push(make_inst(
        "gnd.sym",
        Point::new(200.0, -120.0),
        Rotation::Deg0,
        false,
        &[("name", "g1")],
    ));

    let graph = extract_connectivity(&sch, &lib)?;
    assert!(graph.diagnostics.is_empty());

    assert_eq!(graph.net_for_wire(0), Some("IN"));
    assert_eq!(graph.net_for_wire(2), Some("IN"));
    assert_eq!(graph.net_for_wire(1), Some("OUT"));
    assert_eq!(graph.net_for_pin(0, 1), Some("IN")); // R1.M
    assert_eq!(graph.net_for_pin(0, 0), Some("OUT")); // R1.P
    assert_eq!(graph.net_for_pin(1, 1), Some("OUT")); // R2.M
    assert_eq!(graph.net_for_pin(1, 0), Some("net1")); // R2.P <-> R3.M abutment
    assert_eq!(graph.net_for_pin(2, 1), Some("net1"));
    assert_eq!(graph.net_for_pin(2, 0), Some("0")); // R3.P <-> gnd

    let gnd_net = graph
        .net("0")
        .ok_or_else(|| NetlistError::Unsupported("missing 0".into()))?;
    assert!(gnd_net.is_global);
    assert_eq!(gnd_net.global_kind, Some(GlobalKind::Ground));

    assert_eq!(
        graph.ports,
        vec![
            PortInfo {
                name: "IN".to_owned(),
                direction: PinDirection::In,
                net: "IN".to_owned(),
                instance_index: 4,
            },
            PortInfo {
                name: "OUT".to_owned(),
                direction: PinDirection::Out,
                net: "OUT".to_owned(),
                instance_index: 5,
            },
        ]
    );
    Ok(())
}

#[test]
fn detects_net_shorts_unresolved_symbols_noconn_and_skips_claimed_auto_names()
-> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol(
        "devices/vdd.sym",
        make_pin_symbol("label", PinDirection::InOut, Some("true"), Some("VDD")),
    );
    lib.insert_symbol(
        "devices/gnd.sym",
        make_pin_symbol("label", PinDirection::InOut, Some("ground"), Some("0")),
    );
    lib.insert_symbol(
        "devices/ipin.sym",
        make_pin_symbol("ipin", PinDirection::Out, None, None),
    );
    lib.insert_symbol(
        "devices/noconn.sym",
        make_pin_symbol("noconn", PinDirection::InOut, None, None),
    );

    let mut sch = Schematic::default();
    // Wire 0 explicitly named "net1" so unnamed Wire 1 must skip to "net2".
    sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        Some("net1"),
    ));
    // Wire 1 unnamed with noconn attached
    sch.wires.push(make_wire(
        Point::new(0.0, 40.0),
        Point::new(40.0, 40.0),
        None,
    ));
    // Wire 2 shorted between ipin(VIN) and gnd(0) and vdd(VDD)
    sch.wires.push(make_wire(
        Point::new(0.0, 80.0),
        Point::new(40.0, 80.0),
        None,
    ));
    // Wire 3 non-finite
    sch.wires.push(make_wire(
        Point::new(f64::NAN, 0.0),
        Point::new(10.0, 0.0),
        None,
    ));

    sch.instances.push(make_inst(
        "noconn.sym",
        Point::new(40.0, 40.0),
        Rotation::Deg0,
        false,
        &[("name", "nc1")],
    ));
    sch.instances.push(make_inst(
        "ipin.sym",
        Point::new(0.0, 80.0),
        Rotation::Deg0,
        false,
        &[("name", "p1"), ("lab", "VIN")],
    ));
    sch.instances.push(make_inst(
        "gnd.sym",
        Point::new(20.0, 80.0),
        Rotation::Deg0,
        false,
        &[("name", "g1")],
    ));
    sch.instances.push(make_inst(
        "vdd.sym",
        Point::new(40.0, 80.0),
        Rotation::Deg0,
        false,
        &[("name", "v1")],
    ));
    sch.instances.push(make_inst(
        "missing.sym",
        Point::new(0.0, 0.0),
        Rotation::Deg0,
        false,
        &[("name", "U1")],
    ));

    let graph = extract_connectivity(&sch, &lib)?;
    assert_eq!(graph.net_for_wire(0), Some("net1"));
    assert_eq!(graph.net_for_wire(1), Some("net2"));
    assert_eq!(graph.net_for_wire(2), Some("VIN"));
    assert!(
        graph
            .net("net2")
            .is_some_and(|n| n.is_unnamed && n.is_noconn)
    );
    assert!(graph.has_shorts());

    assert!(
        graph
            .diagnostics
            .contains(&ConnectivityDiagnostic::NonFiniteGeometry {
                kind: "wire".to_owned(),
                index: 3,
            })
    );
    assert!(
        graph
            .diagnostics
            .contains(&ConnectivityDiagnostic::UnresolvedSymbol {
                instance_index: 4,
                instance_name: Some("U1".to_owned()),
                symbol: "missing.sym".to_owned(),
            })
    );
    assert!(
        graph
            .diagnostics
            .contains(&ConnectivityDiagnostic::NetShort {
                canonical_net: "VIN".to_owned(),
                shorted_labels: vec!["VIN".to_owned(), "0".to_owned(), "VDD".to_owned()],
            })
    );
    Ok(())
}

fn make_bus_tap_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", "bus_tap");
    sym.props.set("template", "name=l1 lab=[0]");
    sym.pins.push(Pin::new(
        "tap",
        PinDirection::InOut,
        Point::new(10.0, -10.0),
    ));
    sym.pins
        .push(Pin::new("bus", PinDirection::InOut, Point::new(0.0, 0.0)));
    sym
}

#[test]
fn resolves_bus_taps_bus_widths_and_invalid_bus_diagnostics() -> Result<(), NetlistError> {
    use lunarschem_netlist::map_pin_bus_to_instances;

    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("devices/bus_tap.sym", make_bus_tap_symbol());
    lib.insert_symbol("devices/res.sym", make_resistor_symbol());
    lib.insert_symbol(
        "devices/lab_pin.sym",
        make_pin_symbol("label", PinDirection::In, None, None),
    );
    lib.insert_symbol(
        "devices/gnd.sym",
        make_pin_symbol("label", PinDirection::InOut, Some("ground"), Some("0")),
    );

    let mut sch = Schematic::default();
    // Bus 0: DATA[15:0] from (0,0) to (200,0)
    sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(200.0, 0.0),
        Some("DATA[15:0]"),
    ));
    // Unlabeled tapped wire starting at bus_tap rot=90 at (50,0) -> tap pin at (60, 10)
    sch.wires.push(make_wire(
        Point::new(60.0, 10.0),
        Point::new(60.0, 60.0),
        None,
    ));
    // Bus 1: composite bus with label CK , S1, ADD[3:0],ENAB
    sch.wires.push(make_wire(
        Point::new(0.0, 200.0),
        Point::new(200.0, 200.0),
        Some("CK , S1, ADD[3:0],ENAB"),
    ));
    // Unlabeled tapped wire starting at bus_tap rot=90 at (100,200) -> tap pin at (110, 210)
    sch.wires.push(make_wire(
        Point::new(110.0, 210.0),
        Point::new(110.0, 250.0),
        None,
    ));
    // Wire 4 with invalid bus syntax emits InvalidBusLabel without aborting
    sch.wires.push(make_wire(
        Point::new(0.0, 400.0),
        Point::new(40.0, 400.0),
        Some("BAD[3:]"),
    ));

    sch.instances.push(make_inst(
        "bus_tap.sym",
        Point::new(50.0, 0.0),
        Rotation::Deg90,
        false,
        &[("name", "t1"), ("lab", "[7:4]")],
    ));
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(60.0, 90.0),
        Rotation::Deg0,
        false,
        &[("name", "R5[3:0]")],
    ));
    sch.instances.push(make_inst(
        "gnd.sym",
        Point::new(60.0, 120.0),
        Rotation::Deg0,
        false,
        &[("name", "g1")],
    ));
    sch.instances.push(make_inst(
        "bus_tap.sym",
        Point::new(100.0, 200.0),
        Rotation::Deg90,
        false,
        &[("name", "t2"), ("lab", "[3:0]")],
    ));

    let graph = extract_connectivity(&sch, &lib)?;
    assert_eq!(graph.net_for_wire(0), Some("DATA[15:0]"));
    assert_eq!(graph.net_for_wire(1), Some("DATA[7:4]"));
    assert_eq!(graph.net_for_wire(2), Some("CK , S1, ADD[3:0],ENAB"));
    assert_eq!(graph.net_for_wire(3), Some("ADD[3:0]"));
    assert_eq!(graph.net_for_pin(1, 0), Some("DATA[7:4]"));
    assert_eq!(graph.net_for_pin(1, 1), Some("0"));

    assert_eq!(graph.net("DATA[15:0]").map(|n| n.bus_width), Some(16));
    assert_eq!(graph.net("DATA[7:4]").map(|n| n.bus_width), Some(4));
    assert_eq!(
        graph.net("CK , S1, ADD[3:0],ENAB").map(|n| n.bus_width),
        Some(7)
    );
    assert_eq!(graph.net("ADD[3:0]").map(|n| n.bus_width), Some(4));

    let r5_p_net = graph
        .net_for_pin(1, 0)
        .ok_or_else(|| NetlistError::Unsupported("missing R5.P".into()))?;
    let mapped = map_pin_bus_to_instances("R5[3:0]", "P", r5_p_net)?;
    assert_eq!(mapped[0].instance_name, "R5[3]");
    assert_eq!(mapped[0].signals, vec!["DATA[7]"]);
    assert_eq!(mapped[3].instance_name, "R5[0]");
    assert_eq!(mapped[3].signals, vec!["DATA[4]"]);

    assert!(graph.diagnostics.iter().any(|d| matches!(
        d,
        ConnectivityDiagnostic::InvalidBusLabel { net, .. } if net == "BAD[3:]"
    )));
    Ok(())
}

#[test]
fn honors_ignore_and_short_options_for_wires_and_instances() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    let res = make_resistor_symbol();
    lib.insert_symbol("res.sym", res);

    let mut short_sym = Symbol::default();
    short_sym.props.set("type", "short");
    short_sym
        .pins
        .push(Pin::new("A", PinDirection::InOut, Point::new(0.0, -30.0)));
    short_sym
        .pins
        .push(Pin::new("B", PinDirection::InOut, Point::new(0.0, 30.0)));
    lib.insert_symbol("short.sym", short_sym);

    let mut sch = Schematic::default();
    // Wire 0: node A
    sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        Some("A"),
    ));
    // Wire 1: node B
    sch.wires.push(make_wire(
        Point::new(0.0, 60.0),
        Point::new(40.0, 60.0),
        Some("B"),
    ));
    // Wire 2: ignored in LVS
    let mut lvs_wire = make_wire(
        Point::new(100.0, 0.0),
        Point::new(140.0, 0.0),
        Some("IGN_W"),
    );
    lvs_wire.props.set("lvs_ignore", "open");
    sch.wires.push(lvs_wire);

    // Instance 0: resistor with lvs_ignore=short connecting A (0,0) and B (0,60)
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(0.0, 30.0),
        Rotation::Deg0,
        false,
        &[("name", "Rshort"), ("lvs_ignore", "short")],
    ));
    // Instance 1: resistor with spice_ignore=true (should be skipped when respect_spice_ignore=true)
    sch.instances.push(make_inst(
        "res.sym",
        Point::new(200.0, 30.0),
        Rotation::Deg0,
        false,
        &[("name", "Rskip"), ("spice_ignore", "true")],
    ));

    let lvs_graph = extract_connectivity_with_options(
        &sch,
        &lib,
        &ConnectivityOptions {
            lvs_ignore: true,
            respect_spice_ignore: true,
            instance_overrides: None,
        },
    )?;
    assert_eq!(lvs_graph.net_for_wire(0), lvs_graph.net_for_wire(1));
    assert_eq!(lvs_graph.net_for_wire(2), None);
    assert_eq!(lvs_graph.net_for_pin(1, 0), None);
    assert!(lvs_graph.has_shorts());

    // Plain `type=short` symbol also shorts its pins in default connectivity.
    let mut short_sch = Schematic::default();
    short_sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        Some("X"),
    ));
    short_sch.wires.push(make_wire(
        Point::new(0.0, 60.0),
        Point::new(40.0, 60.0),
        None,
    ));
    short_sch.instances.push(make_inst(
        "short.sym",
        Point::new(0.0, 30.0),
        Rotation::Deg0,
        false,
        &[("name", "s1")],
    ));
    let sg = extract_connectivity(&short_sch, &lib)?;
    assert_eq!(sg.net_for_wire(0), Some("X"));
    assert_eq!(sg.net_for_wire(1), Some("X"));
    Ok(())
}

#[test]
fn wire_notes_of_xschem_never_join_nets() -> Result<(), NetlistError> {
    // Two resistors apart from each other, both wires still carrying the same old label.
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("res.sym", make_resistor_symbol());
    let mut sch = Schematic::default();
    for (x, name) in [(0.0, "R[2:0]"), (200.0, "R9")] {
        sch.wires.push(make_wire(
            Point::new(x, -60.0),
            Point::new(x, -30.0),
            Some("VPWR"),
        ));
        sch.instances.push(make_inst(
            "res.sym",
            Point::new(x, 0.0),
            Rotation::Deg0,
            false,
            &[("name", name)],
        ));
    }
    assert_eq!(
        extract_connectivity(&sch, &lib)?.net_for_wire(1),
        Some("VPWR")
    );
    sch.wire_labels_cached = true;
    let graph = extract_connectivity(&sch, &lib)?;
    assert_ne!(graph.net_for_wire(0), graph.net_for_wire(1));
    // A label given in LunarSchem counts.
    sch.mark_wire_label(1);
    let graph = extract_connectivity(&sch, &lib)?;
    assert_eq!(graph.net_for_wire(1), Some("VPWR"));

    // One pin on the net of three ends makes it a single net.
    sch.wires.push(make_wire(
        Point::new(0.0, -60.0),
        Point::new(200.0, -60.0),
        None,
    ));
    let graph = extract_connectivity(&sch, &lib)?;
    assert_eq!(graph.net("VPWR").map(|n| n.bus_width), Some(1));
    let mut unnamed = sch.clone();
    unnamed.drop_cached_wire_labels();
    unnamed.wires.iter_mut().for_each(|w| {
        w.props.remove("lab");
    });
    let graph = extract_connectivity(&unnamed, &lib)?;
    assert_eq!(graph.net_for_wire(2), Some("net1"));
    Ok(())
}

#[test]
fn infers_vectorized_unnamed_bus_width_without_colliding() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    let mut reg_sym = Symbol::default();
    reg_sym.props.set("type", "subcircuit");
    reg_sym
        .pins
        .push(Pin::new("D", PinDirection::In, Point::new(-20.0, 0.0)));
    reg_sym
        .pins
        .push(Pin::new("Q", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("reg.sym", reg_sym);

    let mut sch = Schematic::default();
    sch.wires.push(make_wire(
        Point::new(20.0, 0.0),
        Point::new(80.0, 0.0),
        Some("#net2"),
    ));
    sch.wires.push(make_wire(
        Point::new(120.0, 0.0),
        Point::new(180.0, 0.0),
        Some("net1"),
    ));
    sch.instances.push(make_inst(
        "reg.sym",
        Point::new(0.0, 0.0),
        Rotation::Deg0,
        false,
        &[("name", "x0[12:0]")],
    ));
    sch.instances.push(make_inst(
        "reg.sym",
        Point::new(100.0, 0.0),
        Rotation::Deg0,
        false,
        &[("name", "x1[12:0]")],
    ));

    let graph = extract_connectivity(&sch, &lib)?;
    assert_eq!(graph.net_for_wire(0), Some("net2[12:0]"));
    assert!(graph.nets.contains_key("net2[12:0]"));
    if let Some(net) = graph.nets.get("net2[12:0]") {
        assert_eq!(net.bus_width, 13);
        assert!(net.is_unnamed);
    }
    Ok(())
}
