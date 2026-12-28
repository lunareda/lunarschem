// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::spice` through the public API.

use lunarschem_core::{
    InlineEvaluator, Instance, MemoryLibrary, Pin, PinDirection, Point, Properties, Rotation,
    Schematic, Symbol, Wire,
};
use lunarschem_netlist::NetlistError;
use lunarschem_netlist::connectivity::ConnectivityDiagnostic;
use lunarschem_netlist::spice::{SpiceOptions, generate_spice, generate_spice_with_evaluator};

fn pin_sym(sym_type: &str, dir: PinDirection, global: Option<&str>, lab: Option<&str>) -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", sym_type);
    if sym_type != "label" {
        sym.props.set("format", format!("*.{sym_type} @lab"));
    }
    if let Some(g) = global {
        sym.props.set("global", g);
    }
    if let Some(l) = lab {
        sym.props.set("template", format!("name=l1 lab={l}"));
    }
    sym.pins.push(Pin::new("p", dir, Point::new(0.0, 0.0)));
    sym
}

fn two_pin_sym(sym_type: &str, fmt: &str, templ: &str) -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", sym_type);
    sym.props.set("format", fmt);
    sym.props.set("template", templ);
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
    sym.pins
        .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
    sym
}

fn make_inst(symbol: &str, pos: Point, pairs: &[(&str, &str)]) -> Instance {
    let mut props = Properties::new();
    for &(k, v) in pairs {
        props.set(k, v);
    }
    Instance {
        symbol: symbol.into(),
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

#[test]
fn emits_flat_and_hierarchical_spice_with_globals_and_commands() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol(
        "devices/res.sym",
        two_pin_sym(
            "resistor",
            "@name @pinlist @value m=@m",
            "name=R1 value=1k m=1",
        ),
    );
    lib.insert_symbol(
        "devices/vsource.sym",
        two_pin_sym("vsource", "@name @pinlist @value", "name=V1 value=3"),
    );
    lib.insert_symbol(
        "devices/ipin.sym",
        pin_sym("ipin", PinDirection::Out, None, None),
    );
    lib.insert_symbol(
        "devices/opin.sym",
        pin_sym("opin", PinDirection::In, None, None),
    );
    lib.insert_symbol(
        "devices/gnd.sym",
        pin_sym("label", PinDirection::InOut, Some("ground"), Some("0")),
    );
    lib.insert_symbol(
        "devices/vdd.sym",
        pin_sym("label", PinDirection::InOut, Some("true"), Some("VDD")),
    );

    let mut code_sym = Symbol::default();
    code_sym.props.set("type", "netlist_commands");
    code_sym.props.set("format", "\n@value\n");
    code_sym
        .props
        .set("template", "name=s1 only_toplevel=false value=");
    lib.insert_symbol("devices/code.sym", code_sym);

    let mut buf_sym = Symbol::default();
    buf_sym.props.set("type", "subcircuit");
    buf_sym
        .props
        .set("format", "@name @pinlist @symname RVAL=@RVAL");
    buf_sym.props.set("template", "name=X1 RVAL=2k");
    buf_sym
        .pins
        .push(Pin::new("IN", PinDirection::In, Point::new(-20.0, 0.0)));
    buf_sym
        .pins
        .push(Pin::new("OUT", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("buf.sym", buf_sym);

    // Subcircuit schematic `buf.sch`: R1 between IN and OUT, plus VDD global and skipped only_toplevel code
    let mut buf_sch = Schematic::default();
    buf_sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(0.0, 10.0),
        Some("IN"),
    ));
    buf_sch.wires.push(make_wire(
        Point::new(0.0, 70.0),
        Point::new(0.0, 80.0),
        Some("OUT"),
    ));
    buf_sch.wires.push(make_wire(
        Point::new(100.0, 0.0),
        Point::new(120.0, 0.0),
        None,
    ));
    buf_sch.instances.push(make_inst(
        "devices/ipin.sym",
        Point::new(0.0, 0.0),
        &[("name", "p1"), ("lab", "IN")],
    ));
    buf_sch.instances.push(make_inst(
        "devices/opin.sym",
        Point::new(0.0, 80.0),
        &[("name", "p2"), ("lab", "OUT")],
    ));
    buf_sch.instances.push(make_inst(
        "devices/res.sym",
        Point::new(0.0, 40.0),
        &[("name", "Rsub"), ("value", "RVAL")],
    ));
    buf_sch.instances.push(make_inst(
        "devices/vdd.sym",
        Point::new(100.0, 0.0),
        &[("name", "v1")],
    ));
    buf_sch.instances.push(make_inst(
        "devices/code.sym",
        Point::new(200.0, 0.0),
        &[
            ("name", "c_top_only"),
            ("only_toplevel", "true"),
            ("value", ".tran 1n 10n"),
        ],
    ));
    lib.insert_schematic("buf.sch", buf_sch);

    // Top schematic: V1 driving X1 and X2 (deduped single `.subckt buf`)
    let mut top = Schematic::default();
    top.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(80.0, 0.0),
        Some("A"),
    ));
    top.wires.push(make_wire(
        Point::new(120.0, 0.0),
        Point::new(160.0, 0.0),
        Some("B"),
    ));
    top.wires.push(make_wire(
        Point::new(200.0, 0.0),
        Point::new(240.0, 0.0),
        Some("Y"),
    ));
    top.wires.push(make_wire(
        Point::new(0.0, 60.0),
        Point::new(20.0, 60.0),
        None,
    ));
    top.instances.push(make_inst(
        "devices/vsource.sym",
        Point::new(0.0, 30.0),
        &[("name", "V1"), ("value", "DC 1.8")],
    ));
    top.instances.push(make_inst(
        "devices/gnd.sym",
        Point::new(0.0, 60.0),
        &[("name", "g1")],
    ));
    top.instances.push(make_inst(
        "buf.sym",
        Point::new(100.0, 0.0),
        &[("name", "X1"), ("RVAL", "4.7k")],
    ));
    top.instances.push(make_inst(
        "buf.sym",
        Point::new(180.0, 0.0),
        &[("name", "X2"), ("RVAL", "10k")],
    ));
    top.instances.push(make_inst(
        "devices/code.sym",
        Point::new(0.0, 200.0),
        &[("name", "s1"), ("place", "end"), ("value", ".op")],
    ));

    let netlist = generate_spice(
        &top,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            ..SpiceOptions::default()
        },
    )?;

    assert_eq!(netlist.subcircuits, vec!["buf"]);
    assert_eq!(netlist.globals, vec!["VDD"]);
    assert!(netlist.text.contains("** sch_path: top.sch"));
    assert!(netlist.text.contains("V1 A 0 DC 1.8"));
    assert!(netlist.text.contains("X1 A B buf RVAL=4.7k"));
    assert!(netlist.text.contains("X2 B Y buf RVAL=10k"));
    assert_eq!(
        netlist.text.matches(".subckt buf IN OUT RVAL=2k").count(),
        1
    );
    assert!(netlist.text.contains("Rsub IN OUT RVAL m=1"));
    assert!(!netlist.text.contains(".tran 1n 10n"));
    assert!(netlist.text.contains(".GLOBAL VDD"));
    assert!(netlist.text.contains(".op"));
    assert!(netlist.text.ends_with(".end\n"));

    let flat = generate_spice(
        &top,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            hierarchical: false,
            ..SpiceOptions::default()
        },
    )?;
    assert!(flat.subcircuits.is_empty());
    assert!(!flat.text.contains(".subckt buf"));
    assert!(!flat.text.contains("X1 A B buf"));
    assert!(flat.text.contains("Rsub_X1 A B 4.7k m=1"));
    assert!(flat.text.contains("Rsub_X2 B Y 10k m=1"));
    assert!(flat.text.contains(".GLOBAL VDD"));
    Ok(())
}

