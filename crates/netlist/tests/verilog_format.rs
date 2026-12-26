// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::verilog_format` through the public API.

use lunarschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
    SymbolResolver, Wire,
};
use lunarschem_netlist::NetlistError;
use lunarschem_netlist::verilog_format::{
    VerilogFormatConfig, VerilogParamDecl, VerilogPortDecl, emit_verilog_module_header,
    format_verilog_instance,
};
use std::collections::BTreeMap;

#[test]
fn emits_verilog_1995_and_2001_module_headers() {
    let ports = vec![
        VerilogPortDecl {
            raw_name: "oseg[6:0]".into(),
            base_name: "oseg".into(),
            range: Some("6:0".into()),
            direction: PinDirection::Out,
            sig_type: "reg".into(),
            value: None,
        },
        VerilogPortDecl {
            raw_name: "en".into(),
            base_name: "en".into(),
            range: None,
            direction: PinDirection::In,
            sig_type: "wire".into(),
            value: None,
        },
    ];
    let params = vec![
        VerilogParamDecl {
            name: "width".into(),
            value: "8".into(),
        },
        VerilogParamDecl {
            name: "datafile".into(),
            value: "\"ram.list\"".into(),
        },
    ];

    let mut v1995 = String::new();
    emit_verilog_module_header(&mut v1995, "top", &ports, &params, false);
    assert!(v1995.contains("module top (\n  oseg ,\n  en\n);"));
    assert!(v1995.contains("  parameter   width = 8 ;"));
    assert!(v1995.contains("  output [6:0] oseg ;\n  reg [6:0] oseg ;"));

    let mut v2001 = String::new();
    emit_verilog_module_header(&mut v2001, "top", &ports, &params, true);
    assert!(v2001.contains("#(\n  parameter width = 8,\n  parameter datafile = \"ram.list\"\n)"));
    assert!(v2001.contains("(\n  output reg [6:0] oseg,\n  input wire en\n);"));
}

/// Each of the two gates `x[1:0]` has a pin of four bits.
#[test]
fn a_row_of_primitives_keeps_all_bits_of_a_bus_pin() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    let mut buf = Symbol::default();
    buf.props.set("type", "primitive");
    buf.props.set("verilog_format", "buf4 @name (@@A[3:0]);");
    let pin = Pin::new("A[3:0]", PinDirection::In, Point::new(0.0, 0.0));
    buf.pins.push(pin);
    lib.insert_symbol("buf4.sym", buf);
    let mut sch = Schematic::default();
    let mut props = Properties::default();
    props.set("name", "x[1:0]");
    sch.instances.push(Instance {
        symbol: "buf4.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut props = Properties::default();
    props.set("lab", "D[7:0]");
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(-80.0, 0.0),
        props,
    });
    let out = lunarschem_netlist::generate_verilog(&sch, &lib, &Default::default())?;
    for want in ["D[7:4]", "D[3:0]"] {
        assert!(out.text.contains(&format!("({want})")), "{}", out.text);
    }
    Ok(())
}

#[test]
fn formats_verilog_primitive_with_symbolic_pin_bus_and_escaped_comma() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    let mut nd2 = Symbol::default();
    nd2.props.set("type", "gate");
    nd2.props.set(
        "verilog_format",
        "assign #@del @@Y = ~( @@A[max:0] & @@B[max:0] );",
    );
    nd2.props.set("template", "name=a1 del=120");
    nd2.pins
        .push(Pin::new("Y", PinDirection::Out, Point::new(40.0, 0.0)));
    nd2.pins.push(Pin::new(
        "A[max:0]",
        PinDirection::In,
        Point::new(-40.0, -20.0),
    ));
    nd2.pins.push(Pin::new(
        "B[max:0]",
        PinDirection::In,
        Point::new(-40.0, 20.0),
    ));
    lib.insert_symbol("nd2.sym", nd2);

    let mut sch = Schematic::default();
    let mut props = Properties::default();
    props.set("name", "x2");
    sch.instances.push(Instance {
        symbol: "nd2.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    for (y, lab) in [(0.0, "Y_NAND"), (-20.0, "A"), (20.0, "B")] {
        let mut wp = Properties::default();
        wp.set("lab", lab);
        sch.wires.push(Wire {
            a: Point::new(if y == 0.0 { 40.0 } else { -40.0 }, y),
            b: Point::new(if y == 0.0 { 80.0 } else { -80.0 }, y),
            props: wp,
        });
    }

    let graph = lunarschem_netlist::extract_connectivity(&sch, &lib)?;
    let sym = lib
        .resolve_symbol("nd2.sym")
        .ok_or_else(|| NetlistError::Unsupported("missing symbol".into()))?;
    let mut diags = Vec::new();
    let lines = format_verilog_instance(
        0,
        &sch.instances[0],
        sym,
        &graph,
        "top",
        "",
        &BTreeMap::new(),
        VerilogFormatConfig::default(),
        None,
        &mut diags,
    )?;
    assert_eq!(lines, vec!["assign #120 Y_NAND = ~( A & B );"]);
    Ok(())
}

#[test]
fn formats_vectorized_structural_module_instantiation() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    let mut inv = Symbol::default();
    inv.props.set("type", "subcircuit");
    inv.props
        .set("template", "name=x1 del=200 delay=\"200 ps\"");
    inv.props.set("generic_type", "delay=time");
    inv.pins
        .push(Pin::new("A", PinDirection::In, Point::new(-20.0, 0.0)));
    inv.pins
        .push(Pin::new("Y", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("inv.sym", inv);

    let mut sch = Schematic::default();
    let mut props = Properties::default();
    props.set("name", "X[1:0]");
    props.set("del", "10k");
    props.set("delay", "500 ps");
    sch.instances.push(Instance {
        symbol: "inv.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut wa = Properties::default();
    wa.set("lab", "IN[1:0]");
    sch.wires.push(Wire {
        a: Point::new(-20.0, 0.0),
        b: Point::new(-60.0, 0.0),
        props: wa,
    });
    let mut wy = Properties::default();
    wy.set("lab", "OUT[1:0]");
    sch.wires.push(Wire {
        a: Point::new(20.0, 0.0),
        b: Point::new(60.0, 0.0),
        props: wy,
    });

    let graph = lunarschem_netlist::extract_connectivity(&sch, &lib)?;
    let sym = lib
        .resolve_symbol("inv.sym")
        .ok_or_else(|| NetlistError::Unsupported("missing symbol".into()))?;
    let mut diags = Vec::new();
    let lines = format_verilog_instance(
        0,
        &sch.instances[0],
        sym,
        &graph,
        "top",
        "",
        &BTreeMap::new(),
        VerilogFormatConfig::default(),
        None,
        &mut diags,
    )?;
    let joined = lines.join("\n");
    assert!(joined.contains(".del ( 10000 )"));
    assert!(!joined.contains("delay"));
    assert!(joined.contains("X_1 (\n .A( IN[1] ),\n .Y( OUT[1] )\n);"));
    assert!(joined.contains("X_0 (\n .A( IN[0] ),\n .Y( OUT[0] )\n);"));
    Ok(())
}
