// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_core::transform_symbol_point;

use super::*;

fn session_with_resistor() -> Result<Session, EngineError> {
    let mut s = Session::new();
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;
    Ok(s)
}

#[test]
fn places_with_template_seeding_and_auto_designators() -> Result<(), EngineError> {
    let mut s = session_with_resistor()?;

    let r1 = s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [38.0, 21.0] }),
    )?;
    assert_eq!(r1["name"], json!("R1"));
    assert_eq!(r1["pos"], json!([40.0, 20.0]));

    let r2 = s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [100.0, 20.0], "props": { "value": "4.7k" } }),
    )?;
    assert_eq!(r2["name"], json!("R2"));

    let custom = s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [160.0, 20.0], "props": { "name": "R_LOAD" } }),
    )?;
    assert_eq!(custom["name"], json!("R_LOAD"));

    let top_name = s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [220.0, 20.0], "name": "QR1" }),
    )?;
    assert_eq!(top_name["name"], json!("QR1"));

    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert_eq!(sch.instances[1].props.get("value"), Some("4.7k"));
    assert_eq!(sch.instances[1].props.get("m"), Some("1"));
    Ok(())
}

#[test]
fn moves_rotates_flips_and_deletes_instances_accurately() -> Result<(), EngineError> {
    let mut s = session_with_resistor()?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [40.0, 40.0] }),
    )?;

    // Absolute & relative move.
    s.execute("sch.instance.move", &json!({ "pos": [82.0, 58.0] }))?;
    s.execute("sch.instance.move", &json!({ "dx": 20.0, "dy": -20.0 }))?;
    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert_eq!(sch.instances[0].pos, Point::new(100.0, 40.0));

    // Rotate clockwise & counter-clockwise.
    s.execute("sch.instance.rotate", &json!({ "turns": 1 }))?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances[0].rot),
        Some(Rotation::Deg90)
    );
    s.execute("sch.instance.rotate", &json!({ "turns": -2 }))?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances[0].rot),
        Some(Rotation::Deg270)
    );

    // Verify exact D4 world-axis mirror across all 4 rotations and both flip states.
    let local = Point::new(10.0, 20.0);
    let origin = Point::new(0.0, 0.0);
    for q in 0..4_u16 {
        let Some(rot) = Rotation::from_quarter_turns(q) else {
            continue;
        };
        for flip in [false, true] {
            let before = transform_symbol_point(local, origin, rot, flip);
            let (rx, fx) = mirror_d4(rot, flip, "x")?;
            let after_x = transform_symbol_point(local, origin, rx, fx);
            assert_eq!(after_x, Point::new(-before.x, before.y));

            let (ry, fy) = mirror_d4(rot, flip, "y")?;
            let after_y = transform_symbol_point(local, origin, ry, fy);
            assert_eq!(after_y, Point::new(before.x, -before.y));
        }
    }

    // Flip and delete, then undo back.
    s.execute("sch.instance.flip", &json!({ "axis": "y" }))?;
    s.execute("sch.instance.delete", &Value::Null)?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(0)
    );
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(1)
    );
    Ok(())
}

#[test]
fn moves_and_resets_component_labels_with_d4_inverse_and_undo() -> Result<(), EngineError> {
    let mut s = session_with_resistor()?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [100.0, 100.0], "rot": 1, "flip": true }),
    )?;

    // Move label #0 by world (+20, -10) with flip=true, rot=90 CW:
    // unrotate (-90) of (20, -10) -> (-10, -20), unflip X -> (10, -20).
    let res = s.execute(
        "sch.instance.move_label",
        &json!({ "instance": 0, "label_index": 0, "dx": 20.0, "dy": -10.0, "snap": true }),
    )?;
    assert_eq!(res["offset"], json!([10.0, -20.0]));

    let sch = s
        .document
        .as_schematic()
        .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
    assert_eq!(
        sch.instances[0].label_offsets.get(&0).copied(),
        Some(Point::new(10.0, -20.0))
    );

    // Undo restores default position; redo restores moved offset; reset clears it.
    s.execute("edit.undo", &Value::Null)?;
    assert!(
        s.document
            .as_schematic()
            .is_some_and(|d| d.instances[0].label_offsets.is_empty())
    );
    s.execute("edit.redo", &Value::Null)?;
    let reset = s.execute("sch.instance.reset_labels", &json!({ "instance": 0 }))?;
    assert_eq!(reset["cleared"], json!(1));
    assert!(
        s.document
            .as_schematic()
            .is_some_and(|d| d.instances[0].label_offsets.is_empty())
    );
    Ok(())
}

#[test]
fn hides_and_restores_individual_component_labels_with_undo() -> Result<(), EngineError> {
    let mut s = session_with_resistor()?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [100.0, 100.0] }),
    )?;

    // Reject missing target indices and `all: true` with `visible: false`.
    assert!(
        s.execute(
            "sch.instance.set_label_visibility",
            &json!({ "instance": 0, "visible": false }),
        )
        .is_err()
    );
    assert!(
        s.execute(
            "sch.instance.set_label_visibility",
            &json!({ "instance": 0, "visible": false, "all": true }),
        )
        .is_err()
    );

    let hide = s.execute(
        "sch.instance.set_label_visibility",
        &json!({ "instance": 0, "label_indices": [1, 3], "visible": false }),
    )?;
    assert_eq!(hide["changed"], json!(2));
    assert_eq!(hide["hidden_labels"], json!([1, 3]));

    // Undo restores visibility; redo hides again.
    s.execute("edit.undo", &Value::Null)?;
    assert!(
        s.document
            .as_schematic()
            .is_some_and(|d| d.instances[0].hidden_labels.is_empty())
    );
    s.execute("edit.redo", &Value::Null)?;

    // Re-show one label, then restore all remaining hidden labels.
    let show_one = s.execute(
        "sch.instance.set_label_visibility",
        &json!({ "instance": 0, "label_index": 1, "visible": true }),
    )?;
    assert_eq!(show_one["hidden_labels"], json!([3]));
    let show_all = s.execute(
        "sch.instance.set_label_visibility",
        &json!({ "instance": 0, "all": true, "visible": true }),
    )?;
    assert_eq!(show_all["changed"], json!(1));
    assert_eq!(show_all["hidden_labels"], json!([]));
    Ok(())
}

/// Two labels nobody has named yet used to share the name `NET`, which shorted their nets.
#[test]
fn new_labels_and_ports_get_a_free_net_name_and_supplies_keep_theirs() -> Result<(), EngineError> {
    let mut s = Session::new();
    let mut place = |symbol: &str, x: f64, props: Value| -> Result<(), EngineError> {
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": symbol, "pos": [x, 0.0], "props": props }),
        )
        .map(|_| ())
    };
    place("devices/lab_pin.sym", 0.0, json!({}))?;
    place("devices/lab_pin.sym", 100.0, json!({}))?;
    place("devices/ipin.sym", 200.0, json!({}))?;
    place("devices/ipin.sym", 300.0, json!({}))?;
    place("devices/gnd.sym", 400.0, json!({}))?;
    place("devices/gnd.sym", 500.0, json!({}))?;
    // A name that was asked for is kept: that is how two labels join a net.
    place("devices/lab_pin.sym", 600.0, json!({ "lab": "NET" }))?;

    let labs: Vec<_> = s
        .document
        .as_schematic()
        .map(|sch| sch.instances.iter().map(|i| i.props.get("lab")).collect())
        .unwrap_or_default();
    let want = ["NET", "NET1", "IN", "IN1", "0", "0", "NET"].map(Some);
    assert_eq!(labs, want);
    Ok(())
}