#[test]
fn emits_pinless_subcircuit_pinless_primitive_and_global_ground() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();

    // Pinless `type=subcircuit` symbol (like sky130_tests/test_nmos.sym) backed by `.sch`.
    let mut runner_sym = Symbol::default();
    runner_sym.props.set("type", "subcircuit");
    runner_sym.props.set("format", "@name @pinlist @symname");
    runner_sym.props.set("template", "name=x1");
    lib.insert_symbol("sky130_tests/test_nmos.sym", runner_sym);

    let mut runner_sch = Schematic::default();
    runner_sch.instances.push(make_inst(
        "devices/res.sym",
        Point::new(0.0, 0.0),
        &[("name", "Rinner"), ("value", "2.2k")],
    ));
    lib.insert_schematic("sky130_tests/test_nmos.sch", runner_sch);

    lib.insert_symbol(
        "devices/res.sym",
        two_pin_sym("resistor", "@name @pinlist @value", "name=R1 value=1k"),
    );

    // Pinless `type=primitive` stdcell symbol (like sky130_stdcells/decap_8.sym).
    let mut decap_sym = Symbol::default();
    decap_sym.props.set("type", "primitive");
    decap_sym
        .props
        .set("format", "@name @VGND @VNB @VPB @VPWR @prefix\\decap_8");
    decap_sym.props.set(
        "template",
        "name=x1 VGND=VGND VNB=VNB VPB=VPB VPWR=VPWR prefix=sky130_fd_sc_hd__",
    );
    lib.insert_symbol("sky130_stdcells/decap_8.sym", decap_sym);

    // `global=ground` symbols: `GND` must emit `.GLOBAL GND`, while `"0"` must not.
    lib.insert_symbol(
        "devices/gnd.sym",
        pin_sym("label", PinDirection::InOut, Some("ground"), Some("0")),
    );

    let mut top = Schematic::default();
    top.instances.push(make_inst(
        "sky130_tests/test_nmos.sym",
        Point::new(0.0, 0.0),
        &[("name", "x1")],
    ));
    top.instances.push(make_inst(
        "sky130_stdcells/decap_8.sym",
        Point::new(100.0, 0.0),
        &[("name", "XFILL_1")],
    ));
    top.instances.push(make_inst(
        "devices/gnd.sym",
        Point::new(200.0, 0.0),
        &[("name", "g1"), ("lab", "GND")],
    ));
    top.instances.push(make_inst(
        "devices/gnd.sym",
        Point::new(220.0, 0.0),
        &[("name", "g2"), ("lab", "0")],
    ));

    let netlist = generate_spice(
        &top,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            ..SpiceOptions::default()
        },
    )?;
    assert!(netlist.diagnostics.is_empty(), "{:?}", netlist.diagnostics);
    assert!(netlist.text.contains("x1 test_nmos\n"));
    assert!(netlist.text.contains(".subckt test_nmos\n"));
    assert!(netlist.text.contains("Rinner "));
    assert!(
        netlist
            .text
            .contains("XFILL_1 VGND VNB VPB VPWR sky130_fd_sc_hd__decap_8")
    );
    assert_eq!(netlist.globals, vec!["GND"]);
    assert!(netlist.text.contains(".GLOBAL GND\n"));
    assert!(!netlist.text.contains(".GLOBAL 0"));
    Ok(())
}

