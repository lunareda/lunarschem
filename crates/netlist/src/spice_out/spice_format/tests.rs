// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `spice_format` that use its private items.

use super::*;
use crate::connectivity::extract_connectivity;
use ferroschem_core::{MemoryLibrary, PinDirection, Point, Rotation, Schematic, Wire};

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

struct MockInlineEval {
    fail_on: Option<&'static str>,
}

impl InlineEvaluator for MockInlineEval {
    fn needs_eval(&self, input: &str) -> bool {
        input.contains("tcleval(")
    }

    fn eval_inline(&mut self, input: &str, _ctx: &EvalContext<'_>) -> Result<String, String> {
        if let Some(needle) = self.fail_on
            && input.contains(needle)
        {
            return Err(format!("boom on {needle}"));
        }
        Ok(input
            .replace("tcleval(2k)", "2000")
            .replace("tcleval(IGNORE)", "true"))
    }
}

#[test]
fn evaluates_inline_format_spice_ignore_and_strict_diagnostics() -> Result<(), NetlistError> {
    let mut res = make_res_symbol();
    res.props.set("format", "@name @pinlist tcleval(@value)");
    let graph = ConnectivityGraph::default();

    let mut p1 = Properties::new();
    p1.set("name", "R1");
    p1.set("value", "2k");
    let inst1 = Instance {
        symbol: "devices/res.sym".into(),
        pos: Point::default(),
        rot: Rotation::Deg0,
        flip: false,
        props: p1,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };

    let mut p2 = Properties::new();
    p2.set("name", "R2");
    p2.set("spice_ignore", "tcleval(IGNORE)");
    let inst2 = Instance {
        symbol: "devices/res.sym".into(),
        pos: Point::default(),
        rot: Rotation::Deg0,
        flip: false,
        props: p2,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };

    let mut p3 = Properties::new();
    p3.set("name", "R3");
    p3.set("value", "FAIL_ME");
    let inst3 = Instance {
        symbol: "devices/res.sym".into(),
        pos: Point::default(),
        rot: Rotation::Deg0,
        flip: false,
        props: p3,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };

    let mut eval = MockInlineEval {
        fail_on: Some("FAIL_ME"),
    };
    let mut diags = Vec::new();

    let l1 = format_spice_instance_with_evaluator(
        0,
        &inst1,
        &res,
        &graph,
        "top.sch",
        true,
        "",
        Some(&mut eval),
        false,
        &mut diags,
    )?;
    assert_eq!(l1, vec!["R1 unconn unconn 2000"]);

    let l2 = format_spice_instance_with_evaluator(
        1,
        &inst2,
        &res,
        &graph,
        "top.sch",
        true,
        "",
        Some(&mut eval),
        false,
        &mut diags,
    )?;
    assert!(l2.is_empty());

    // Non-strict mode records diagnostic and keeps fallback text.
    let l3 = format_spice_instance_with_evaluator(
        2,
        &inst3,
        &res,
        &graph,
        "top.sch",
        true,
        "",
        Some(&mut eval),
        false,
        &mut diags,
    )?;
    assert_eq!(l3, vec!["R3 unconn unconn tcleval(FAIL_ME)"]);
    assert!(matches!(
        diags.as_slice(),
        [ConnectivityDiagnostic::ScriptEvalError {
            instance_index: 2,
            ..
        }]
    ));

    // Strict mode fails hard with NetlistError::ScriptEval.
    let err = format_spice_instance_with_evaluator(
        2,
        &inst3,
        &res,
        &graph,
        "top.sch",
        true,
        "",
        Some(&mut eval),
        true,
        &mut diags,
    );
    assert!(matches!(err, Err(NetlistError::ScriptEval(_))));
    Ok(())
}

