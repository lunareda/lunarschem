// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::hdl` through the public API.

use lunarschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Schematic, Symbol, Wire,
};
use lunarschem_netlist::NetlistError;
use lunarschem_netlist::hdl::{
    collapse_verilog_bus, collect_verilog_signals, parse_spice_eng_number, sanitize_hdl_ident,
    split_bus_name,
};
use std::collections::BTreeMap;

#[test]
fn splits_bus_names_and_sanitizes_identifiers() {
    assert_eq!(split_bus_name("A[3:0]"), ("A", Some("3:0")));
    assert_eq!(split_bus_name("A[2]"), ("A", Some("2")));
    assert_eq!(split_bus_name("LDY1[7:0][1:0]"), ("LDY1", Some("7:0][1:0")));
    assert_eq!(
        split_bus_name("DATA_OUT[width-1:0]"),
        ("DATA_OUT", Some("width-1:0"))
    );
    assert_eq!(split_bus_name("CLK"), ("CLK", None));
    assert_eq!(split_bus_name("BROKEN["), ("BROKEN[", None));

    assert_eq!(sanitize_hdl_ident("#net1"), "net1");
    assert_eq!(sanitize_hdl_ident("X[0]"), "X_0");
    assert_eq!(sanitize_hdl_ident("cell(a,b)"), "cell_a_b");
}

#[test]
fn converts_spice_engineering_numbers_while_preserving_verilog_literals() {
    assert_eq!(parse_spice_eng_number("10k").as_deref(), Some("10000"));
    assert_eq!(parse_spice_eng_number("1.5meg").as_deref(), Some("1500000"));
    assert_eq!(parse_spice_eng_number("100p").as_deref(), Some("1e-10"));
    assert_eq!(parse_spice_eng_number("5u").as_deref(), Some("5e-6"));
    assert_eq!(parse_spice_eng_number("0.18u").as_deref(), Some("1.8e-7"));
    assert_eq!(parse_spice_eng_number("3.3m").as_deref(), Some("0.0033"));
    assert_eq!(parse_spice_eng_number("4'b1010"), None);
    assert_eq!(parse_spice_eng_number("200"), None);
    assert_eq!(parse_spice_eng_number("width"), None);
}

#[test]
fn collapses_contiguous_full_slice_and_concat_verilog_buses() {
    let mut widths = BTreeMap::new();
    widths.insert("bcd0".to_owned(), 4);

    let full: Vec<String> = (0..4).rev().map(|i| format!("bcd0[{i}]")).collect();
    assert_eq!(collapse_verilog_bus(&full, &widths, false), "bcd0");

    let slice: Vec<String> = (1..=2).rev().map(|i| format!("bcd0[{i}]")).collect();
    assert_eq!(collapse_verilog_bus(&slice, &widths, false), "bcd0[2:1]");

    let mixed = vec![
        "A[3]".to_owned(),
        "A[2]".to_owned(),
        "B".to_owned(),
        "A[0]".to_owned(),
    ];
    assert_eq!(
        collapse_verilog_bus(&mixed, &widths, false),
        "{A[3],A[2],B,A[0]}"
    );
    assert_eq!(
        collapse_verilog_bus(&mixed, &widths, true),
        "{A[3:2],B,A[0]}"
    );
}

#[test]
fn collects_internal_verilog_signals_and_skips_ports() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    let mut ipin = Symbol::default();
    ipin.props.set("type", "ipin");
    ipin.pins
        .push(Pin::new("p", PinDirection::In, Point::new(0.0, 0.0)));
    lib.insert_symbol("ipin.sym", ipin);

    let mut lab = Symbol::default();
    lab.props.set("type", "label");
    lab.pins
        .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
    lib.insert_symbol("lab_pin.sym", lab);

    let mut sch = Schematic::default();
    let mut p_in = PropsBuilder::new().kv("name", "p1").kv("lab", "ibin[7:0]");
    sch.instances.push(Instance {
        symbol: "ipin.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: lunarschem_core::Rotation::default(),
        flip: false,
        props: p_in.take(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let mut reg_lab = PropsBuilder::new()
        .kv("name", "l1")
        .kv("lab", "ibinh[7:0]")
        .kv("verilog_type", "reg");
    sch.instances.push(Instance {
        symbol: "lab_pin.sym".into(),
        pos: Point::new(40.0, 0.0),
        rot: lunarschem_core::Rotation::default(),
        flip: false,
        props: reg_lab.take(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    sch.wires.push(Wire {
        a: Point::new(40.0, 0.0),
        b: Point::new(80.0, 0.0),
        props: Properties::default(),
    });

    let graph = lunarschem_netlist::extract_connectivity(&sch, &lib)?;
    let (decls, widths) = collect_verilog_signals(&graph, &sch, &lib);
    assert_eq!(decls.len(), 1);
    assert_eq!(decls[0].base_name, "ibinh");
    assert_eq!(decls[0].sig_type, "reg");
    assert_eq!(decls[0].range.as_deref(), Some("7:0"));
    assert_eq!(widths.get("ibinh"), Some(&8));
    assert!(!widths.contains_key("ibin"));

    // Named net with noconn marker and no device pins still emits its declaration.
    let mut noconn_sym = Symbol::default();
    noconn_sym.props.set("type", "noconn");
    noconn_sym
        .pins
        .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
    lib.insert_symbol("noconn.sym", noconn_sym);

    let mut sch2 = Schematic::default();
    let mut reg_only = PropsBuilder::new()
        .kv("name", "l_nc")
        .kv("lab", "A_A")
        .kv("verilog_type", "reg");
    sch2.instances.push(Instance {
        symbol: "lab_pin.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: lunarschem_core::Rotation::default(),
        flip: false,
        props: reg_only.take(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    sch2.instances.push(Instance {
        symbol: "noconn.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: lunarschem_core::Rotation::default(),
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let g2 = lunarschem_netlist::extract_connectivity(&sch2, &lib)?;
    let (decls2, _) = collect_verilog_signals(&g2, &sch2, &lib);
    assert_eq!(decls2.len(), 1);
    assert_eq!(decls2[0].base_name, "A_A");
    assert_eq!(decls2[0].sig_type, "reg");
    Ok(())
}

struct PropsBuilder(Properties);

impl PropsBuilder {
    fn new() -> Self {
        Self(Properties::default())
    }
    fn kv(mut self, k: &str, v: &str) -> Self {
        self.0.set(k, v);
        self
    }
    fn take(&mut self) -> Properties {
        std::mem::take(&mut self.0)
    }
}