#[test]
fn detects_recursive_subcircuit_cycles() {
    let mut lib = MemoryLibrary::new();
    let mut a_sym = Symbol::default();
    a_sym.props.set("type", "subcircuit");
    a_sym
        .pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, 0.0)));
    lib.insert_symbol("a.sym", a_sym);

    let mut a_sch = Schematic::default();
    a_sch
        .instances
        .push(make_inst("a.sym", Point::new(0.0, 0.0), &[("name", "Xa")]));
    lib.insert_schematic("a.sch", a_sch);

    let mut top = Schematic::default();
    top.instances.push(make_inst(
        "a.sym",
        Point::new(0.0, 0.0),
        &[("name", "Xtop")],
    ));

    let err = generate_spice(&top, &lib, &SpiceOptions::default());
    assert!(matches!(err, Err(NetlistError::SubcircuitCycle { .. })));
}

#[test]
fn broken_spice_ignore_eval_emits_single_diagnostic_per_instance() -> Result<(), NetlistError> {
    struct FailingEval;
    impl InlineEvaluator for FailingEval {
        fn needs_eval(&self, input: &str) -> bool {
            input.contains("tcleval(")
        }
        fn eval_inline(
            &mut self,
            _input: &str,
            _ctx: &lunarschem_core::EvalContext<'_>,
        ) -> Result<String, String> {
            Err("bad_cmd".to_owned())
        }
    }

    let mut lib = MemoryLibrary::new();
    let mut r_sym = Symbol::default();
    r_sym.props.set("type", "resistor");
    r_sym.props.set("format", "@name @pinlist 1k");
    r_sym
        .pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, 0.0)));
    r_sym
        .pins
        .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 20.0)));
    lib.insert_symbol("res.sym", r_sym);

    let mut top = Schematic::default();
    top.instances.push(make_inst(
        "res.sym",
        Point::new(0.0, 0.0),
        &[("name", "R1"), ("spice_ignore", "tcleval([bad_cmd])")],
    ));

    let mut eval = FailingEval;
    let out = generate_spice_with_evaluator(&top, &lib, &SpiceOptions::default(), Some(&mut eval))?;
    let script_diags = out
        .diagnostics
        .iter()
        .filter(|d| matches!(d, ConnectivityDiagnostic::ScriptEvalError { .. }))
        .count();
    assert_eq!(script_diags, 1);
    Ok(())
}

