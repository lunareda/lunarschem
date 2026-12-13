// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL blocks in a SPICE netlist: converters go only where a block meets an analog
//! net.

use ferroschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
    Wire,
};
use ferroschem_netlist::NetlistError;
use ferroschem_netlist::spice::{SpiceOptions, generate_spice};

fn block_sym(module: &str, pins: &[(&str, PinDirection, f64, f64)]) -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", "hdl");
    sym.props.set("hdl_module", module);
    sym.props.set("hdl_language", "Verilog");
    sym.props.set("hdl_sources", format!("rtl/{module}.v"));
    sym.props.set("template", "name=U1");
    for (name, dir, x, y) in pins {
        sym.pins
            .push(Pin::new(*name, dir.clone(), Point::new(*x, *y)));
    }
    sym
}

fn device_sym(sym_type: &str, fmt: &str, templ: &str, pins: &[(&str, f64, f64)]) -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", sym_type);
    sym.props.set("format", fmt);
    sym.props.set("template", templ);
    for &(name, x, y) in pins {
        sym.pins
            .push(Pin::new(name, PinDirection::InOut, Point::new(x, y)));
    }
    sym
}

fn inst(symbol: &str, x: f64, y: f64, name: &str) -> Instance {
    let mut props = Properties::new();
    props.set("name", name);
    Instance {
        symbol: symbol.into(),
        pos: Point::new(x, y),
        rot: Rotation::Deg0,
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
    }
}

fn wire(a: (f64, f64), b: (f64, f64), lab: &str) -> Wire {
    let mut props = Properties::new();
    props.set("lab", lab);
    Wire {
        a: Point::new(a.0, a.1),
        b: Point::new(b.0, b.1),
        props,
    }
}

/// `U1` (blk) has an input on `ain`, an output on `out[2]` and an inout on `pad`, all three
/// meeting a resistor, plus an output `d` that only feeds `U2` (sink). `U3` (sink) shares
/// `xnet` with a hand-placed XSPICE device `A1`.
fn mixed_sheet() -> (MemoryLibrary, Schematic) {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol(
        "blk.sym",
        block_sym(
            "blk",
            &[
                ("a", PinDirection::In, -20.0, 0.0),
                ("y", PinDirection::Out, 20.0, 0.0),
                ("io", PinDirection::InOut, 0.0, -20.0),
                ("d", PinDirection::Out, 0.0, 20.0),
            ],
        ),
    );
    lib.insert_symbol(
        "sink.sym",
        block_sym("sink", &[("i", PinDirection::In, 0.0, 0.0)]),
    );
    lib.insert_symbol(
        "res.sym",
        device_sym(
            "resistor",
            "@name @pinlist @value",
            "name=R1 value=1k",
            &[("P", 0.0, -30.0), ("M", 0.0, 30.0)],
        ),
    );
    lib.insert_symbol(
        "probe.sym",
        device_sym(
            "adc",
            "@name [@pinlist] mymodel",
            "name=A1",
            &[("p", 0.0, 0.0)],
        ),
    );

    let mut sch = Schematic::default();
    sch.instances.push(inst("blk.sym", 0.0, 0.0, "U1"));
    sch.instances.push(inst("sink.sym", 0.0, 100.0, "U2"));
    sch.instances.push(inst("sink.sym", 200.0, 100.0, "U3"));
    sch.instances.push(inst("probe.sym", 200.0, 200.0, "A1"));
    sch.instances.push(inst("res.sym", -100.0, 30.0, "R1"));
    sch.instances.push(inst("res.sym", 100.0, 30.0, "R2"));
    sch.instances.push(inst("res.sym", 0.0, -80.0, "R3"));
    sch.wires.push(wire((-20.0, 0.0), (-100.0, 0.0), "ain"));
    sch.wires.push(wire((20.0, 0.0), (100.0, 0.0), "out[2]"));
    sch.wires.push(wire((0.0, -20.0), (0.0, -50.0), "pad"));
    sch.wires.push(wire((0.0, 20.0), (0.0, 100.0), "dig"));
    sch.wires.push(wire((200.0, 100.0), (200.0, 200.0), "xnet"));
    (lib, sch)
}

#[test]
fn converters_go_only_where_a_block_meets_an_analog_net() -> Result<(), NetlistError> {
    let (lib, sch) = mixed_sheet();
    let out = generate_spice(&sch, &lib, &SpiceOptions::default())?;
    let deck = &out.text;

    let bridged: Vec<(&str, &str)> = out
        .cosim
        .bridges
        .iter()
        .map(|b| (b.net.as_str(), b.element.as_str()))
        .collect();
    assert_eq!(
        bridged,
        vec![
            ("ain", "adc_bridge"),
            ("out[2]", "dac_bridge"),
            ("pad", "bidi_bridge"),
        ],
        "{deck}"
    );
    assert!(deck.contains("[ain] [ain_d] ferro_adc_default"), "{deck}");
    assert!(
        deck.contains("[pad] [pad_d] null ferro_bidi_default"),
        "{deck}"
    );
    assert!(deck.contains(".model ferro_cosim_blk d_cosim"), "{deck}");
    assert!(deck.contains("simulation=\"ferro-cosim:blk\""), "{deck}");
    Ok(())
}

#[test]
fn a_bracketed_analog_net_gets_a_plain_alias() -> Result<(), NetlistError> {
    let (lib, sch) = mixed_sheet();
    let out = generate_spice(&sch, &lib, &SpiceOptions::default())?;
    let deck = &out.text;
    let link = deck
        .lines()
        .find(|l| l.starts_with("Vferro_link"))
        .unwrap_or_default();
    assert!(link.contains(" out[2] "), "{deck}");
    assert!(link.ends_with(" 0"), "{deck}");
    let dac = deck
        .lines()
        .find(|l| l.starts_with("Aferro_dac"))
        .unwrap_or_default();
    assert!(
        !dac.contains("out[2]"),
        "no brackets inside a vector: {dac}"
    );
    Ok(())
}

#[test]
fn digital_only_nets_and_hand_placed_devices_get_no_converter() -> Result<(), NetlistError> {
    let (lib, sch) = mixed_sheet();
    let out = generate_spice(&sch, &lib, &SpiceOptions::default())?;
    let nets: Vec<&str> = out.cosim.bridges.iter().map(|b| b.net.as_str()).collect();
    assert!(!nets.contains(&"dig"));
    assert!(!nets.contains(&"xnet"));
    let digital: Vec<&str> = out
        .cosim
        .digital_nodes
        .iter()
        .map(|n| n.net.as_str())
        .collect();
    assert!(digital.contains(&"dig"), "{digital:?}");
    assert!(digital.contains(&"xnet"), "{digital:?}");

    let blocks: Vec<(&str, &str, &str)> = out
        .cosim
        .blocks
        .iter()
        .map(|b| (b.instance.as_str(), b.module.as_str(), b.language.as_str()))
        .collect();
    assert!(blocks.contains(&("U1", "blk", "verilog")), "{blocks:?}");
    assert!(blocks.contains(&("U3", "sink", "verilog")), "{blocks:?}");
    assert_eq!(
        out.cosim.blocks.first().map(|b| b.sources.clone()),
        Some(vec!["rtl/blk.v".to_owned()])
    );
    Ok(())
}
