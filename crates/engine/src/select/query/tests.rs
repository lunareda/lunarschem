// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn renders_svg_and_png_via_view_render_command() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let sym_text = "v {xschem version=3.4.8}\nK {type=resistor}\nL 4 0 -20 0 20 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\n";
    let loaded = s.execute("doc.load", &json!({ "text": sym_text }))?;
    assert_eq!(loaded.get("kind").and_then(Value::as_str), Some("symbol"));

    let svg_res = s.execute(
        "view.render",
        &json!({ "format": "svg", "palette": "light_cad", "width": 320, "height": 240, "grid": true }),
    )?;
    let svg = svg_res
        .get("svg")
        .and_then(Value::as_str)
        .ok_or("missing svg output")?;
    assert!(svg.contains("<svg"));
    assert!(svg.contains("</svg>"));

    let png_res = s.execute(
        "view.render",
        &json!({ "format": "png", "palette": "dark_ic", "width": 320, "height": 240 }),
    )?;
    let b64 = png_res
        .get("png_base64")
        .and_then(Value::as_str)
        .ok_or("missing png_base64 output")?;
    let raw_png = base64::decode(b64)?;
    assert!(raw_png.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Larger schematic text is a view setting an agent can render with, within limits.
    let big = s.execute(
        "view.render",
        &json!({ "format": "svg", "text_scale_percent": 200 }),
    )?;
    assert!(big.get("svg").and_then(Value::as_str).is_some());
    assert!(
        s.execute(
            "view.render",
            &json!({ "format": "svg", "text_scale_percent": 5000 })
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn executes_net_list_net_inspect_and_netlist_spice_commands()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();

    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/gnd.sym",
            "text": "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/ipin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
        }),
    )?;

    let sch_text = "v {xschem version=3.4.8}\n\
        N 0 0 40 0 {lab=BUS[1:0]}\n\
        N 40 60 40 80 {}\n\
        C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=BUS[1:0]}\n\
        C {devices/res.sym} 40 30 0 0 {name=R1[1:0] value=2k}\n\
        C {devices/gnd.sym} 40 80 0 0 {name=g1}\n";
    s.execute(
        "doc.load",
        &json!({ "name": "bus_div.sch", "text": sch_text }),
    )?;

    let list = s.execute("net.list", &Value::Null)?;
    assert_eq!(list.get("has_shorts").and_then(Value::as_bool), Some(false));
    let nets = list
        .get("nets")
        .and_then(Value::as_array)
        .ok_or("missing nets array")?;
    assert_eq!(nets.len(), 2);

    let inspected = s.execute("net.inspect", &json!({ "name": "BUS[1:0]" }))?;
    assert_eq!(inspected.get("bus_width").and_then(Value::as_u64), Some(2));
    assert_eq!(inspected.get("signals"), Some(&json!(["BUS[1]", "BUS[0]"])));

    let spice = s.execute("netlist.spice", &json!({ "top_is_subckt": true }))?;
    let spice_text = spice
        .get("spice")
        .and_then(Value::as_str)
        .ok_or("missing spice output")?;
    assert!(spice_text.contains(".subckt bus_div BUS[1] BUS[0]"));
    assert!(spice_text.contains("R1[1] BUS[1] 0 2k m=1"));
    assert!(spice_text.contains("R1[0] BUS[0] 0 2k m=1"));

    assert!(matches!(
        s.execute("net.inspect", &json!({ "name": "MISSING" })),
        Err(EngineError::InvalidParams(_))
    ));
    s.execute(
        "doc.load",
        &json!({ "text": "v {xschem version=3.4.8}\nK {type=resistor}\n" }),
    )?;
    assert!(matches!(
        s.execute("net.list", &Value::Null),
        Err(EngineError::InvalidParams(_))
    ));
    Ok(())
}