#[test]
fn emits_extra_ports_filters_m_evaluates_expr_lvs_modes_and_sym_def() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();

    let mut mos = Symbol::default();
    mos.props.set("type", "nmos");
    mos.props.set(
        "format",
        "@spiceprefix@name @pinlist @model L=@L W=@W nf=@nf ad=@ad m=@m",
    );
    mos.props.set(
        "lvs_format",
        "@spiceprefix@name @pinlist @model L=@L W=@W m=@m",
    );
    mos.props.set(
        "template",
        "name=M1 model=nfet W=1 L=0.15 nf=1 ad=\"expr('int((@nf + 1)/2) * @W / @nf * 0.29')\" m=1 spiceprefix=X",
    );
    for (idx, name) in ["d", "g", "s", "b"].iter().enumerate() {
        mos.pins.push(Pin::new(
            *name,
            PinDirection::InOut,
            Point::new(0.0, (idx as f64) * 10.0),
        ));
    }
    lib.insert_symbol("nfet.sym", mos);

    lib.insert_symbol(
        "devices/ipin.sym",
        pin_sym("ipin", PinDirection::Out, None, None),
    );
    lib.insert_symbol(
        "devices/opin.sym",
        pin_sym("opin", PinDirection::In, None, None),
    );
    lib.insert_symbol(
        "devices/res.sym",
        two_pin_sym("resistor", "@name @pinlist @value", "name=R1 value=1k"),
    );

    let mut not_sym = Symbol::default();
    not_sym.props.set("type", "subcircuit");
    not_sym.props.set(
        "format",
        "@name @pinlist @VCCPIN @VSSPIN @symname W_N=@W_N L_N=@L_N m=@m",
    );
    not_sym.props.set("extra", "VCCPIN VSSPIN");
    not_sym.props.set(
        "template",
        "name=x1 VCCPIN=VCC VSSPIN=VSS W_N=1 L_N=0.15 m=1",
    );
    not_sym
        .pins
        .push(Pin::new("y", PinDirection::Out, Point::new(20.0, 0.0)));
    not_sym
        .pins
        .push(Pin::new("a", PinDirection::In, Point::new(-20.0, 0.0)));
    lib.insert_symbol("not.sym", not_sym);

    let mut not_sch = Schematic::default();
    not_sch.wires.push(make_wire(
        Point::new(0.0, 0.0),
        Point::new(20.0, 0.0),
        Some("y"),
    ));
    not_sch.wires.push(make_wire(
        Point::new(0.0, 10.0),
        Point::new(20.0, 10.0),
        Some("a"),
    ));
    not_sch.wires.push(make_wire(
        Point::new(0.0, 20.0),
        Point::new(20.0, 20.0),
        Some("VSSPIN"),
    ));
    not_sch.instances.push(make_inst(
        "devices/opin.sym",
        Point::new(20.0, 0.0),
        &[("name", "p1"), ("lab", "y")],
    ));
    not_sch.instances.push(make_inst(
        "devices/ipin.sym",
        Point::new(20.0, 10.0),
        &[("name", "p2"), ("lab", "a")],
    ));
    not_sch.instances.push(make_inst(
        "nfet.sym",
        Point::new(0.0, 0.0),
        &[("name", "M1"), ("W", "W_N"), ("L", "L_N")],
    ));
    // LVS-ignored dummy resistor (shorted in LVS mode)
    not_sch.instances.push(make_inst(
        "devices/res.sym",
        Point::new(100.0, 0.0),
        &[("name", "Rdum"), ("lvs_ignore", "short")],
    ));
    not_sch.instances.push(make_inst(
        "devices/res.sym",
        Point::new(200.0, 0.0),
        &[("name", "Rest"), ("lvs_ignore", "open")],
    ));
    lib.insert_schematic("not.sch", not_sch);

    let mut ext_sym = Symbol::default();
    ext_sym.props.set("type", "subcircuit");
    ext_sym.props.set("format", "@name @pinlist @symname");
    ext_sym.props.set(
        "spice_sym_def",
        ".subckt @symname OUT IN\nRext IN OUT 4.7k\n.ends",
    );
    ext_sym
        .pins
        .push(Pin::new("IN", PinDirection::In, Point::new(-20.0, 0.0)));
    ext_sym
        .pins
        .push(Pin::new("OUT", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("ext.sym", ext_sym);

    let mut top = Schematic::default();
    top.wires.push(make_wire(
        Point::new(60.0, 0.0),
        Point::new(80.0, 0.0),
        Some("A"),
    ));
    top.wires.push(make_wire(
        Point::new(120.0, 0.0),
        Point::new(140.0, 0.0),
        Some("Y"),
    ));
    top.instances.push(make_inst(
        "not.sym",
        Point::new(100.0, 0.0),
        &[("name", "x1"), ("W_N", "0.5"), ("L_N", "1")],
    ));
    top.instances.push(make_inst(
        "ext.sym",
        Point::new(100.0, 0.0),
        &[("name", "x2")],
    ));

    let sim_net = generate_spice(
        &top,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            ..SpiceOptions::default()
        },
    )?;
    assert!(
        sim_net
            .text
            .contains(".subckt not y a VCCPIN VSSPIN W_N=1 L_N=0.15\n"),
        "got:\n{}",
        sim_net.text
    );
    assert!(
        sim_net
            .text
            .contains("ad='int((1 + 1)/2) * W_N / 1 * 0.29'"),
        "got:\n{}",
        sim_net.text
    );
    assert!(sim_net.text.contains("Rdum") && sim_net.text.contains("Rest"));
    // A part the layout leaves out is named; a shorted one is a wire there.
    let left_out: Vec<_> = sim_net.off_chip.into_iter().collect();
    assert_eq!(left_out, [("not".to_owned(), vec!["Rest".to_owned()])]);
    // `ext` call site pins reordered to match `spice_sym_def`'s `OUT IN` header!
    assert!(
        sim_net.text.contains("x2 Y A ext"),
        "got:\n{}",
        sim_net.text
    );
    assert!(
        sim_net
            .text
            .contains(".subckt ext OUT IN\nRext IN OUT 4.7k\n.ends")
    );

    let lvs_net = generate_spice(
        &top,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            lvs_netlist: true,
            lvs_ignore: true,
            ..SpiceOptions::default()
        },
    )?;
    assert!(lvs_net.off_chip.is_empty());
    assert!(lvs_net.text.contains(".subckt top\n"));
    assert!(!lvs_net.text.contains("Rdum") && !lvs_net.text.contains("Rest"));
    assert!(!lvs_net.text.contains("ad="));
    assert!(!lvs_net.text.trim_end().ends_with(".end"));
    Ok(())
}

