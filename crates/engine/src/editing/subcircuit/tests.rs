// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::{EngineError, Session};

type TestResult = Result<(), EngineError>;

fn place(s: &mut Session, symbol: &str, name: &str, value: &str, at: [i32; 2]) -> TestResult {
    let params = json!({ "symbol": symbol, "pos": at, "props": { "name": name, "value": value } });
    s.execute("sch.instance.place", &params).map(drop)
}

fn label(s: &mut Session, symbol: &str, net: &str, at: [i32; 2]) -> TestResult {
    let params = json!({ "symbol": symbol, "pos": at, "props": { "lab": net } });
    s.execute("sch.instance.place", &params).map(drop)
}

fn wire(s: &mut Session, a: [i32; 2], b: [i32; 2]) -> TestResult {
    s.execute("sch.wire.add", &json!({ "a": a, "b": b }))
        .map(drop)
}

fn select(s: &mut Session, names: &[&str]) -> Result<Vec<usize>, EngineError> {
    let sheet = s.document.as_schematic().cloned().unwrap_or_default();
    let named =
        |i: &ferroschem_core::Instance| i.instance_name().is_some_and(|n| names.contains(&n));
    let all = sheet.instances.iter().enumerate();
    Ok(all.filter(|(_, i)| named(i)).map(|(i, _)| i).collect())
}

/// The nets at each part of the flat netlist, by the value of the part, which is its own in these
/// tests. Nets that have no name on the sheet are numbered as they come.
fn circuit(s: &mut Session) -> Result<BTreeMap<String, Vec<String>>, EngineError> {
    let netlist = s.execute("netlist.spice", &json!({ "hierarchical": false }))?;
    let text = netlist["spice"].as_str().unwrap_or_default().to_owned();
    let mut lines: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_alphabetic()))
        .map(|l| {
            l.split_whitespace()
                .filter(|w| !w.starts_with("m="))
                .collect()
        })
        .collect();
    lines.sort_by_key(|words| words.last().copied().unwrap_or_default().to_owned());
    let named = ["IN", "OUT", "0", "D[1]", "D[0]"];
    let mut seen: Vec<String> = Vec::new();
    let mut circuit = BTreeMap::new();
    for words in lines {
        let Some((value, nets)) = words.split_last() else {
            continue;
        };
        let nets = nets.iter().skip(1).map(|net| {
            if named.contains(net) {
                return (*net).to_owned();
            }
            let place = seen.iter().position(|n| n == net).unwrap_or_else(|| {
                seen.push((*net).to_owned());
                seen.len() - 1
            });
            format!("#{place}")
        });
        circuit.insert((*value).to_owned(), nets.collect());
    }
    Ok(circuit)
}

/// A ladder: IN - R1 - a - R2 - MID - R3 - OUT, C1 from `a` and C2 from MID to ground, a source at
/// IN. `a` has no name.
fn ladder() -> Result<Session, EngineError> {
    let mut s = Session::new();
    s.document_name = Some("ladder.fsch".to_owned());
    for (name, value, x) in [("R1", "1k", 0), ("R2", "2k", 100), ("R3", "3k", 200)] {
        place(&mut s, "devices/res.sym", name, value, [x, 0])?;
    }
    place(&mut s, "devices/capa.sym", "C1", "1p", [60, 100])?;
    place(&mut s, "devices/capa.sym", "C2", "2p", [160, 100])?;
    place(&mut s, "devices/vsource.sym", "V1", "5", [-100, 0])?;
    wire(&mut s, [-100, -30], [0, -30])?;
    label(&mut s, "devices/lab_pin.sym", "IN", [-50, -30])?;
    // `a` is at the lower end of R1, the upper of R2 and of C1.
    wire(&mut s, [0, 30], [60, 30])?;
    wire(&mut s, [60, 30], [60, 70])?;
    wire(&mut s, [60, 30], [60, -30])?;
    wire(&mut s, [60, -30], [100, -30])?;
    wire(&mut s, [100, 30], [160, 30])?;
    wire(&mut s, [160, 30], [160, 70])?;
    wire(&mut s, [160, 30], [160, -30])?;
    wire(&mut s, [160, -30], [200, -30])?;
    label(&mut s, "devices/lab_pin.sym", "MID", [130, 30])?;
    label(&mut s, "devices/opin.sym", "OUT", [200, 30])?;
    for x in [60, 160] {
        label(&mut s, "devices/gnd.sym", "0", [x, 130])?;
    }
    label(&mut s, "devices/gnd.sym", "0", [-100, 30])?;
    Ok(s)
}

