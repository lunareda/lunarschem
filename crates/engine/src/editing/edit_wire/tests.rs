// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn adds_manhattan_wires_and_auto_splits_t_junctions() -> Result<(), EngineError> {
    let mut s = Session::new();

    // Horizontal trunk wire from (0, 0) to (100, 0) with label NET1.
    let trunk = s.execute(
        "sch.wire.add",
        &json!({ "a": [2.0, 1.0], "b": [99.0, -2.0], "lab": "NET1" }),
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