#[test]
fn expands_unnamed_bus_between_vectorized_subcircuits_and_honors_short_mode()
-> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    let mut reg_sym = Symbol::default();
    reg_sym.props.set("type", "subcircuit");
    reg_sym.props.set("format", "@name @pinlist @symname");
    reg_sym
        .pins
        .push(Pin::new("D", PinDirection::In, Point::new(-20.0, 0.0)));
    reg_sym
        .pins
        .push(Pin::new("Q", PinDirection::Out, Point::new(20.0, 0.0)));
    lib.insert_symbol("reg.sym", reg_sym);
    lib.insert_schematic("reg.sch", Schematic::default());

    let mut short_sym = Symbol::default();
    short_sym.props.set("type", "short");
    short_sym
        .props
        .set("format", "* short @name : @#0:net_name <--> @#1:net_name");
    short_sym
        .pins
        .push(Pin::new("A", PinDirection::InOut, Point::new(-10.0, 0.0)));
    short_sym
        .pins
        .push(Pin::new("A", PinDirection::InOut, Point::new(10.0, 0.0)));
    lib.insert_symbol("short.sym", short_sym);

    let mut sch = Schematic::default();
    sch.wires.push(make_wire(
        Point::new(-40.0, 0.0),
        Point::new(-20.0, 0.0),
        Some("IN[2:0]"),
    ));
    sch.wires.push(make_wire(
        Point::new(20.0, 0.0),
        Point::new(80.0, 0.0),
        None,
    ));
    sch.wires.push(make_wire(
        Point::new(120.0, 0.0),
        Point::new(140.0, 0.0),
        Some("OUT[2:0]"),
    ));
    sch.wires.push(make_wire(
        Point::new(160.0, 0.0),
        Point::new(180.0, 0.0),
        None,
    ));
    sch.instances.push(make_inst(
        "reg.sym",
        Point::new(0.0, 0.0),
        &[("name", "x0[2:0]")],
    ));
    sch.instances.push(make_inst(
        "reg.sym",
        Point::new(100.0, 0.0),
        &[("name", "x1[2:0]")],
    ));
    sch.instances.push(make_inst(
        "short.sym",
        Point::new(150.0, 0.0),
        &[("name", "xs")],
    ));

    let res = generate_spice(
        &sch,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            ..SpiceOptions::default()
        },
    )?;
    assert!(
        res.text.contains("x0[2] IN[2] net1[2] reg")
            && res.text.contains("x1[2] net1[2] OUT[2] reg"),
        "expected bit-for-bit unnamed bus net1[2..0], got:\n{}",
        res.text
    );
    assert!(
        res.text.contains("* short xs : OUT[2:0] <--> OUT[2:0]"),
        "got:\n{}",
        res.text
    );
    Ok(())
}

