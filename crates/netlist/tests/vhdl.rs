// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_netlist::vhdl` through the public API.

use ferroschem_core::{
    Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation, Schematic, Symbol,
};
use ferroschem_netlist::NetlistError;
use ferroschem_netlist::vhdl::{VhdlOptions, generate_vhdl};

fn port_sym(kind: &str) -> Symbol {
    let mut s = Symbol::default();
    s.props.set("type", kind);
    s.pins
        .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
    s
}

fn directive_sym(kind: &str) -> Symbol {
    let mut s = Symbol::default();
    s.props.set("type", kind);
    s
}

#[test]
fn generates_hierarchical_vhdl_with_raw_directives_and_split_files() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::default();
    lib.insert_symbol("ipin.sym", port_sym("ipin"));
    lib.insert_symbol("opin.sym", port_sym("opin"));
    lib.insert_symbol("use.sym", directive_sym("use"));
    lib.insert_symbol("arch_declarations.sym", directive_sym("arch_declarations"));

    let mut inv_sym = Symbol::default();
    inv_sym.props.set("type", "subcircuit");
    inv_sym.props.set("vhdl_stop", "true");
    inv_sym.props.set("template", "name=x1 delay=\"100 ps\"");
    inv_sym.props.set("generic_type", "delay=time");
    inv_sym
        .pins
        .push(Pin::new("A[3:0]", PinDirection::In, Point::new(-20.0, 0.0)));
    inv_sym
        .pins
        .push(Pin::new("Y[3:0]", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("inv4.sym", inv_sym);

    let mut inv_sch = Schematic::default();
    inv_sch.instances.push(Instance {
        symbol: "arch_declarations.sym".into(),
        pos: Point::default(),
        rot: Rotation::default(),
        flip: false,
        props: Properties::default(),
        raw_text: Some("signal tmp : std_logic_vector(3 downto 0);".into()),
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    inv_sch
        .netlist_blocks
        .set("vhdl", "Y <= not A after delay;");
    lib.insert_schematic("inv4.sch", inv_sch);

    let mut top = Schematic::default();
    top.instances.push(Instance {
        symbol: "use.sym".into(),
        pos: Point::default(),
        rot: Rotation::default(),
        flip: false,
        props: Properties::default(),
        raw_text: Some("library ieee;\nuse ieee.std_logic_1164.all;".into()),
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut p_in = Properties::default();
    p_in.set("name", "p1");
    p_in.set("lab", "DIN[3:0]");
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
    p_out.set("lab", "DOUT[3:0]");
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
    let mut u1 = Properties::default();
    u1.set("name", "U1");
    u1.set("delay", "250 ps");
    top.instances.push(Instance {
        symbol: "inv4.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::default(),
        flip: false,
        props: u1,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let out = generate_vhdl(
        &top,
        &lib,
        &VhdlOptions {
            top_name: "top_vhdl".into(),
            split_files: true,
            ..Default::default()
        },
    )?;
    assert_eq!(out.entities, vec!["top_vhdl", "inv4"]);
    assert!(out.files.contains_key("top_vhdl.vhdl"));
    assert!(out.files.contains_key("inv4.vhdl"));
    assert!(
        out.text
            .contains("library ieee;\nuse ieee.std_logic_1164.all;")
    );
    assert!(
        out.text
            .contains("DOUT : out std_logic_vector (3 downto 0) ;")
    );
    assert!(out.text.contains("component inv4"));
    assert!(
        out.text
            .contains("U1 : inv4\ngeneric map (\n   delay => 250 ps\n)")
    );
    assert!(out.text.contains("A => DIN(3 downto 0)"));
    assert!(
        out.text
            .contains("signal tmp : std_logic_vector(3 downto 0);")
    );
    assert!(out.text.contains("Y <= not A after delay;"));
    Ok(())
}

#[test]
fn detects_vhdl_subcircuit_cycles() {
    let mut lib = MemoryLibrary::default();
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
        pos: Point::default(),
        rot: Rotation::default(),
        flip: false,
        props: cp,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    lib.insert_schematic("cyc.sch", cyc_sch);

    let mut top = Schematic::default();
    let mut tp = Properties::default();
    tp.set("name", "X0");
    top.instances.push(Instance {
        symbol: "cyc.sym".into(),
        pos: Point::default(),
        rot: Rotation::default(),
        flip: false,
        props: tp,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let err = generate_vhdl(&top, &lib, &VhdlOptions::default());
    assert!(matches!(err, Err(NetlistError::SubcircuitCycle { .. })));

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
        pos: Point::default(),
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
        pos: Point::default(),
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
    let top_err = generate_vhdl(
        &cyc_a,
        &cyc_lib,
        &VhdlOptions {
            top_name: "cyc_a.sch".into(),
            ..VhdlOptions::default()
        },
    );
    assert!(matches!(
        top_err,
        Err(NetlistError::SubcircuitCycle { chain })
            if chain == vec!["cyc_a", "cyc_b", "cyc_a"]
    ));
}