fn make(s: &mut Session, names: &[&str]) -> Result<Value, EngineError> {
    let indices = select(s, names)?;
    s.execute(
        "sch.subcircuit.make",
        &json!({ "name": "part", "indices": indices }),
    )
}

#[test]
fn a_part_of_a_sheet_goes_into_a_subcircuit_and_back_and_stays_the_same_circuit() -> TestResult {
    for parts in [
        &["R2", "C1"][..],
        &["R1", "R2", "R3", "C1", "C2"],
        &["C1"],
        &["R3", "V1"],
        &["R1", "C2"],
    ] {
        let mut s = ladder()?;
        let before = circuit(&mut s)?;
        assert_eq!(before.len(), 6);
        let made = make(&mut s, parts)?;
        assert_eq!(made["parts"], json!(parts.len()));
        assert_eq!(circuit(&mut s)?, before, "{parts:?}");
        let text = s.execute("netlist.spice", &json!({}))?["spice"].to_string();
        assert!(text.contains(".subckt part "), "{text}");

        s.execute(
            "sch.subcircuit.dissolve",
            &json!({ "instance": made["name"] }),
        )?;
        assert_eq!(circuit(&mut s)?, before, "{parts:?} back");
        // Nothing uses the cell any more and no file has it, so nothing of it is saved.
        assert_eq!(s.execute("doc.sheets.unsaved", &json!({}))?, json!([]));

        // The labels that the instance had go with it: a second time adds none.
        let drawn = |s: &Session| s.document.as_schematic().map(|d| d.instances.len());
        let once = drawn(&s);
        let made = make(&mut s, parts)?;
        let back = json!({ "instance": made["name"] });
        s.execute("sch.subcircuit.dissolve", &back)?;
        assert_eq!(drawn(&s), once, "{parts:?} twice");
    }
    Ok(())
}

#[test]
fn a_net_leads_out_only_when_something_outside_uses_it() -> TestResult {
    // `a` stays inside with its three parts; the ground needs no pin.
    let mut s = ladder()?;
    let made = make(&mut s, &["R1", "R2", "C1"])?;
    let mut pins: Vec<&str> = made["pins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    pins.sort_unstable();
    assert_eq!(pins, ["IN", "MID"]);

    // A command that names a net uses it, and one that names a part is told of.
    let mut s = ladder()?;
    let code = json!({ "symbol": "devices/code_shown.sym", "pos": [400, 0],
        "props": { "name": "s1", "value": ".save v(MID) @r2[i]" } });
    s.execute("sch.instance.place", &code)?;
    let made = make(&mut s, &["R1", "R2", "R3", "C1", "C2"])?;
    let pins = made["pins"].to_string();
    assert!(pins.contains("MID") && pins.contains("OUT"), "{pins}");
    assert!(made["warnings"].to_string().contains("R2"));
    Ok(())
}

#[test]
fn making_a_subcircuit_is_one_step_that_adds_and_removes_its_files() -> TestResult {
    let mut s = ladder()?;
    let before = s.document.clone();
    make(&mut s, &["R2", "C1"])?;
    let names = |s: &mut Session| -> Result<Vec<String>, EngineError> {
        let sheets = s.execute("doc.sheets.unsaved", &json!({}))?;
        let sheets = sheets.as_array().into_iter().flatten();
        Ok(sheets
            .filter_map(|f| f["name"].as_str().map(str::to_owned))
            .collect())
    };
    assert_eq!(names(&mut s)?, ["part.fsch", "part.fsym"]);
    s.execute("edit.undo", &json!({}))?;
    assert_eq!(s.document, before);
    assert_eq!(names(&mut s)?, Vec::<String>::new());
    s.execute("edit.redo", &json!({}))?;
    assert_eq!(names(&mut s)?, ["part.fsch", "part.fsym"]);

    // In a batch it is part of the one step.
    s.execute("edit.undo", &json!({}))?;
    let indices = select(&mut s, &["R2"])?;
    let batch = json!({ "commands": [
        { "id": "sch.subcircuit.make", "params": { "name": "part", "indices": indices } },
        { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [500, 0] } },
    ] });
    s.execute("edit.batch", &batch)?;
    assert_eq!(names(&mut s)?.len(), 2);
    s.execute("edit.undo", &json!({}))?;
    assert_eq!(s.document, before);
    assert_eq!(names(&mut s)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_selection_that_cannot_move_safely_is_refused_and_nothing_changes() -> TestResult {
    let coupling = "v {xschem version=3.4.5 file_version=1.2}\nG {}\nK {type=coupler\n\
        format=\"@name @L1 @L2 @K\"\ntemplate=\"name=K1 L1=L1 L2=L2 K=0.9\"}\nV {}\nS {}\nE {}\n";
    let mut s = ladder()?;
    s.execute(
        "lib.register_symbol",
        &json!({ "name": "k.sym", "text": coupling }),
    )?;
    place(&mut s, "devices/ind.sym", "L1", "1n", [300, 0])?;
    place(&mut s, "devices/ind.sym", "L2", "2n", [400, 0])?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "k.sym", "pos": [350, 100], "name": "K1" }),
    )?;
    let before = s.document.clone();
    let error = make(&mut s, &["L1", "K1"]).err().map(|e| e.to_string());
    assert!(error.is_some_and(|e| e.contains("K1 depends on L2")));
    let no_part = s.execute("sch.subcircuit.make", &json!({ "name": "x" }));
    assert!(no_part.is_err());
    let own_name = s.execute(
        "sch.subcircuit.make",
        &json!({ "name": "ladder", "indices": [0] }),
    );
    assert!(own_name.is_err());
    assert_eq!(s.document, before);
    make(&mut s, &["L1", "L2", "K1"])?;
    Ok(())
}