#[test]
fn detects_cycles_back_to_top_sheet() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    for name in ["cyc_a", "cyc_b"] {
        let mut sym = Symbol::default();
        sym.props.set("type", "subcircuit");
        sym.props.set("format", "@name @symname");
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

    let err = generate_spice(
        &sch_a,
        &lib,
        &SpiceOptions {
            top_name: "cyc_a.sch".into(),
            ..SpiceOptions::default()
        },
    );
    assert!(matches!(
        err,
        Err(NetlistError::SubcircuitCycle { chain })
            if chain == vec!["cyc_a", "cyc_b", "cyc_a"]
    ));
    Ok(())
}

#[test]
fn deduplicates_board_model_wrapped_device_models_by_model_name() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    let mut n_sym = two_pin_sym("nmos", "@name @pinlist @model", "name=M1 model=MOD_N");
    n_sym.props.set(
        "device_model",
        "* lunarschem:board-model:begin\n.model MOD_N VDMOS(VTO=1.8)\n* lunarschem:board-model:end",
    );
    let mut p_sym = two_pin_sym("pmos", "@name @pinlist @model", "name=M1 model=MOD_P");
    p_sym.props.set(
        "device_model",
        "* lunarschem:board-model:begin\n.model MOD_P VDMOS(pchan VTO=-1.6)\n* lunarschem:board-model:end",
    );
    lib.insert_symbol("n.sym", n_sym);
    lib.insert_symbol("p.sym", p_sym);

    let mut sch = Schematic::default();
    sch.instances
        .push(make_inst("n.sym", Point::new(0.0, 0.0), &[("name", "M1")]));
    sch.instances
        .push(make_inst("n.sym", Point::new(40.0, 0.0), &[("name", "M2")]));
    sch.instances
        .push(make_inst("p.sym", Point::new(80.0, 0.0), &[("name", "M3")]));

    let res = generate_spice(
        &sch,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            ..SpiceOptions::default()
        },
    )?;
    assert_eq!(res.text.matches(".model MOD_N").count(), 1, "{}", res.text);
    assert_eq!(res.text.matches(".model MOD_P").count(), 1, "{}", res.text);
    Ok(())
}

