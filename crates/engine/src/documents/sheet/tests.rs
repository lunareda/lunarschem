// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_core::{Point, Properties, Wire};

use super::*;

#[test]
fn a_sheet_placed_as_a_symbol_has_its_ports_as_pins() -> Result<(), EngineError> {
    // `amp` is placed as a sheet and as a symbol. Both calls must fit the one definition.
    let sheet = "v {xschem version=3.4.8 file_version=1.2}\n\
        C {opin.sym} 100 0 0 0 {name=p1 lab=Y}\nC {ipin.sym} -100 0 0 0 {name=p2 lab=A}\n";
    let symbol = "v {xschem version=3.4.8 file_version=1.2}\n\
        K {type=subcircuit format=\"@name @pinlist @symname\"}\n\
        B 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in name=p2}\n\
        B 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n";
    let no_pins = "v {xschem version=3.4.8 file_version=1.2}\n\
        K {type=subcircuit format=\"@name @pinlist @symname\"}\n";
    let top = "v {xschem version=3.4.8 file_version=1.2}\n\
        C {amp.sch} 0 0 0 0 {name=x1}\n\
        C {tcleval([file join $here amp.sym])} 20 300 0 0 {name=x2}\n\
        C {bare.sym} 0 600 0 0 {name=x3}\n\
        N -150 0 -100 0 {lab=IN}\nN 100 0 150 0 {lab=OUT}\n\
        N -50 300 0 300 {lab=IN}\nN 40 300 90 300 {lab=OUT}\n";
    let mut s = Session::new();
    s.execute("doc.load", &json!({ "name": "top.sch", "text": top }))?;
    for (cmd, name, text) in [
        ("lib.register_symbol", "amp.sym", symbol),
        ("lib.register_symbol", "amp.sch", sheet),
        ("lib.register_schematic", "amp.sch", sheet),
        ("lib.register_symbol", "bare.sym", no_pins),
        ("lib.register_schematic", "bare.sch", sheet),
    ] {
        s.execute(cmd, &json!({ "name": name, "text": text }))?;
    }
    let out = s.execute("netlist.spice", &json!({}))?;
    let text = out.get("spice").and_then(Value::as_str).unwrap_or_default();
    for line in [
        "x1 IN OUT amp\n",
        "x2 IN OUT amp\n",
        ".subckt amp A Y\n",
        ".subckt bare\n",
    ] {
        assert!(text.contains(line), "{line}{text}");
    }
    Ok(())
}

#[test]
fn counts_wires_through_a_command() -> Result<(), EngineError> {
    let mut s = Session::new();
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, Value::from(0));

    let sch_text = "v {xschem version=3.4.8}\nN 0 0 100 0 {lab=VDD}\n";
    let loaded = s.execute("doc.load", &json!({ "text": sch_text }))?;
    assert_eq!(
        loaded.get("kind").and_then(Value::as_str),
        Some("schematic")
    );
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, Value::from(1));
    Ok(())
}

#[test]
fn resolves_library_symbols_expands_templates_and_navigates_hierarchy()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();

    let res_sym = "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nL 4 0 -20 0 20 {}\nT {@name} 10 -10 0 0 0.2 0.2 {}\nT {@value} 10 10 0 0 0.2 0.2 {}\n";
    s.execute(
        "lib.register_symbol",
        &json!({ "name": "devices/res.sym", "text": res_sym }),
    )?;

    let sub_sch = "v {xschem version=3.4.8}\nN 0 0 80 0 {lab=SUB}\nC {res.sym} 40 0 0 0 {name=Rsub value=4.7k}\n";
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "subcell.sch", "text": sub_sch }),
    )?;

    let top_sch = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
    s.execute("doc.load", &json!({ "text": top_sch, "name": "top.sch" }))?;

    let refs = s.execute("doc.referenced_symbols", &Value::Null)?;
    assert_eq!(refs, json!(["subcell.sym"]));

    let desc = s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    assert_eq!(desc.get("path").and_then(Value::as_str), Some("x1."));
    assert_eq!(desc.get("depth").and_then(Value::as_u64), Some(1));

    let svg_res = s.execute("view.render", &json!({ "format": "svg" }))?;
    let svg = svg_res
        .get("svg")
        .and_then(Value::as_str)
        .ok_or("missing svg")?;
    assert!(svg.contains("Rsub"));
    assert!(svg.contains("4.7k"));

    let asc = s.execute("hier.ascend", &Value::Null)?;
    assert_eq!(asc.get("depth").and_then(Value::as_u64), Some(0));
    assert!(s.execute("hier.ascend", &Value::Null).is_err());
    Ok(())
}

