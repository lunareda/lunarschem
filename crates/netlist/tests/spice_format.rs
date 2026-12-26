// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::spice_format` through the public API.

use lunarschem_core::{
    EvalContext, InlineEvaluator, Instance, MemoryLibrary, Pin, PinDirection, Point, Properties,
    Rotation, Schematic, Symbol, Wire,
};
use lunarschem_netlist::NetlistError;
use lunarschem_netlist::connectivity::extract_connectivity;
use lunarschem_netlist::spice_format::format_spice_instance;

fn make_mos_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", "pmos");
    sym.props.set(
        "format",
        "@spiceprefix@name @pinlist @model w=@w l=@l @extra m=@m",
    );
    sym.props.set(
        "template",
        "name=M1 model=pmos w=5u l=0.18u del=0 m=1 spiceprefix=",
    );
    for (idx, name) in ["d", "g", "s", "b"].iter().enumerate() {
        sym.pins.push(Pin::new(
            *name,
            PinDirection::InOut,
            Point::new(0.0, (idx as f64) * 10.0),
        ));
    }
    sym
}

fn make_res_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set("type", "resistor");
    sym.props.set("format", "@name @pinlist @value m=@m");
    sym.props.set("template", "name=R1 value=1k m=1");
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
    sym.pins
        .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
    sym
}