#[test]
fn executes_netlist_verilog_command_in_1995_2001_bitblast_and_split_modes()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/ipin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/opin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=opin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "logic/inv.sym",
            "text": "v {xschem version=3.4.8}\nK {type=subcircuit verilog_stop=true template=\"name=x1 del=50\"}\nB 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n"
        }),
    )?;
    s.execute(
        "lib.register_schematic",
        &json!({
            "name": "logic/inv.sch",
            "text": "v {xschem version=3.4.8}\nV {assign #del Y = ~A;}\n"
        }),
    )?;
    s.execute(
        "doc.load",
        &json!({
            "name": "top_v.sch",
            "text": "v {xschem version=3.4.8}\n\
                C {devices/ipin.sym} -20 0 0 0 {name=p1 lab=IN[1:0]}\n\
                C {devices/opin.sym} 20 0 0 0 {name=p2 lab=OUT[1:0]}\n\
                C {logic/inv.sym} 0 0 0 0 {name=U[1:0] del=100}\n"
        }),
    )?;

    let v95 = s.execute(
        "netlist.verilog",
        &json!({ "verilog_2001": false, "split_files": true }),
    )?;
    let text = v95
        .get("verilog")
        .and_then(Value::as_str)
        .ok_or("missing verilog text")?;
    assert!(text.contains("module top_v ("));
    assert!(text.contains("U_1 ("));
    assert_eq!(v95.get("modules"), Some(&json!(["top_v", "inv"])));
    let files = v95
        .get("files")
        .and_then(Value::as_object)
        .ok_or("missing files map")?;
    assert!(files.contains_key("top_v.v"));
    assert!(files.contains_key("inv.v"));

    let v2001 = s.execute("netlist.verilog", &json!({ "bitblast": true }))?;
    let text2001 = v2001
        .get("verilog")
        .and_then(Value::as_str)
        .ok_or("missing verilog 2001 text")?;
    assert!(text2001.contains("output wire [1:0] OUT,"));
    assert!(text2001.contains("input wire [1:0] IN"));
    Ok(())
}

#[test]
fn executes_netlist_vhdl_command_with_split_files() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/ipin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/opin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=opin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "logic/inv.sym",
            "text": "v {xschem version=3.4.8}\nK {type=subcircuit vhdl_stop=true template=\"name=x1 del=50\"}\nB 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n"
        }),
    )?;
    s.execute(
        "lib.register_schematic",
        &json!({
            "name": "logic/inv.sch",
            "text": "v {xschem version=3.4.8}\nG {Y <= not A;}\n"
        }),
    )?;
    s.execute(
        "doc.load",
        &json!({
            "name": "top_vhdl.sch",
            "text": "v {xschem version=3.4.8}\n\
                C {devices/ipin.sym} -20 0 0 0 {name=p1 lab=IN[1:0]}\n\
                C {devices/opin.sym} 20 0 0 0 {name=p2 lab=OUT[1:0]}\n\
                C {logic/inv.sym} 0 0 0 0 {name=U1 del=100}\n"
        }),
    )?;

    let res = s.execute("netlist.vhdl", &json!({ "split_files": true }))?;
    let text = res
        .get("vhdl")
        .and_then(Value::as_str)
        .ok_or("missing vhdl text")?;
    assert!(text.contains("entity top_vhdl is"));
    assert!(text.contains("OUT : out std_logic_vector (1 downto 0) ;"));
    assert!(text.contains("U1 : inv"));
    assert_eq!(res.get("entities"), Some(&json!(["top_vhdl", "inv"])));
    let files = res
        .get("files")
        .and_then(Value::as_object)
        .ok_or("missing files map")?;
    assert!(files.contains_key("top_vhdl.vhdl"));
    assert!(files.contains_key("inv.vhdl"));
    Ok(())
}

/// xschem's `simulator_commands.sym` was unknown, so its commands never reached the netlist.
#[test]
fn commands_for_one_simulator_are_in_its_netlist_only() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute(
        "doc.load",
        &json!({ "text": "v {xschem version=3.4.8}\n\
            C {devices/simulator_commands.sym} 0 0 0 0 {name=C1 simulator=ngspice value=\".tran 1n 5n\"}\n\
            C {simulator_commands_shown.sym} 0 100 0 0 {name=C2 value=\".op\"}\n\
            C {devices/simulator_commands_shown.sym} 0 200 0 0 {name=C3 simulator=Xyce value=\".print tran v(a)\"}\n\
            C {devices/netlist_not_shown_at_end.sym} 0 300 0 0 {name=C4 value=\".temp 30\"}\n" }),
    )?;
    let mut netlist = |params| -> Result<(String, bool), EngineError> {
        let out = s.execute("netlist.spice", &params)?;
        let text = out["spice"].as_str().unwrap_or_default().to_owned();
        Ok((
            text,
            out["diagnostics"].as_array().is_some_and(Vec::is_empty),
        ))
    };
    let (ngspice, clean) = netlist(json!({}))?;
    assert!(
        clean && ngspice.contains(".tran 1n 5n") && ngspice.contains(".op"),
        "{ngspice}"
    );
    assert!(
        !ngspice.contains(".print") && ngspice.contains(".temp 30"),
        "{ngspice}"
    );
    let (xyce, clean) = netlist(json!({ "simulator": "xyce" }))?;
    assert!(clean && xyce.contains(".print tran v(a)"), "{xyce}");
    assert!(
        !xyce.contains(".tran 1n") && !xyce.contains(".op"),
        "{xyce}"
    );
    Ok(())
}