#[test]
fn warns_on_unsupported_bus_replacement_char_without_failing() -> Result<(), NetlistError> {
    let lib = MemoryLibrary::new();
    let sch = Schematic::default();
    let res = generate_spice(
        &sch,
        &lib,
        &SpiceOptions {
            top_name: "top.lsch".into(),
            bus_replacement_char: Some("<>".into()),
            ..SpiceOptions::default()
        },
    )?;
    assert!(res.diagnostics.iter().any(|d| matches!(
        d,
        ConnectivityDiagnostic::UnsupportedFeature { feature, .. }
            if feature == "bus_replacement_char"
    )));
    Ok(())
}

#[test]
fn warns_on_dynamic_generator_lab_reference_without_failing() -> Result<(), NetlistError> {
    let lib = MemoryLibrary::new();
    let mut sch = Schematic::default();
    sch.instances.push(make_inst(
        "devices/res.tcl(@lab)",
        Point::new(0.0, 0.0),
        &[("name", "XGEN1")],
    ));
    let res = generate_spice(&sch, &lib, &SpiceOptions::default())?;
    assert!(res.diagnostics.iter().any(|d| matches!(
        d,
        ConnectivityDiagnostic::UnsupportedFeature { feature, detail }
            if feature == "dynamic_generator_lab" && detail.contains("@lab")
    )));
    Ok(())
}

/// A pin of a cell that is wired to ground there was not grounded outside: the cell used the pin's name for
/// ground, and nothing tied the two together. The pin's name also became global.
#[test]
fn a_pin_wired_to_ground_inside_its_cell_is_grounded_outside_too() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    for (name, symbol) in [
        (
            "gnd",
            pin_sym("label", PinDirection::InOut, Some("ground"), Some("0")),
        ),
        (
            "vdd",
            pin_sym("label", PinDirection::InOut, Some("true"), Some("VDD")),
        ),
        ("ipin", pin_sym("ipin", PinDirection::In, None, None)),
        (
            "res",
            two_pin_sym("resistor", "@name @pinlist @value", "name=R1 value=1k"),
        ),
    ] {
        lib.insert_symbol(format!("devices/{name}.sym"), symbol);
    }
    let mut cell = Symbol::default();
    cell.props.set("type", "subcircuit");
    cell.props.set("format", "@name @pinlist @symname");
    cell.props.set("template", "name=x1");
    for (i, pin) in ["bias", "in"].into_iter().enumerate() {
        let at = Point::new(0.0, i as f64 * 40.0);
        cell.pins.push(Pin::new(pin, PinDirection::In, at));
    }
    lib.insert_symbol("cell.sym", cell);

    let ground = |at| make_inst("devices/gnd.sym", at, &[("name", "g"), ("lab", "0")]);
    let pin = |at, name| make_inst("devices/ipin.sym", at, &[("name", "p"), ("lab", name)]);
    let parts = vec![
        make_inst("devices/res.sym", Point::new(0.0, 0.0), &[("name", "R1")]),
        pin(Point::new(0.0, -30.0), "in"),
        pin(Point::new(0.0, 30.0), "bias"),
        ground(Point::new(0.0, 30.0)),
        make_inst(
            "devices/vdd.sym",
            Point::new(0.0, 30.0),
            &[("name", "s"), ("lab", "VDD")],
        ),
    ];
    let inside = Schematic {
        instances: parts,
        ..Schematic::default()
    };
    lib.insert_schematic("cell.sch", inside);
    let mut top = Schematic::default();
    top.instances.push(make_inst(
        "cell.sym",
        Point::new(0.0, 0.0),
        &[("name", "x1")],
    ));

    let mut options = SpiceOptions {
        top_name: "top.sch".into(),
        ..SpiceOptions::default()
    };
    let netlist = generate_spice(&top, &lib, &options)?;
    let text = &netlist.text;
    assert!(text.contains(".subckt cell bias in\n"), "{text}");
    assert!(text.contains("Rlunar_join1 bias 0 1m\n"), "{text}");
    assert!(text.contains("Rlunar_join2 bias VDD 1m\n"), "{text}");
    assert_eq!(netlist.globals, ["VDD"]);
    assert!(matches!(
        netlist.diagnostics.as_slice(),
        [ConnectivityDiagnostic::NetShort { .. }]
    ));
    // The layout has no such resistor.
    options.lvs_netlist = true;
    let netlist = generate_spice(&top, &lib, &options)?;
    assert!(!netlist.text.contains("lunar_join"), "{}", netlist.text);
    Ok(())
}