#[test]
fn isolates_per_sheet_history_and_writes_back_subcircuit_on_ascend()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    let sub_sch = "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n";
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "subcell.sch", "text": sub_sch }),
    )?;
    let top_sch = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
    s.execute("doc.load", &json!({ "text": top_sch, "name": "top.sch" }))?;
    s.execute("sel.set", &json!({ "instances": [0] }))?;
    let rev_before_descend = s.revision();

    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    assert!(s.revision() > rev_before_descend);
    assert!(s.selection.is_empty());
    assert!(!s.is_enabled("edit.undo"));

    // Mutate child sheet and record one child history step.
    if let Some(sch) = s.document.as_schematic_mut() {
        sch.wires.push(Wire {
            a: Point::new(0.0, 20.0),
            b: Point::new(40.0, 20.0),
            props: Properties::default(),
        });
    }
    s.record_history("Add child wire", "sch.wire.add", false, 1);
    assert!(s.is_enabled("edit.undo"));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1 + 1));

    // Ascend restores parent selection & parent undo state, and writes child back to library.
    s.execute("hier.ascend", &Value::Null)?;
    assert_eq!(s.selection.instances, [0].into_iter().collect());
    assert!(!s.is_enabled("edit.undo"));

    // Re-descending sees the updated subcircuit stored in library.
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(2));
    Ok(())
}

#[test]
fn moving_through_the_hierarchy_keeps_results_fresh_until_a_sheet_is_edited()
-> Result<(), Box<dyn std::error::Error>> {
    let raw = b"Title: t\nDate: d\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(a)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n";
    let mut s = Session::new();
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "subcell.sch", "text": "v {xschem version=3.4.8}\n" }),
    )?;
    let top = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
    s.execute("doc.load", &json!({ "text": top, "name": "top.sch" }))?;
    s.execute(
        "sim.load_raw",
        &json!({ "raw_base64": crate::base64::encode(raw), "log": "ok" }),
    )?;

    // Looking inside the subcircuit the results describe is not an edit.
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    assert!(!s.is_sim_stale(), "descend");
    s.execute("hier.ascend", &Value::Null)?;
    assert!(!s.is_sim_stale(), "ascend");

    // An edit in the child is, until it is undone, and leaving the child keeps it.
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    if let Some(sch) = s.document.as_schematic_mut() {
        sch.wires.push(Wire {
            a: Point::new(0.0, 20.0),
            b: Point::new(40.0, 20.0),
            props: Properties::default(),
        });
    }
    s.record_history("Add child wire", "sch.wire.add", false, 1);
    assert!(s.is_sim_stale(), "child edit");
    s.execute("edit.undo", &Value::Null)?;
    assert!(!s.is_sim_stale(), "child edit undone");
    s.execute("edit.redo", &Value::Null)?;
    s.execute("hier.ascend", &Value::Null)?;
    assert!(s.is_sim_stale(), "left the child with its edit");
    Ok(())
}

#[test]
fn loading_or_creating_a_document_drops_results_but_hierarchy_keeps_them()
-> Result<(), Box<dyn std::error::Error>> {
    let raw = b"Title: t\nDate: d\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(a)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n";
    let load_raw = json!({ "raw_base64": crate::base64::encode(raw), "log": "ok" });
    let top = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";

    for (command, params) in [
        ("doc.load", json!({ "text": "v {xschem version=3.4.8}\n" })),
        ("doc.new", json!({})),
    ] {
        let mut s = Session::new();
        s.execute(
            "lib.register_schematic",
            &json!({ "name": "subcell.sch", "text": "v {xschem version=3.4.8}\n" }),
        )?;
        s.execute("doc.load", &json!({ "text": top, "name": "top.sch" }))?;
        s.execute("sim.load_raw", &load_raw)?;

        s.execute("hier.descend", &json!({ "instance": "x1" }))?;
        s.execute("hier.ascend", &Value::Null)?;
        assert!(s.sim_dataset().is_some(), "hierarchy keeps results");

        s.execute(command, &params)?;
        assert!(s.sim_dataset().is_none(), "{command}");
        assert!(s.sim_last_log().is_none(), "{command}");
        assert!(s.sim_last_deck().is_none(), "{command}");
        assert!(s.sim_last_raw_bytes().is_none(), "{command}");
        assert!(!s.is_sim_stale(), "{command}");
    }

    // A load that fails leaves the old document and its results alone.
    let mut s = Session::new();
    s.execute("sim.load_raw", &load_raw)?;
    assert!(s.execute("doc.load", &json!({ "text": "(" })).is_err());
    assert!(s.sim_dataset().is_some());
    Ok(())
}