#[test]
fn expands_recursive_tokens_expr_save_probes_extra_ports_and_lvs_format() -> Result<(), NetlistError>
{
    let mut mos = make_mos_symbol();
    mos.props.set(
        "format",
        "@spiceprefix@name @pinlist @model w=@w l=@l nf=@nf ad=@ad",
    );
    mos.props.set(
        "lvs_format",
        "@spiceprefix@name @pinlist @model w=@w l=@l m=@m",
    );
    mos.props.set(
        "template",
        "name=M1 model=nfet w=1 l=0.15 nf=1 ad=\"expr('int((@nf + 1)/2) * @w / @nf * 0.29')\" spiceprefix=X",
    );

    let mut p_inst = Properties::new();
    p_inst.set("name", "M1");
    p_inst.set("w", "W_N");
    p_inst.set("nf", "1");
    let inst = Instance {
        symbol: "nfet.sym".into(),
        pos: Point::default(),
        rot: Rotation::Deg0,
        flip: false,
        props: p_inst,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };
    let graph = ConnectivityGraph::default();
    let mut diags = Vec::new();

    let sim_lines = format_spice_instance_already_checked(
        0,
        &inst,
        &mos,
        &graph,
        "top.sch",
        true,
        "",
        SpiceFormatEnv::default(),
        None,
        false,
        &mut diags,
    )?;
    assert_eq!(
        sim_lines,
        vec![
            "XM1 unconn unconn unconn unconn nfet w=W_N l=0.15 nf=1 ad='int((1 + 1)/2) * W_N / 1 * 0.29'"
        ]
    );

    let lvs_lines = format_spice_instance_already_checked(
        0,
        &inst,
        &mos,
        &graph,
        "top.sch",
        true,
        "",
        SpiceFormatEnv {
            lvs_netlist: true,
            lvs_ignore: true,
            ..SpiceFormatEnv::default()
        },
        None,
        false,
        &mut diags,
    )?;
    assert_eq!(
        lvs_lines,
        vec!["XM1 unconn unconn unconn unconn nfet w=W_N l=0.15 m="]
    );

    let mut probe = Symbol::default();
    probe.props.set("type", "probe");
    probe.props.set("format", ".save v( @#0:net_name )");
    probe
        .pins
        .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("probe.sym", probe.clone());
    let mut sch = Schematic::default();
    let mut wp = Properties::new();
    wp.set("lab", "DP");
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(20.0, 0.0),
        props: wp,
    });
    sch.instances.push(Instance {
        symbol: "probe.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::new(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let probe_graph = extract_connectivity(&sch, &lib)?;
    let probe_lines =
        format_spice_instance(0, &sch.instances[0], &probe, &probe_graph, "top.sch", true)?;
    assert_eq!(probe_lines, vec![".save v(dp)"]);

    let mut sub_sym = Symbol::default();
    sub_sym.props.set("type", "subcircuit");
    sub_sym.props.set(
        "format",
        "@name @pinlist @VCCPIN @VSSPIN @symname W_N=@W_N L_N=@L_N m=@m",
    );
    sub_sym.props.set("extra", "VCCPIN VSSPIN");
    sub_sym.props.set(
        "template",
        "name=x1 W_N=1 L_N=0.15 m=1 VCCPIN=VCC VSSPIN=VSS",
    );
    sub_sym
        .pins
        .push(Pin::new("y", PinDirection::Out, Point::new(20.0, 0.0)));
    sub_sym
        .pins
        .push(Pin::new("a", PinDirection::In, Point::new(-20.0, 0.0)));
    assert_eq!(
        subcircuit_port_names(&sub_sym, false),
        vec!["y", "a", "VCCPIN", "VSSPIN"]
    );
    assert_eq!(
        subcircuit_default_params(&sub_sym),
        vec![
            ("W_N".to_owned(), "1".to_owned()),
            ("L_N".to_owned(), "0.15".to_owned()),
        ]
    );
    Ok(())
}

#[test]
fn splits_space_and_comma_separated_bus_save_probes() -> Result<(), NetlistError> {
    let mut probe = Symbol::default();
    probe.props.set("type", "probe");
    probe.props.set("format", ".save v( @@p )");
    probe
        .pins
        .push(Pin::new("p", PinDirection::InOut, Point::new(0.0, 0.0)));
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("spice_probe.sym", probe.clone());
    let mut sch = Schematic::default();
    let mut wp = Properties::new();
    wp.set("lab", "A[3:0]");
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(20.0, 0.0),
        props: wp,
    });
    sch.instances.push(Instance {
        symbol: "spice_probe.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::new(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let graph = extract_connectivity(&sch, &lib)?;
    let lines = format_spice_instance(0, &sch.instances[0], &probe, &graph, "top.sch", true)?;
    assert_eq!(
        lines,
        vec![
            ".save v(a[3])",
            ".save v(a[2])",
            ".save v(a[1])",
            ".save v(a[0])",
        ]
    );
    assert_eq!(
        normalize_save_or_print_line(".save v(a) i(v1)"),
        Some(vec![".save v(a)".to_owned(), ".save i(v1)".to_owned()])
    );
    assert_eq!(normalize_save_or_print_line(".save all"), None);
    Ok(())
}

#[test]
fn handles_symbolic_and_unresolved_parametric_bus_pins_in_spice() -> Result<(), NetlistError> {
    // 1. Unresolved `A[max:0]` with `@@A[max:0]` degrades gracefully with diagnostic.
    let mut nd2 = Symbol::default();
    nd2.props.set("type", "primitive");
    nd2.props
        .set("format", "@name [ @@A[max:0] @@B[max:0] ] @@Y nand");
    nd2.pins.push(Pin::new(
        "A[max:0]",
        PinDirection::In,
        Point::new(-20.0, -10.0),
    ));
    nd2.pins.push(Pin::new(
        "B[max:0]",
        PinDirection::In,
        Point::new(-20.0, 10.0),
    ));
    nd2.pins
        .push(Pin::new("Y", PinDirection::Out, Point::new(20.0, 0.0)));

    // 2. Resolvable `DOUT[width-1:0]` using `width=4` in template/instance props.
    let mut reg = Symbol::default();
    reg.props.set("type", "subcircuit");
    reg.props.set("format", "@name @pinlist @symname");
    reg.props.set("template", "name=xreg width=4");
    reg.pins.push(Pin::new(
        "DOUT[width-1:0]",
        PinDirection::Out,
        Point::new(20.0, 20.0),
    ));

    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("nd2.sym", nd2.clone());
    lib.insert_symbol("reg.sym", reg.clone());

    let mut sch = Schematic::default();
    for (y, lab) in [(-10.0, "A"), (10.0, "B")] {
        let mut wp = Properties::new();
        wp.set("lab", lab);
        sch.wires.push(Wire {
            a: Point::new(-40.0, y),
            b: Point::new(-20.0, y),
            props: wp,
        });
    }
    let mut wy = Properties::new();
    wy.set("lab", "Y_NAND");
    sch.wires.push(Wire {
        a: Point::new(20.0, 0.0),
        b: Point::new(40.0, 0.0),
        props: wy,
    });
    let mut wout = Properties::new();
    wout.set("lab", "DATA[3:0]");
    sch.wires.push(Wire {
        a: Point::new(20.0, 20.0),
        b: Point::new(40.0, 20.0),
        props: wout,
    });

    let mut p_nd2 = Properties::new();
    p_nd2.set("name", "x2");
    sch.instances.push(Instance {
        symbol: "nd2.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: p_nd2,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut p_reg = Properties::new();
    p_reg.set("name", "xreg");
    sch.instances.push(Instance {
        symbol: "reg.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: p_reg,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let graph = extract_connectivity(&sch, &lib)?;
    let mut diags = Vec::new();
    let nd2_lines = format_spice_instance_already_checked(
        0,
        &sch.instances[0],
        &nd2,
        &graph,
        "top.sch",
        true,
        "",
        SpiceFormatEnv::default(),
        None,
        false,
        &mut diags,
    )?;
    assert_eq!(nd2_lines, vec!["x2 [ A B ] Y_NAND nand"]);
    assert!(diags.iter().any(
        |d| matches!(d, ConnectivityDiagnostic::InvalidBusLabel { net, .. } if net == "A[max:0]")
    ));

    let mut reg_diags = Vec::new();
    let reg_lines = format_spice_instance_already_checked(
        1,
        &sch.instances[1],
        &reg,
        &graph,
        "top.sch",
        true,
        "",
        SpiceFormatEnv::default(),
        None,
        false,
        &mut reg_diags,
    )?;
    assert_eq!(reg_lines, vec!["xreg DATA[3] DATA[2] DATA[1] DATA[0] reg"]);
    assert!(reg_diags.is_empty());
    Ok(())
}
