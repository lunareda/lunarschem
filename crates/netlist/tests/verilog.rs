// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_netlist::verilog` through the public API.

use ferroschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
    Wire,
};
use ferroschem_netlist::NetlistError;
use ferroschem_netlist::verilog::{VerilogOptions, generate_verilog};

fn port_sym(kind: &str) -> Symbol {
    let mut s = Symbol::default();
    s.props.set("type", kind);
    s.pins
        .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
    s
}

#[test]
fn generates_hierarchical_verilog_1995_and_2001_with_split_files() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    lib.insert_symbol("ipin.sym", port_sym("ipin"));
    lib.insert_symbol("opin.sym", port_sym("opin"));

    let mut inv_sym = Symbol::default();
    inv_sym.props.set("type", "subcircuit");
    inv_sym.props.set("verilog_stop", "true");
    inv_sym.props.set("template", "name=x1 del=200");
    inv_sym
        .pins
        .push(Pin::new("A", PinDirection::In, Point::new(-20.0, 0.0)));
    inv_sym
        .pins
        .push(Pin::new("Y", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("inv.sym", inv_sym);

    let mut inv_sch = Schematic::default();
    inv_sch.netlist_blocks.set("verilog", "assign #del Y = ~A;");
    lib.insert_schematic("inv.sch", inv_sch);

    let mut top = Schematic::default();
    let mut p_in = Properties::default();
    p_in.set("name", "p1");
    p_in.set("lab", "IN[1:0]");
    top.instances.push(Instance {
        symbol: "ipin.sym".into(),
        pos: Point::new(-20.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: p_in,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut p_out = Properties::default();
    p_out.set("name", "p2");
    p_out.set("lab", "OUT[1:0]");
    top.instances.push(Instance {
        symbol: "opin.sym".into(),
        pos: Point::new(20.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: p_out,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut x1 = Properties::default();
    x1.set("name", "U[1:0]");
    x1.set("del", "50");
    top.instances.push(Instance {
        symbol: "inv.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: x1,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let v95 = generate_verilog(
        &top,
        &lib,
        &VerilogOptions {
            top_name: "top_chip".into(),
            verilog_2001: false,
            split_files: true,
            ..Default::default()
        },
    )?;
    assert_eq!(v95.modules, vec!["top_chip", "inv"]);
    assert!(v95.files.contains_key("top_chip.v"));
    assert!(v95.files.contains_key("inv.v"));
    assert!(v95.text.contains("module top_chip (\n  OUT ,\n  IN\n);"));
    assert!(v95.text.contains("  output [1:0] OUT ;"));
    assert!(v95.text.contains("U_1 (\n .A( IN[1] ),\n .Y( OUT[1] )\n);"));
    assert!(v95.text.contains("  parameter   del = 200 ;"));
    assert!(v95.text.contains("assign #del Y = ~A;"));

    let v2001 = generate_verilog(
        &top,
        &lib,
        &VerilogOptions {
            top_name: "top_chip".into(),
            ..Default::default()
        },
    )?;
    assert!(
        v2001
            .text
            .contains("  output wire [1:0] OUT,\n  input wire [1:0] IN")
    );
    assert!(v2001.text.contains("#(\n  parameter del = 200\n)"));
    Ok(())
}

#[test]
fn respects_verilog_sym_def_ignore_short_and_cycle_detection() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    let mut blackbox = Symbol::default();
    blackbox.props.set("type", "subcircuit");
    blackbox.props.set(
        "verilog_sym_def",
        "module bb(input a, output y);\nendmodule",
    );
    blackbox
        .pins
        .push(Pin::new("a", PinDirection::In, Point::new(0.0, 0.0)));
    blackbox
        .pins
        .push(Pin::new("y", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("bb.sym", blackbox);

    let mut skipped = Symbol::default();
    skipped.props.set("type", "subcircuit");
    skipped.props.set("verilog_ignore", "true");
    skipped
        .pins
        .push(Pin::new("a", PinDirection::In, Point::new(0.0, 0.0)));
    lib.insert_symbol("skip.sym", skipped);

    let mut sch = Schematic::default();
    let mut p_bb = Properties::default();
    p_bb.set("name", "XBB");
    sch.instances.push(Instance {
        symbol: "bb.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: p_bb,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut p_skip = Properties::default();
    p_skip.set("name", "XSKIP");
    sch.instances.push(Instance {
        symbol: "skip.sym".into(),
        pos: Point::new(100.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: p_skip,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut wa = Properties::default();
    wa.set("lab", "sig_a");
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(-20.0, 0.0),
        props: wa,
    });

    let out = generate_verilog(&sch, &lib, &VerilogOptions::default())?;
    assert!(out.text.contains("module bb(input a, output y);"));
    assert!(!out.text.contains("XSKIP"));

    // Self-recursive subcircuit must trigger SubcircuitCycle.
    let mut cyc_sym = Symbol::default();
    cyc_sym.props.set("type", "subcircuit");
    cyc_sym
        .pins
        .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
    lib.insert_symbol("cyc.sym", cyc_sym);
    let mut cyc_sch = Schematic::default();
    let mut cp = Properties::default();
    cp.set("name", "XREC");
    cyc_sch.instances.push(Instance {
        symbol: "cyc.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: cp,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    lib.insert_schematic("cyc.sch", cyc_sch);

    let mut top_cyc = Schematic::default();
    let mut tp = Properties::default();
    tp.set("name", "X0");
    top_cyc.instances.push(Instance {
        symbol: "cyc.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: tp,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let Err(err) = generate_verilog(&top_cyc, &lib, &VerilogOptions::default()) else {
        return Err(NetlistError::Unsupported("expected cycle error".to_owned()));
    };
    assert!(matches!(err, NetlistError::SubcircuitCycle { .. }));

    // Cycle back to top sheet (cyc_a -> cyc_b -> cyc_a).
    let mut cyc_lib = MemoryLibrary::new();
    for name in ["cyc_a", "cyc_b"] {
        let mut sym = Symbol::default();
        sym.props.set("type", "subcircuit");
        cyc_lib.insert_symbol(format!("{name}.sym"), sym);
    }
    let mut cyc_a = Schematic::default();
    let mut pb = Properties::new();
    pb.set("name", "xb");
    cyc_a.instances.push(Instance {
        symbol: "cyc_b.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: pb,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut cyc_b = Schematic::default();
    let mut pa = Properties::new();
    pa.set("name", "xa");
    cyc_b.instances.push(Instance {
        symbol: "cyc_a.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: pa,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    cyc_lib.insert_schematic("cyc_a.sch", cyc_a.clone());
    cyc_lib.insert_schematic("cyc_b.sch", cyc_b);
    let Err(top_err) = generate_verilog(
        &cyc_a,
        &cyc_lib,
        &VerilogOptions {
            top_name: "cyc_a.sch".into(),
            ..VerilogOptions::default()
        },
    ) else {
        return Err(NetlistError::Unsupported("expected cycle error".to_owned()));
    };
    assert!(matches!(
        top_err,
        NetlistError::SubcircuitCycle { chain }
            if chain == vec!["cyc_a", "cyc_b", "cyc_a"]
    ));
    Ok(())
}

#[test]
fn an_open_bus_pin_gets_a_plain_wire_declaration() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    let mut block = Symbol::default();
    block.props.set("type", "hdl");
    block.props.set("template", "name=U1");
    block
        .pins
        .push(Pin::new("q[3:0]", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("counter.fsym", block);

    let mut top = Schematic::default();
    let mut props = Properties::new();
    props.set("name", "U1");
    top.instances.push(Instance {
        symbol: "counter.fsym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let out = generate_verilog(
        &top,
        &lib,
        &VerilogOptions {
            top_name: "open_top".into(),
            ..VerilogOptions::default()
        },
    )?;
    let declared = out
        .text
        .lines()
        .find(|l| l.trim_start().starts_with("wire [3:0]"))
        .unwrap_or("");
    assert!(!declared.is_empty(), "{}", out.text);
    assert_eq!(declared.matches('[').count(), 1, "{}", out.text);
    assert!(out.text.contains(".q("), "{}", out.text);
    Ok(())
}

/// A pin named `d[1]` is on a bit of the port `d[3:0]`: declaring it again is an error in Verilog.
#[test]
fn a_bit_of_a_port_is_not_declared_again() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    let mut sheet = Schematic::default();
    for (kind, name, lab, x) in [("ipin", "p1", "d[3:0]", 0.0), ("label", "l1", "d[1]", 80.0)] {
        let mut symbol = Symbol::default();
        symbol.props.set("type", kind);
        let pin = Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0));
        symbol.pins.push(pin);
        lib.insert_symbol(format!("{kind}.sym"), symbol);
        sheet.instances.push(placed(
            &format!("{kind}.sym"),
            &[("name", name), ("lab", lab)],
            x,
        ));
    }
    let mut gate = Symbol::default();
    gate.props.set("type", "primitive");
    gate.props.set("verilog_format", "buf @name ( o , @@a );");
    gate.pins
        .push(Pin::new("a", PinDirection::In, Point::new(-20.0, 0.0)));
    lib.insert_symbol("gate.sym", gate);
    sheet
        .instances
        .push(placed("gate.sym", &[("name", "u1")], 100.0));
    let out = generate_verilog(&sheet, &lib, &VerilogOptions::default())?;
    assert!(out.text.contains("input wire [3:0] d"), "{}", out.text);
    assert_eq!(out.text.matches("wire ").count(), 1, "{}", out.text);
    assert!(out.text.contains("d[1]"), "{}", out.text);
    Ok(())
}

fn placed(symbol: &str, properties: &[(&str, &str)], x: f64) -> Instance {
    let mut props = Properties::new();
    for (key, value) in properties {
        props.set(*key, *value);
    }
    Instance {
        symbol: symbol.to_owned(),
        pos: Point::new(x, 0.0),
        rot: Rotation::default(),
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    }
}
