// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn adds_manhattan_wires_and_auto_splits_t_junctions() -> Result<(), EngineError> {
    let mut s = Session::new();

    // Horizontal trunk wire from (0, 0) to (100, 0) carrying lab=NET1 itself.
    let trunk = s.execute(
        "sch.wire.add",
        &json!({ "a": [2.0, 1.0], "b": [99.0, -2.0], "props": { "lab": "NET1" } }),
    )?;
    assert_eq!(trunk["added"], json!([0]));
    assert_eq!(trunk["splits"], json!(0));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));

    // Check grid snap snapped (2,1)->(0,0) and (99,-2)->(100,0).
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert_eq!(sch.wires[0].a, Point::new(0.0, 0.0));
    assert_eq!(sch.wires[0].b, Point::new(100.0, 0.0));

    // Manhattan-V branch from (40, 0) to (80, 60) should split trunk at (40, 0) and emit 2 segments.
    let branch = s.execute(
        "sch.wire.add",
        &json!({ "a": [40.0, 0.0], "b": [80.0, 60.0], "route": "manhattan_v" }),
    )?;
    assert_eq!(branch["splits"], json!(1));
    assert_eq!(branch["wire_count"], json!(4));

    // Trunk segments both preserve lab=NET1.
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert_eq!(sch.wires[0].b, Point::new(40.0, 0.0));
    assert_eq!(sch.wires[0].label(), Some("NET1"));
    assert_eq!(sch.wires[1].a, Point::new(40.0, 0.0));
    assert_eq!(sch.wires[1].b, Point::new(100.0, 0.0));
    assert_eq!(sch.wires[1].label(), Some("NET1"));

    // Drawing across an existing endpoint at (80, 60) with split=true splits the new wire too.
    let cross_end = s.execute(
        "sch.wire.add",
        &json!({ "a": [80.0, 20.0], "b": [80.0, 100.0], "snap": false }),
    )?;
    assert_eq!(cross_end["added"].as_array().map(Vec::len), Some(2));

    // Unsplit mode leaves existing wires intact.
    let no_split = s.execute(
        "sch.wire.add",
        &json!({ "a": [20.0, 0.0], "b": [20.0, 40.0], "split": false }),
    )?;
    assert_eq!(no_split["splits"], json!(0));
    Ok(())
}

#[test]
fn rejects_zero_length_and_supports_move_delete_and_undo_redo() -> Result<(), EngineError> {
    let mut s = Session::new();
    assert!(matches!(
        s.execute("sch.wire.add", &json!({ "a": [2.0, 3.0], "b": [4.0, 4.0] })),
        Err(EngineError::InvalidParams(_))
    ));

    s.execute(
        "sch.wire.add",
        &json!({ "a": [0.0, 0.0], "b": [60.0, 0.0] }),
    )?;
    s.execute("sch.wire.move", &json!({ "dx": 20.0, "dy": 40.0 }))?;

    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert_eq!(sch.wires[0].a, Point::new(20.0, 40.0));
    assert_eq!(sch.wires[0].b, Point::new(80.0, 40.0));

    s.execute("sch.wire.delete", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));

    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
    s.execute("edit.redo", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
    Ok(())
}

/// `add_wire(..., { lab = "X" })` names the net the way the Net Label tool
/// does: the same label part, placed the same way, once per net, and nothing
/// written on the wire. The netlist is the one the user expects.
#[test]
fn a_scripted_wire_label_is_the_net_label_tool_part() -> Result<(), EngineError> {
    let mut s = Session::new();
    let built = s.execute(
        "script.eval",
        &json!({ "code": r#"
            lunarschem.place("devices/vsource.sym", {-140, 20}, { props = { name = "V1", value = "dc 0 ac 1" } })
            lunarschem.place("devices/gnd.sym", {-140, 50})
            lunarschem.place("devices/res.sym", {40, -40}, { rot = 3, props = { name = "R1", value = "10k" } })
            lunarschem.place("devices/capa.sym", {120, 20}, { props = { name = "C1", value = "100p" } })
            lunarschem.place("devices/gnd.sym", {120, 80})
            lunarschem.add_wire({-140, -10}, {-140, -40}, { lab = "VIN" })
            lunarschem.add_wire({-140, -40}, {10, -40}, { lab = "VIN" })
            lunarschem.add_wire({70, -40}, {160, -40}, { lab = "VOUT" })
            lunarschem.add_wire({120, -40}, {120, -10}, { lab = "VOUT" })
            lunarschem.add_wire({120, 50}, {120, 80}, { lab = "0" })
        "# }),
    )?;
    assert_eq!(built["mutated"], json!(true));
    let spice = s.execute("netlist.spice", &json!({}))?;
    let text = spice["spice"].as_str().unwrap_or_default();
    for line in [
        "V1 VIN 0 dc 0 ac 1",
        "R1 VIN VOUT 10k m=1",
        "C1 VOUT 0 100p m=1",
    ] {
        assert!(text.contains(line), "missing `{line}` in\n{text}");
    }

    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert!(sch.wires.iter().all(|w| w.label().is_none()));
    let labels: Vec<_> = sch
        .instances
        .iter()
        .filter(|i| i.symbol == super::super::wire_label::NET_LABEL_SYMBOL)
        .cloned()
        .collect();
    // One per net; ground already names "0".
    let names: Vec<_> = labels.iter().filter_map(|i| i.props.get("lab")).collect();
    assert_eq!(names, ["VIN", "VOUT"]);

    // The Net Label tool places the same part, the same way (its `commit_place`).
    let vin = labels
        .first()
        .ok_or_else(|| EngineError::InvalidParams("no label".into()))?;
    s.execute(
        "sch.instance.place",
        &json!({
            "symbol": "devices/lab_pin.sym", "pos": [vin.pos.x, vin.pos.y],
            "rot": 0, "flip": false, "snap": true, "name_in_use": "next",
            "props": { "lab": "VIN" },
        }),
    )?;
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    let by_tool = sch
        .instances
        .last()
        .ok_or_else(|| EngineError::InvalidParams("no instance".into()))?;
    assert_eq!(
        (
            &by_tool.symbol,
            by_tool.pos,
            by_tool.rot,
            by_tool.flip,
            by_tool.props.get("lab")
        ),
        (
            &vin.symbol,
            vin.pos,
            vin.rot,
            vin.flip,
            vin.props.get("lab")
        )
    );

    // From the canvas menu, `sch.wire.label` finds the label already on a net.
    let found = s.execute("sch.wire.label", &json!({ "index": 1 }))?;
    assert_eq!(found["placed"], json!(false));
    assert_eq!(found["net"], json!("VIN"));
    Ok(())
}
