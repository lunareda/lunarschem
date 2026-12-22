// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for M10A Phase 4 power-user editing commands:
//! clipboard (`edit.copy`/`cut`/`paste`/`duplicate`), rigid multi-object D4
//! transforms (`edit.rotate`/`flip`), rubberband wires (`edit.move`), cross-sheet
//! net highlighting (`net.highlight.*`), hierarchical Find/Replace (`doc.find`/`replace`),
//! `hier.navigate`, and `erc.run`.

use ferroschem_core::{Point, Rotation};
use ferroschem_engine::{EngineError, Session};
use serde_json::{Value, json};

fn register_base_lib(s: &mut Session) -> Result<(), EngineError> {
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
            "name": "devices/ipin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/opin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=opin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/gnd.sym",
            "text": "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n"
        }),
    )?;
    Ok(())
}

#[test]
fn clipboard_copy_cut_paste_duplicate_and_symbol_paste_work_cleanly() -> Result<(), EngineError> {
    let mut s = Session::new();
    register_base_lib(&mut s)?;

    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [40.0, 40.0], "props": { "value": "4.7k" } }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [40.0, 10.0], "b": [80.0, 10.0], "props": { "lab": "VIN" } }),
    )?;
    s.execute("sel.all", &Value::Null)?;

    let copied = s.execute("edit.copy", &Value::Null)?;
    assert_eq!(copied["counts"]["instances"], json!(1));
    assert_eq!(copied["counts"]["wires"], json!(1));
    assert!(s.clipboard_snippet().is_some());

    // Paste with renumbering creates R2 + new wire and selects pasted objects.
    let pasted = s.execute("edit.paste", &json!({ "pos": [140.0, 40.0], "snap": true }))?;
    assert_eq!(pasted["counts"]["instances"], json!(1));
    assert_eq!(pasted["counts"]["wires"], json!(1));
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("sch".into()))?;
    assert_eq!(sch.instances.len(), 2);
    assert_eq!(sch.instances[1].instance_name(), Some("R2"));
    assert_eq!(sch.instances[1].props.get("value"), Some("4.7k"));

    // Duplicate does not clobber clipboard and creates R3.
    let prev_clip = s.clipboard_snippet().map(str::to_owned);
    s.execute("sel.set", &json!({ "instances": [0] }))?;
    s.execute("edit.duplicate", &json!({ "dx": 0.0, "dy": 60.0 }))?;
    assert_eq!(s.clipboard_snippet(), prev_clip.as_deref());
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("sch".into()))?;
    assert_eq!(sch.instances[2].instance_name(), Some("R3"));

    // Cut removes selection as 1 undoable step.
    s.execute("sel.set", &json!({ "instances": [2] }))?;
    s.execute("edit.cut", &Value::Null)?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(2)
    );
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(3)
    );

    // Symbol clipboard copy/paste deduplicates pin names.
    s.execute("doc.new", &json!({ "kind": "symbol", "name": "test.fsym" }))?;
    s.execute(
        "sym.pin.add",
        &json!({ "name": "IN", "dir": "in", "pos": [-40.0, 0.0] }),
    )?;
    s.execute(
        "gfx.rect.add",
        &json!({ "a": [-20.0, -20.0], "b": [20.0, 20.0] }),
    )?;
    s.execute("sel.all", &Value::Null)?;
    s.execute("edit.copy", &Value::Null)?;
    s.execute("edit.paste", &json!({ "dx": 0.0, "dy": 40.0 }))?;
    let sym = s
        .document
        .as_symbol()
        .ok_or_else(|| EngineError::InvalidParams("sym".into()))?;
    assert_eq!(sym.pins.len(), 2);
    assert_ne!(sym.pins[0].name, sym.pins[1].name);
    Ok(())
}