#[test]
fn expands_mos_resistor_savecurrent_pin_tokens_and_spice_ignore() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    let mos = make_mos_symbol();
    let res = make_res_symbol();
    let mut amm = Symbol::default();
    amm.props.set("type", "ammeter");
    amm.props.set("format", "@name @pinlist 0 @savecurrent");
    amm.props
        .set("template", "name=Vmeas savecurrent=true spice_ignore=0");
    amm.pins.push(Pin::new(
        "plus",
        PinDirection::InOut,
        Point::new(0.0, -10.0),
    ));
    amm.pins.push(Pin::new(
        "minus",
        PinDirection::InOut,
        Point::new(0.0, 10.0),
    ));

    lib.insert_symbol("devices/pmos4.sym", mos.clone());
    lib.insert_symbol("devices/res.sym", res.clone());
    lib.insert_symbol("devices/ammeter.sym", amm.clone());

    let mut sch = Schematic::default();
    for (y, lab) in [(0.0, "D"), (10.0, "A"), (20.0, "VDD")] {
        let mut wp = Properties::new();
        wp.set("lab", lab);
        sch.wires.push(Wire {
            a: Point::new(0.0, y),
            b: Point::new(40.0, y),
            props: wp,
        });
    }
    let mut vdd_extra = Properties::new();
    vdd_extra.set("lab", "VDD");
    sch.wires.push(Wire {
        a: Point::new(0.0, 30.0),
        b: Point::new(40.0, 30.0),
        props: vdd_extra,
    });

    let mut m_props = Properties::new();
    m_props.set("name", "M2");
    m_props.set("model", "p");
    m_props.set("w", "WP");
    m_props.set("l", "LLP");
    sch.instances.push(Instance {
        symbol: "devices/pmos4.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: m_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let mut a_props = Properties::new();
    a_props.set("name", "Vmeas");
    a_props.set("savecurrent", "true");
    sch.instances.push(Instance {
        symbol: "devices/ammeter.sym".into(),
        pos: Point::new(100.0, 10.0),
        rot: Rotation::Deg0,
        flip: false,
        props: a_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let mut ig_props = Properties::new();
    ig_props.set("name", "Rskip");
    ig_props.set("spice_ignore", "true");
    sch.instances.push(Instance {
        symbol: "devices/res.sym".into(),
        pos: Point::new(200.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: ig_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let graph = extract_connectivity(&sch, &lib)?;
    assert_eq!(
        format_spice_instance(0, &sch.instances[0], &mos, &graph, "top.sch", true)?,
        vec!["M2 D A VDD VDD p w=WP l=LLP m=1"]
    );
    assert_eq!(
        format_spice_instance(1, &sch.instances[1], &amm, &graph, "top.sch", true)?,
        vec!["Vmeas net1 net2 0", ".save i(vmeas)"]
    );
    assert!(format_spice_instance(2, &sch.instances[2], &res, &graph, "top.sch", true)?.is_empty());
    Ok(())
}

#[test]
fn expands_vectorized_instance_and_pin_tokens() -> Result<(), NetlistError> {
    let mut lib = MemoryLibrary::new();
    let mut res = make_res_symbol();
    res.props.set("format", "@name @@P @#1:net_name @value");
    lib.insert_symbol("devices/res.sym", res.clone());

    let mut sch = Schematic::default();
    let mut wp1 = Properties::new();
    wp1.set("lab", "DATA[1:0]");
    sch.wires.push(Wire {
        a: Point::new(0.0, -30.0),
        b: Point::new(40.0, -30.0),
        props: wp1,
    });
    let mut wp2 = Properties::new();
    wp2.set("lab", "0");
    sch.wires.push(Wire {
        a: Point::new(0.0, 30.0),
        b: Point::new(40.0, 30.0),
        props: wp2,
    });

    let mut props = Properties::new();
    props.set("name", "R5[1:0]");
    props.set("value", "10k");
    sch.instances.push(Instance {
        symbol: "devices/res.sym".into(),
        pos: Point::new(20.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let graph = extract_connectivity(&sch, &lib)?;
    let lines = format_spice_instance(0, &sch.instances[0], &res, &graph, "top.sch", true)?;
    assert_eq!(lines, vec!["R5[1] DATA[1] 0 10k", "R5[0] DATA[0] 0 10k"]);
    Ok(())
}

#[test]
fn pin_numbers_couplings_and_odd_names_reach_the_netlist() -> Result<(), NetlistError> {
    let mut clamp = Symbol::default();
    clamp.props.set("type", "diode");
    clamp
        .props
        .set("format", "@name @pinlist \\\n@value\n#D#@name @#0 0 dx");
    for (name, y, number) in [("vss", 0.0, "2"), ("vdd", 10.0, "1")] {
        let mut pin = Pin::new(name, PinDirection::InOut, Point::new(0.0, y));
        pin.props.set("sim_pinnumber", number);
        clamp.pins.push(pin);
    }
    let mut coupling = Symbol::default();
    coupling.props.set("type", "coupler");
    coupling.props.set("format", "@name @L1 @L2 ?1 @K @extra");
    coupling.props.set("extra", "VSSB"); // names a pin of the symbol, not a value for the line
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("clamp.sym", clamp);
    lib.insert_symbol("k.sym", coupling);
    let mut sch = Schematic::default();
    for (net, y) in [("gnd(0v)", 0.0), ("VDD", 10.0)] {
        let mut props = Properties::new();
        props.set("lab", net);
        sch.wires.push(Wire {
            a: Point::new(0.0, y),
            b: Point::new(-50.0, y),
            props,
        });
    }
    for (symbol, x, pairs) in [
        ("clamp.sym", 0.0, vec![("name", "X1"), ("value", "600@100")]),
        (
            "k.sym",
            500.0,
            vec![
                ("name", "K[1:0]"),
                ("L1", "La"),
                ("L2", "Lb"),
                ("K", "0.9,0.8"),
            ],
        ),
    ] {
        let mut props = Properties::new();
        for (k, v) in pairs {
            props.set(k, v);
        }
        sch.instances.push(Instance {
            symbol: symbol.into(),
            pos: Point::new(x, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props,
            raw_text: None,
            embedded_symbol: None,
            label_offsets: Default::default(),
            hidden_labels: Default::default(),
        });
    }
    let text = lunarschem_netlist::generate_spice(
        &sch,
        &lib,
        &lunarschem_netlist::SpiceOptions::default(),
    )?
    .text;
    assert!(
        text.contains("X1 VDD gnd(0v) 600@100\nDX1 VDD 0 dx\n"),
        "{text}"
    );
    // `?1` hands out one value of the list to each element.
    assert!(text.contains("K[1] La Lb 0.9\nK[0] La Lb 0.8\n"), "{text}");
    Ok(())
}

#[test]
fn pins_follow_the_included_file_and_simulator_names_survive() -> Result<(), NetlistError> {
    struct Files;
    impl InlineEvaluator for Files {
        fn needs_eval(&self, _input: &str) -> bool {
            false
        }
        fn eval_inline(&mut self, i: &str, _c: &EvalContext<'_>) -> Result<String, String> {
            Ok(i.to_owned())
        }
        fn read_include(&mut self, path: &str) -> Option<std::sync::Arc<str>> {
            (path == "/x/inv.spice")
                .then(|| std::sync::Arc::from(".subckt inv VSS\n+ Y A w=1\n.ends\n"))
        }
    }
    let mut sym = Symbol::default();
    sym.props.set("type", "subcircuit");
    sym.props.set("format", "@name @pinlist @symname");
    for (i, name) in ["A", "Y", "VSS"].iter().enumerate() {
        let at = Point::new(0.0, 10.0 * i as f64);
        sym.pins.push(Pin::new(*name, PinDirection::InOut, at));
    }
    let mut code = Symbol::default();
    code.props.set("type", "netlist_commands");
    code.props.set("format", "@value");
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("inv.sym", sym);
    lib.insert_symbol("code.sym", code);
    let mut sch = Schematic::default();
    for (i, net) in ["in", "out", "gnd"].iter().enumerate() {
        let at = Point::new(0.0, 10.0 * i as f64);
        let mut props = Properties::new();
        props.set("lab", *net);
        let b = Point::new(-50.0, at.y);
        sch.wires.push(Wire { a: at, b, props });
    }
    for (symbol, props) in [
        (
            "inv.sym",
            [
                ("name", "x1"),
                ("spice_sym_def", ".include \"/x/inv.spice\""),
            ],
        ),
        (
            "code.sym",
            [("name", "S"), ("value", ".save @m.x1.xm1[gm] @schname")],
        ),
    ] {
        let mut p = Properties::new();
        for (k, v) in props {
            p.set(k, v);
        }
        sch.instances.push(Instance {
            symbol: symbol.into(),
            pos: Point::new(if symbol == "inv.sym" { 0.0 } else { 500.0 }, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: p,
            raw_text: None,
            embedded_symbol: None,
            label_offsets: Default::default(),
            hidden_labels: Default::default(),
        });
    }
    let options = lunarschem_netlist::SpiceOptions {
        top_name: "tb.sch".to_owned(),
        ..lunarschem_netlist::SpiceOptions::default()
    };
    let out =
        lunarschem_netlist::generate_spice_with_evaluator(&sch, &lib, &options, Some(&mut Files))?;
    assert!(out.text.contains("x1 gnd out in inv\n"), "{}", out.text);
    assert!(
        out.text.contains(".save @m.x1.xm1[gm] tb\n"),
        "{}",
        out.text
    );
    Ok(())
}
