// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::vhdl_format` through the public API.

use lunarschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
    SymbolResolver, Wire,
};
use lunarschem_netlist::NetlistError;
use lunarschem_netlist::verilog_format::VerilogFormatConfig;
use lunarschem_netlist::vhdl_format::{
    VhdlPortDecl, collapse_vhdl_bus, emit_vhdl_header, extract_vhdl_generics, format_vhdl_instance,
    format_vhdl_vector_type,
};
use std::collections::BTreeMap;

#[test]
fn formats_vhdl_vector_types_and_collapses_buses() {
    assert_eq!(
        format_vhdl_vector_type("std_logic", "7:0", None),
        "std_logic_vector (7 downto 0)"
    );
    assert_eq!(
        format_vhdl_vector_type("std_logic", "0:7", None),
        "std_logic_vector (0 to 7)"
    );
    assert_eq!(
        format_vhdl_vector_type("std_logic", "width-1:0", None),
        "std_logic_vector (width-1 downto 0)"
    );
    assert_eq!(
        format_vhdl_vector_type("my_array", "3:0", None),
        "my_array (3 downto 0)"
    );

    let mut widths = BTreeMap::new();
    widths.insert("DIN".to_owned(), 4);
    let full: Vec<String> = (0..4).rev().map(|i| format!("DIN[{i}]")).collect();
    assert_eq!(collapse_vhdl_bus(&full, &widths), "DIN");

    let slice = vec!["DIN[3]".to_owned(), "DIN[2]".to_owned()];
    assert_eq!(collapse_vhdl_bus(&slice, &widths), "DIN(3 downto 2)");

    let concat = vec!["A[1]".to_owned(), "B".to_owned()];
    assert_eq!(collapse_vhdl_bus(&concat, &widths), "( A(1) & B )");
}

#[test]
fn emits_vhdl_headers_primitives_and_component_instantiations() -> Result<(), NetlistError> {
    let mut sym = Symbol::default();
    sym.props.set(
        "template",
        "name=x1 width=8 delay=\"400 ps\" datafile=ram.list",
    );
    sym.props.set("generic_type", "delay=time datafile=string");
    let gens = extract_vhdl_generics(&sym);
    let ports = vec![VhdlPortDecl {
        raw_name: "DATA_OUT[width-1:0]".into(),
        base_name: "DATA_OUT".into(),
        range: Some("width-1:0".into()),
        direction: PinDirection::Out,
        sig_type: "std_logic".into(),
        value: None,
    }];
    let mut header = String::new();
    emit_vhdl_header(&mut header, "component", "sync_reg", &gens, &ports, &[]);
    assert!(header.contains("component sync_reg\ngeneric ("));
    assert!(header.contains("  width : integer := 8 ;"));
    assert!(header.contains("  delay : time := 400 ps ;"));
    assert!(header.contains("  datafile : string := \"ram.list\""));
    assert!(header.contains("  DATA_OUT : out std_logic_vector (width-1 downto 0)"));
    assert!(header.contains("end component ;"));

    let mut lib = MemoryLibrary::default();
    let mut nd2 = Symbol::default();
    nd2.props.set("type", "gate");
    nd2.props.set(
        "vhdl_format",
        "@@Y <= @@A[max:0] nand @@B[max:0] after @del ps;",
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
    let nd2_sym = lib
        .resolve_symbol("nd2.sym")
        .ok_or_else(|| NetlistError::Unsupported("missing nd2".into()))?;
    let mut diags = Vec::new();
    let lines = format_vhdl_instance(
        0,
        &sch.instances[0],
        nd2_sym,
        &graph,
        "top",
        "",
        &BTreeMap::new(),
        VerilogFormatConfig::default(),
        None,
        &mut diags,
    )?;
    assert_eq!(lines, vec!["Y_NAND <= A nand B after 120 ps;"]);
    Ok(())
}
