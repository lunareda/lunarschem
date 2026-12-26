// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL blocks in a SPICE netlist: converters go only where a block meets an analog
//! net.

use lunarschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
    Wire,
};
use lunarschem_netlist::NetlistError;
use lunarschem_netlist::spice::{SpiceOptions, generate_spice};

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
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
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
    assert!(deck.contains("[ain] [ain_d] lunar_adc_default"), "{deck}");
    assert!(
        deck.contains("[pad] [pad_d] null lunar_bidi_default"),
        "{deck}"
    );
    assert!(deck.contains(".model lunar_cosim_blk d_cosim"), "{deck}");
    assert!(deck.contains("simulation=\"lunar-cosim:blk\""), "{deck}");
    Ok(())
}

#[test]
fn a_bracketed_analog_net_gets_a_plain_alias() -> Result<(), NetlistError> {
    let (lib, sch) = mixed_sheet();
    let out = generate_spice(&sch, &lib, &SpiceOptions::default())?;
    let deck = &out.text;
    let link = deck
        .lines()
        .find(|l| l.starts_with("Vlunar_link"))
        .unwrap_or_default();
    assert!(link.contains(" out[2] "), "{deck}");
    assert!(link.ends_with(" 0"), "{deck}");
    let dac = deck
        .lines()
        .find(|l| l.starts_with("Alunar_dac"))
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

#[test]
fn connect_rules_choose_levels_and_problems_are_reported() -> Result<(), NetlistError> {
    use lunarschem_netlist::{ConnectRule, LogicFamily};

    let (mut lib, mut sch) = mixed_sheet();
    // A voltage source on the inout net, and a block with an open pin.
    lib.insert_symbol(
        "vsrc.sym",
        device_sym(
            "vsource",
            "@name @pinlist @value",
            "name=V1 value=1",
            &[("P", 0.0, -30.0), ("M", 0.0, 30.0)],
        ),
    );
    sch.instances.push(inst("vsrc.sym", 0.0, -140.0, "V1"));
    sch.wires.push(wire((0.0, -110.0), (0.0, -170.0), "pad"));
    sch.instances.push(inst("sink.sym", 400.0, 400.0, "U9"));

    let mut options = SpiceOptions::default();
    options.logic_families.insert(
        "io33".into(),
        LogicFamily {
            out_high: "3.3".into(),
            in_low: "1.65".into(),
            in_high: "1.65".into(),
            ..LogicFamily::default()
        },
    );
    options.connect_rules.push(ConnectRule {
        name: "io".into(),
        family: "io33".into(),
        nets: vec!["pad*".into()],
        direction: String::new(),
    });
    options.connect_rules.push(ConnectRule {
        name: "slow".into(),
        family: "missing".into(),
        nets: vec!["ain".into()],
        direction: "in".into(),
    });
    let out = generate_spice(&sch, &lib, &options)?;
    let deck = &out.text;

    let pad = out.cosim.bridges.iter().find(|b| b.net == "pad");
    assert_eq!(
        pad.map(|b| (b.family.as_str(), b.rule.as_str())),
        Some(("io33", "io"))
    );
    assert!(
        deck.contains("lunar_bidi_io33 bidi_bridge(in_low=1.65 in_high=1.65"),
        "{deck}"
    );
    let warnings = out.cosim.warnings.join("\n");
    assert!(
        warnings.contains("`pad`") && warnings.contains("voltage source"),
        "{warnings}"
    );
    assert!(warnings.contains("logic family `missing`"), "{warnings}");
    assert!(
        warnings.contains("pin `i` of Verilog or VHDL block `U9`"),
        "{warnings}"
    );
    Ok(())
}

/// For LVS a block is a cell with all its pins, also the supplies that its code has not; for a run it is code.
#[test]
fn a_block_is_a_cell_for_lvs() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    let pins = [
        ("d[1:0]", PinDirection::In, -20.0, 0.0),
        ("VPWR", PinDirection::InOut, 0.0, 20.0),
    ];
    let mut block = block_sym("adder", &pins);
    if let Some(supply) = block.pins.last_mut() {
        supply.props.set("verilog_ignore", "true");
    }
    // The order that the symbol gives its pins counts for the call and the cell.
    for (pin, number) in block.pins.iter_mut().zip(["2", "1"]) {
        pin.props.set("sim_pinnumber", number);
    }
    lib.insert_symbol("adder.sym", block);
    let mut sheet = Schematic::default();
    sheet.instances.push(inst("adder.sym", 0.0, 0.0, "U1"));
    sheet
        .wires
        .push(wire((-20.0, 0.0), (-60.0, 0.0), "in[1:0]"));
    sheet.wires.push(wire((0.0, 20.0), (0.0, 60.0), "VDD"));
    let options = SpiceOptions::default();
    let run = generate_spice(&sheet, &lib, &options)?;
    assert!(run.text.contains("AU1 [") && !run.text.contains("VDD"));
    let options = SpiceOptions {
        lvs_netlist: true,
        ..options
    };
    let lvs = generate_spice(&sheet, &lib, &options)?;
    assert!(
        lvs.text.contains("XU1 VDD in[1] in[0] adder"),
        "{}",
        lvs.text
    );
    assert!(
        lvs.text.contains(".subckt adder VPWR d[1] d[0]"),
        "{}",
        lvs.text
    );
    assert_eq!(lvs.hdl_cells, ["adder"]);
    Ok(())
}
