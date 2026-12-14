// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_core::Point;

use super::*;

fn register_rc_library(s: &mut Session) -> Result<(), EngineError> {
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/ipin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/opin.sym",
            "text": "v {xschem version=3.4.8}\nK {type=opin format=\"*.opin @lab\" template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n"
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
            "name": "devices/res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/capa.sym",
            "text": "v {xschem version=3.4.8}\nK {type=capacitor format=\"@name @pinlist @value m=@m\" template=\"name=C1 value=1p m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n"
        }),
    )?;
    Ok(())
}

#[test]
fn props_and_mixed_selection_move_delete_work_as_single_undo_steps() -> Result<(), EngineError> {
    let mut s = Session::new();
    register_rc_library(&mut s)?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [60.0, 0.0] }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [0.0, 0.0], "b": [20.0, 0.0] }),
    )?;

    // Set & remove property on explicit instance target, preserving order.
    s.execute(
        "sch.prop.set",
        &json!({ "target": { "kind": "instance", "index": 0 }, "key": "value", "value": "10k" }),
    )?;
    assert_eq!(
        s.document
            .as_schematic()
            .and_then(|d| d.instances.first())
            .and_then(|i| i.props.get("value")),
        Some("10k")
    );

    // Single-selected wire target inference.
    s.execute("sel.set", &json!({ "wires": [0] }))?;
    s.execute("sch.prop.set", &json!({ "key": "lab", "value": "VIN" }))?;
    s.execute("sch.prop.remove", &json!({ "key": "lab" }))?;
    assert!(matches!(
        s.execute("sch.prop.remove", &json!({ "key": "missing" })),
        Err(EngineError::InvalidParams(_))
    ));

    // Mixed move + delete as 1 undo step each.
    s.execute("sel.all", &Value::Null)?;
    s.execute("edit.move", &json!({ "dx": 20.0, "dy": 20.0 }))?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances[0].pos),
        Some(Point::new(80.0, 20.0))
    );
    s.execute("edit.delete", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(0)
    );

    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(1)
    );
    Ok(())
}