#[test]
fn rigid_group_rotate_flip_and_orthogonal_rubberband_move() -> Result<(), EngineError> {
    let mut s = Session::new();
    register_base_lib(&mut s)?;

    // Place R1 at (100, 100): pins at P=(100, 70) and M=(100, 130).
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [100.0, 100.0], "snap": false }),
    )?;
    // Wire 0 attached to P=(100, 70) from fixed (20, 70) -> horizontal wire.
    s.execute(
        "sch.wire.add",
        &json!({ "a": [20.0, 70.0], "b": [100.0, 70.0], "snap": false }),
    )?;
    // Wire 1 attached to M=(100, 130) to fixed (100, 180) -> vertical wire.
    s.execute(
        "sch.wire.add",
        &json!({ "a": [100.0, 130.0], "b": [100.0, 180.0], "snap": false }),
    )?;

    // Move R1 by (+40, +20) with orthogonal rubberband + 90-deg CW rotation in 1 undo step.
    s.execute("sel.set", &json!({ "instances": [0] }))?;
    let mv = s.execute(
        "edit.move",
        &json!({
            "dx": 40.0,
            "dy": 20.0,
            "snap": false,
            "rubberband": "orthogonal",
            "rot": 1
        }),
    )?;
    assert_eq!(mv["stretched_wires"], json!(2));
    assert_eq!(mv["added_wires"], json!(2));

    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("sch".into()))?;
    assert_eq!(sch.instances[0].pos, Point::new(140.0, 120.0));
    assert_eq!(sch.instances[0].rot, Rotation::Deg90);
    // All wires remain strictly orthogonal (either H or V)!
    for w in &sch.wires {
        assert!(
            (w.a.x - w.b.x).abs() < 1e-6 || (w.a.y - w.b.y).abs() < 1e-6,
            "expected orthogonal wire, got {:?} -> {:?}",
            w.a,
            w.b
        );
    }

    // One undo reverts instance pos, rotation, stretched wires, and added jog wires atomically.
    s.execute("edit.undo", &Value::Null)?;
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("sch".into()))?;
    assert_eq!(sch.instances[0].pos, Point::new(100.0, 100.0));
    assert_eq!(sch.instances[0].rot, Rotation::Deg0);
    assert_eq!(sch.wires.len(), 2);

    // Rigid multi-object rotate & flip around group center.
    s.execute("sel.set", &json!({ "instances": [0], "wires": [0] }))?;
    s.execute(
        "edit.rotate",
        &json!({ "quarter_turns": 1, "pivot": [100.0, 100.0] }),
    )?;
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("sch".into()))?;
    assert_eq!(sch.instances[0].rot, Rotation::Deg90);
    // Wire (20,70)-(100,70) rotated 90 CW around (100,100) -> (130,20)-(130,100)
    assert_eq!(sch.wires[0].a, Point::new(130.0, 20.0));
    assert_eq!(sch.wires[0].b, Point::new(130.0, 100.0));

    s.execute(
        "edit.flip",
        &json!({ "axis": "x", "pivot": [100.0, 100.0] }),
    )?;
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("sch".into()))?;
    assert!(sch.instances[0].flip);
    assert_eq!(sch.wires[0].a, Point::new(70.0, 20.0));
    Ok(())
}