#[test]
fn supplies_that_no_wire_shows_go_along() -> TestResult {
    // A logic cell names its supplies in properties; no wire shows them.
    let cell = "v {xschem version=3.4.5 file_version=1.2}\nG {}\nK {type=primitive\n\
        format=\"@name @@A @VGND @@Y inv\"\ntemplate=\"name=x1 VGND=VGND\"\nextra=\"VGND\"}\n\
        V {}\nS {}\nE {}\nB 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\n\
        B 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n";
    let mut s = Session::new();
    s.document_name = Some("gates.sch".to_owned());
    s.execute(
        "lib.register_symbol",
        &json!({ "name": "inv.sym", "text": cell }),
    )?;
    for (name, x) in [("x1", 0), ("x2", 40)] {
        let params = json!({ "symbol": "inv.sym", "pos": [x, 0], "props": { "name": name } });
        s.execute("sch.instance.place", &params)?;
    }
    let made = make(&mut s, &["x2"])?;
    assert_eq!(made["schematic"], json!("part.sch"));
    assert!(made["pins"].to_string().contains("VGND"), "{made}");
    s.execute(
        "sch.subcircuit.dissolve",
        &json!({ "instance": made["name"] }),
    )?;
    Ok(())
}

/// A resistor of `2*RV` in a subcircuit with that parameter, which its instance sets to 4k.
fn with_parameter() -> Result<Session, EngineError> {
    let mut s = Session::new();
    let sheet = "v {xschem version=3.4.5 file_version=1.2}\nG {}\nK {}\nV {}\nS {}\nE {}\n\
        C {devices/ipin.sym} 0 -30 0 0 {name=p1 lab=A}\n\
        C {devices/iopin.sym} 0 30 0 0 {name=p2 lab=B}\n\
        C {devices/res.sym} 0 0 0 0 {name=R1 value='2*RV' m=1 model=rv t='v(rv)*rv'}\n";
    let symbol = "v {xschem version=3.4.5 file_version=1.2}\nG {}\nK {type=subcircuit\n\
        format=\"@name @pinlist @symname RV=@RV\"\ntemplate=\"name=x1 RV=1k\"}\n\
        V {}\nS {}\nE {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=A dir=in}\n\
        B 5 -2.5 27.5 2.5 32.5 {name=B dir=inout}\n";
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "r.sch", "text": sheet }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({ "name": "r.sym", "text": symbol }),
    )?;
    let params = json!({ "symbol": "r.sym", "pos": [0, 0], "props": { "name": "x1", "RV": "4k" } });
    s.execute("sch.instance.place", &params)?;
    Ok(s)
}