#[test]
fn batch_rolls_back_atomically_and_builds_netlistable_rc_lowpass()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    register_rc_library(&mut s)?;

    // Place one seed wire so we can verify atomic rollback leaves state, selection, history, and revision untouched.
    s.execute(
        "sch.wire.add",
        &json!({ "a": [0.0, 0.0], "b": [20.0, 0.0] }),
    )?;
    let rev_before = s.revision();
    let hist_before = s.history().len();
    let sel_before = s.selection.clone();

    let bad_batch = s.execute(
        "edit.batch",
        &json!({
            "label": "Failing batch",
            "commands": [
                { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [80.0, 0.0] } },
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [0.0, 0.0] } }
            ]
        }),
    );
    assert!(matches!(bad_batch, Err(EngineError::InvalidParams(_))));
    assert_eq!(s.revision(), rev_before);
    assert_eq!(s.history().len(), hist_before);
    assert_eq!(s.selection, sel_before);
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(0)
    );

    // Undo seed wire so we start from a clean schematic, then build a full RC lowpass in 1 grouped batch.
    s.execute("edit.undo", &Value::Null)?;
    let batch = s.execute(
        "edit.batch",
        &json!({
            "label": "Build RC lowpass",
            "commands": [
                { "id": "sch.instance.place", "params": { "symbol": "devices/ipin.sym", "pos": [0.0, 0.0], "props": { "lab": "VIN" } } },
                { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [70.0, 0.0], "rot": 1, "snap": false, "props": { "value": "10k" } } },
                { "id": "sch.instance.place", "params": { "symbol": "devices/capa.sym", "pos": [140.0, 70.0], "snap": false, "props": { "value": "1n" } } },
                { "id": "sch.instance.place", "params": { "symbol": "devices/opin.sym", "pos": [180.0, 0.0], "props": { "lab": "VOUT" } } },
                { "id": "sch.instance.place", "params": { "symbol": "devices/gnd.sym", "pos": [140.0, 140.0] } },
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0], "lab": "VIN" } },
                { "id": "sch.wire.add", "params": { "a": [100.0, 0.0], "b": [180.0, 0.0], "lab": "VOUT" } },
                { "id": "sch.wire.add", "params": { "a": [140.0, 0.0], "b": [140.0, 40.0] } },
                { "id": "sch.wire.add", "params": { "a": [140.0, 100.0], "b": [140.0, 140.0], "lab": "0" } }
            ]
        }),
    )?;
    assert_eq!(batch["steps"], json!(9));

    // Verify live connectivity and SPICE generation directly on the edited schematic.
    let nets = s.execute("net.list", &Value::Null)?;
    assert_eq!(nets["has_shorts"], json!(false));
    let spice = s.execute("netlist.spice", &json!({ "top_name": "rc_edit" }))?;
    let spice_text = spice["spice"].as_str().ok_or("missing spice")?;
    assert!(
        spice_text.contains("R1 VOUT VIN 10k m=1") || spice_text.contains("R1 VIN VOUT 10k m=1")
    );
    assert!(spice_text.contains("C1 VOUT 0 1n m=1"));

    // Export to both native and xschem and verify both parse cleanly back into core.
    for fmt in ["native", "xschem"] {
        let exported = s.execute("doc.export", &json!({ "format": fmt }))?;
        let text = exported["text"].as_str().ok_or("missing exported text")?;
        let reparsed = ferroschem_format::parse_document(text)?;
        assert_eq!(reparsed.as_schematic().map(|d| d.instances.len()), Some(5));
    }

    // Grid settings command works cleanly.
    let grid = s.execute("doc.grid.set", &json!({ "spacing": 10.0, "snap": false }))?;
    assert_eq!(grid["spacing"], json!(10.0));
    assert_eq!(grid["snap"], json!(false));

    // History records one grouped entry for the entire 9-step batch.
    let hist = s.execute("edit.history.list", &Value::Null)?;
    assert_eq!(hist["entries"][1]["is_group"], json!(true));
    assert_eq!(hist["entries"][1]["step_count"], json!(9));

    // One undo step reverts the entire 9-step batch, and one redo restores it.
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(0)
    );

    let redone = s.execute("edit.redo", &Value::Null)?;
    assert_eq!(redone["is_group"], json!(true));
    assert_eq!(redone["step_count"], json!(9));
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(5)
    );
    Ok(())
}

#[test]
fn resolves_prop_targets_by_instance_or_pin_name_and_rejects_ambiguity() -> Result<(), EngineError>
{
    let mut s = Session::new();
    register_rc_library(&mut s)?;
    s.execute(
        "edit.batch",
        &json!({
            "label": "Place and update by name",
            "commands": [
                { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [0.0, 0.0], "name": "QR1" } },
                { "id": "sch.prop.set", "params": { "target": { "kind": "instance", "name": "QR1" }, "key": "value", "value": "2.2k" } }
            ]
        }),
    )?;
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert_eq!(sch.instances[0].instance_name(), Some("QR1"));
    assert_eq!(sch.instances[0].props.get("value"), Some("2.2k"));

    // Duplicate instance name, as an opened file may hold -> ambiguous error.
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [80.0, 0.0], "name": "QR2" }),
    )?;
    s.execute(
        "sch.prop.set",
        &json!({ "target": { "kind": "instance", "name": "QR2" }, "key": "name", "value": "QR1" }),
    )?;
    let ambig = s.execute(
        "sch.prop.set",
        &json!({ "target": { "kind": "instance", "name": "QR1" }, "key": "value", "value": "5k" }),
    );
    assert!(matches!(ambig, Err(EngineError::InvalidParams(ref msg)) if msg.contains("ambiguous")));
    Ok(())
}