#[test]
fn cross_sheet_highlighting_hierarchical_find_replace_and_erc() -> Result<(), EngineError> {
    let mut s = Session::new();
    register_base_lib(&mut s)?;

    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "sub_stage.sym",
            "text": "v {xschem version=3.4.8}\nK {type=subcircuit schematic=sub_stage.sch template=\"name=X1\"}\nB 5 -22.5 -2.5 -17.5 2.5 {name=VIN dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=VOUT dir=out}\n"
        }),
    )?;
    let sub_sch = "\
v {xschem version=3.4.8}
C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=VIN}
C {devices/opin.sym} 100 0 0 0 {name=p2 lab=VOUT}
C {devices/res.sym} 50 0 1 0 {name=Rstage value=10k}
N 0 0 20 0 {}
N 80 0 100 0 {}
";
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "sub_stage.sch", "text": sub_sch }),
    )?;

    let top_sch = "\
v {xschem version=3.4.8}
C {devices/ipin.sym} 0 0 0 0 {name=p_in lab=SIG_IN}
C {sub_stage.sym} 60 0 0 0 {name=Xamp}
C {devices/opin.sym} 120 0 0 0 {name=p_out lab=SIG_OUT}
N 0 0 40 0 {lab=SIG_IN}
N 80 0 120 0 {lab=SIG_OUT}
";
    s.execute("doc.load", &json!({ "name": "top.sch", "text": top_sch }))?;

    // 1. Highlight SIG_IN on top -> descend into Xamp -> VIN is highlighted on sub_stage!
    s.execute("net.highlight.add", &json!({ "net": "SIG_IN", "color": 2 }))?;
    s.execute("hier.descend", &json!({ "instance": "Xamp" }))?;
    let hl_child = s.execute("net.highlight.list", &Value::Null)?;
    assert_eq!(hl_child["nets"], json!([{ "net": "VIN", "color": 2 }]));

    // Highlight VOUT in child -> ascend -> SIG_OUT is highlighted in parent!
    s.execute("net.highlight.add", &json!({ "net": "VOUT", "color": 5 }))?;
    s.execute("hier.ascend", &Value::Null)?;
    assert_eq!(s.highlighted_nets().get("SIG_OUT"), Some(&5));

    // 2. Hierarchical Find & Replace with single-undo cross-sheet rollback.
    let found = s.execute("doc.find", &json!({ "query": "10k", "scope": "hierarchy" }))?;
    assert_eq!(found["count"], json!(1));
    assert_eq!(found["matches"][0]["hier_path"], json!(["Xamp"]));

    let replaced = s.execute(
        "doc.replace",
        &json!({
            "query": "^10k$",
            "replacement": "22k",
            "scope": "hierarchy",
            "regex": true
        }),
    )?;
    assert_eq!(replaced["replaced_count"], json!(1));
    assert_eq!(
        s.execute("doc.find", &json!({ "query": "22k", "scope": "hierarchy" }))?["count"],
        json!(1)
    );

    // Undo reverts subcircuit library modification too!
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(
        s.execute("doc.find", &json!({ "query": "10k", "scope": "hierarchy" }))?["count"],
        json!(1)
    );

    // AI proposal rejects scope="hierarchy" doc.replace.
    let ai_bad = s.execute(
        "ai.proposal.stage",
        &json!({
            "label": "Bad hierarchy replace",
            "commands": [{
                "id": "doc.replace",
                "params": { "query": "10k", "replacement": "1k", "scope": "hierarchy" }
            }]
        }),
    );
    assert!(ai_bad.is_err());

    // 3. `erc.run` across hierarchy + `hier.navigate`.
    let erc = s.execute("erc.run", &json!({ "hierarchy": true }))?;
    assert_eq!(erc["sheets_checked"], json!(2));
    assert_eq!(erc["error_count"], json!(0));
    assert_eq!(erc["warning_count"], json!(0));

    let nav = s.execute("hier.navigate", &json!({ "path": ["Xamp"] }))?;
    assert_eq!(nav["path"], json!("Xamp."));
    // Add a floating wire in child sheet, ascend, and verify hierarchical ERC reports it with hier_path.
    s.execute(
        "sch.wire.add",
        &json!({ "a": [200.0, 200.0], "b": [240.0, 200.0], "lab": "FLOAT_SUB" }),
    )?;
    let nav_root = s.execute("hier.navigate", &json!({ "path": [] }))?;
    assert_eq!(nav_root["path"], json!(""));
    let erc2 = s.execute("erc.run", &json!({ "hierarchy": true }))?;
    assert_eq!(erc2["warning_count"], json!(1));
    assert_eq!(erc2["issues"][0]["hier_path"], json!(["Xamp"]));
    Ok(())
}