#[test]
fn parameters_keep_their_values() -> TestResult {
    // The values of an instance end up in the parts.
    let mut s = with_parameter()?;
    s.execute("sch.subcircuit.dissolve", &json!({ "instance": "x1" }))?;
    let sheet = s.document.as_schematic().cloned().unwrap_or_default();
    let value = sheet.instances.iter().find_map(|i| i.props.get("value"));
    assert_eq!(value, Some("'2*4k'"));
    let of = |key: &str| sheet.instances.iter().find_map(|i| i.props.get(key));
    assert_eq!(of("model"), Some("rv"), "the name of a model");
    assert_eq!(of("t"), Some("'v(rv)*4k'"), "the name of a net");

    // A part that goes one sheet deeper still gets the parameter of its old sheet.
    let mut s = with_parameter()?;
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    make(&mut s, &["R1"])?;
    s.execute("hier.ascend", &json!({}))?;
    let text = s.execute("netlist.spice", &json!({}))?["spice"].to_string();
    assert!(
        text.contains("part RV=RV") && text.contains("RV=1k"),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_bus_leads_out_as_one_pin() -> TestResult {
    let mut s = Session::new();
    for (i, net) in ["D[1]", "D[0]"].into_iter().enumerate() {
        let x = i32::try_from(i).unwrap_or(0) * 100;
        place(
            &mut s,
            "devices/res.sym",
            &format!("R{i}"),
            &format!("{i}k"),
            [x, 0],
        )?;
        label(&mut s, "devices/lab_pin.sym", net, [x, -30])?;
        label(&mut s, "devices/gnd.sym", "0", [x, 30])?;
        place(
            &mut s,
            "devices/res.sym",
            &format!("R{}", i + 5),
            &format!("{i}M"),
            [x, 200],
        )?;
        label(&mut s, "devices/lab_pin.sym", net, [x, 170])?;
    }
    let params = json!({ "symbol": "devices/res.sym", "pos": [300, 0],
        "props": { "name": "R9[1:0]", "value": "9k" } });
    s.execute("sch.instance.place", &params)?;
    label(&mut s, "devices/lab_pin.sym", "D[1:0]", [300, -30])?;
    let before = circuit(&mut s)?;
    let made = make(&mut s, &["R0", "R1", "R9[1:0]"])?;
    assert_eq!(made["pins"], json!(["D[1:0]"]));
    assert_eq!(circuit(&mut s)?, before);
    s.execute(
        "sch.subcircuit.dissolve",
        &json!({ "instance": made["name"] }),
    )?;
    assert_eq!(circuit(&mut s)?, before);
    Ok(())
}

#[test]
fn the_bulk_of_a_transistor_with_three_pins_stays_connected() -> TestResult {
    let nmos = "v {xschem version=3.4.5 file_version=1.2}\nG {}\nK {type=nmos\n\
        format=\"@name @pinlist @body lib__@model w=@w\"\ntemplate=\"name=M1 body=GND model=n w=1\"}\n\
        V {}\nS {}\nE {}\nB 5 17.5 -32.5 22.5 -27.5 {name=D dir=inout}\n\
        B 5 -22.5 -2.5 -17.5 2.5 {name=G dir=in}\nB 5 17.5 27.5 22.5 32.5 {name=S dir=inout}\n";
    let mut s = Session::new();
    s.document_name = Some("amp.sch".to_owned());
    s.execute(
        "lib.register_symbol",
        &json!({ "name": "n3.sym", "text": nmos }),
    )?;
    for (name, body, x) in [("M1", "SUB", 0), ("M2", "0", 200)] {
        let params =
            json!({ "symbol": "n3.sym", "pos": [x, 0], "props": { "name": name, "body": body } });
        s.execute("sch.instance.place", &params)?;
    }
    let made = make(&mut s, &["M1", "M2"])?;
    let pins = made["pins"].to_string();
    assert!(pins.contains("SUB") && !pins.contains("\"0\""), "{pins}");
    s.execute(
        "sch.subcircuit.dissolve",
        &json!({ "instance": made["name"] }),
    )?;
    let text = s.execute("netlist.spice", &json!({}))?["spice"].to_string();
    assert!(
        text.contains(" SUB lib__n") && text.contains(" 0 lib__n"),
        "{text}"
    );
    Ok(())
}

/// Nets inside whose new names were those of other nets joined them, and the check did not see it.
#[test]
fn nets_that_have_the_name_of_another_one_stay_apart_when_dissolved() -> TestResult {
    let mut s = Session::new();
    let res = |name: &str, value: &str, x: i32, a: &str, b: &str| {
        format!(
            "C {{devices/res.sym}} {x} 0 0 0 {{name={name} value={value}}}\n\
             C {{devices/lab_pin.sym}} {x} -30 0 0 {{name=l1 lab={a}}}\n\
             C {{devices/lab_pin.sym}} {x} 30 0 0 {{name=l2 lab={b}}}\n"
        )
    };
    let head = "v {xschem version=3.4.5 file_version=1.2}\n";
    let inside = [
        "C {devices/ipin.sym} 0 -90 0 0 {name=p1 lab=A}\n".to_owned(),
        res("R1", "1k", 0, "A", "mid"),
        res("R2", "2k", 100, "mid", "x1_mid_2"),
        res("R3", "3k", 200, "x1_mid_2", "w"),
        res("R4", "4k", 300, "w", "0"),
    ];
    let symbol = "v {xschem version=3.4.5 file_version=1.2}\nK {type=subcircuit\n\
        format=\"@name @pinlist @symname\"\ntemplate=\"name=x1\"}\n\
        B 5 -2.5 -32.5 2.5 -27.5 {name=A dir=in}\n";
    let outside = [
        "C {part.sym} 600 0 0 0 {name=x1}\n".to_owned(),
        "C {devices/lab_pin.sym} 600 -30 0 0 {name=l1 lab=IN}\n".to_owned(),
        "N 900 0 960 0 {lab=q,w}\n".to_owned(),
        res("R1", "11k", 0, "IN", "mid"),
        res("R2", "12k", 100, "mid", "x1_mid"),
        res("R3", "13k", 200, "x1_mid", "w"),
    ];
    let put = |name: &str, text: String| json!({ "name": name, "text": text });
    let sheet = put("part.sch", head.to_owned() + &inside.concat());
    s.execute("lib.register_schematic", &sheet)?;
    s.execute("lib.register_symbol", &put("part.sym", symbol.to_owned()))?;
    let sheet = put("top.sch", head.to_owned() + &outside.concat());
    s.execute("doc.load", &sheet)?;
    let before = circuit(&mut s)?;
    assert_eq!(before.len(), 7);
    s.execute("sch.subcircuit.dissolve", &json!({ "instance": "x1" }))?;
    assert_eq!(circuit(&mut s)?, before);
    Ok(())
}

/// Only the sheet itself was put back, not the cell that a step had made or taken away.
#[test]
fn scripts_and_batches_take_back_the_cells_they_made_or_took_away() -> TestResult {
    let mut s = ladder()?;
    let unsaved = |s: &mut Session| s.execute("doc.sheets.unsaved", &json!({}));
    let count = |list: &Value| list.as_array().map(Vec::len);
    let make = "ferroschem.exec('sch.subcircuit.make', { name = 'part', indices = {1, 3} })";
    let failing = json!({ "code": format!("{make}\nerror('stop')") });
    assert!(s.execute("script.eval", &failing).is_err());
    assert_eq!(unsaved(&mut s)?, json!([]));

    let before = s.document.clone();
    s.execute("script.eval", &json!({ "code": make }))?;
    assert_eq!(count(&unsaved(&mut s)?), Some(2));
    s.execute("edit.undo", &json!({}))?;
    assert_eq!(s.document, before);
    assert_eq!(unsaved(&mut s)?, json!([]));
    s.execute("edit.redo", &json!({}))?;

    let step = json!({ "id": "sch.subcircuit.dissolve", "params": { "instance": "x1" } });
    s.execute("edit.batch", &json!({ "commands": [step] }))?;
    assert_eq!(unsaved(&mut s)?, json!([]));
    s.execute("edit.undo", &json!({}))?;
    assert_eq!(count(&unsaved(&mut s)?), Some(2), "the cell is back");
    let text = s.execute("netlist.spice", &json!({}))?["spice"].to_string();
    assert!(text.contains(".subckt part "), "{text}");

    // A cell cannot have the name of a sheet above it either.
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    let name = json!({ "name": "ladder", "indices": select(&mut s, &["R2"])? });
    assert!(s.execute("sch.subcircuit.make", &name).is_err());
    Ok(())
}

#[test]
fn a_supply_that_only_a_label_names_is_one_in_the_new_sheet_too() -> TestResult {
    let mut s = Session::new();
    s.document_name = Some("top.sch".to_owned());
    place(&mut s, "devices/vsource.sym", "V1", "1.8", [0, 0])?;
    label(&mut s, "devices/vdd.sym", "VDD", [0, -30])?;
    label(&mut s, "devices/gnd.sym", "0", [0, 30])?;
    place(&mut s, "devices/res.sym", "R1", "1k", [200, 0])?;
    label(&mut s, "devices/lab_pin.sym", "VDD", [200, -30])?;
    label(&mut s, "devices/lab_pin.sym", "OUT", [200, 30])?;
    place(&mut s, "devices/res.sym", "R2", "2k", [300, 0])?;
    label(&mut s, "devices/lab_pin.sym", "OUT", [300, -30])?;
    label(&mut s, "devices/gnd.sym", "0", [300, 30])?;
    let before = circuit(&mut s)?;
    let made = make(&mut s, &["R1"])?;
    assert_eq!(circuit(&mut s)?, before);
    s.execute("hier.descend", &json!({ "instance": made["name"] }))?;
    let sheet = s.document.as_schematic().cloned().unwrap_or_default();
    let supplies = |i: &&ferroschem_core::Instance| i.symbol.contains("vdd");
    assert_eq!(sheet.instances.iter().filter(supplies).count(), 1);
    Ok(())
}
