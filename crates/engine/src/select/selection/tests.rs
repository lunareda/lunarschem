// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_core::{Instance, Properties, Rotation, Schematic, Symbol, Wire};

use super::*;

fn sample_session() -> Result<Session, EngineError> {
    let mut s = Session::new();
    let sch_text = "v {xschem version=3.4.8}\n\
        N 0 0 100 0 {lab=A}\n\
        N 0 100 100 0 {lab=DIAG}\n\
        C {res.sym} 40 40 0 0 {name=R1}\n\
        C {res.sym} 200 40 0 0 {name=R2}\n";
    s.execute("doc.load", &json!({ "text": sch_text }))?;
    Ok(s)
}

#[test]
fn selection_modes_set_all_and_clear_work_cleanly() -> Result<(), EngineError> {
    let mut s = sample_session()?;

    let res = s.execute("sel.set", &json!({ "wires": [0], "instances": [1] }))?;
    assert_eq!(res["wires"], json!([0]));
    assert_eq!(res["instances"], json!([1]));
    assert_eq!(res["count"], json!(2));

    let toggled = s.execute(
        "sel.set",
        &json!({ "wires": [0, 1], "instances": [0], "mode": "toggle" }),
    )?;
    assert_eq!(toggled["wires"], json!([1]));
    assert_eq!(toggled["instances"], json!([0, 1]));

    let removed = s.execute("sel.set", &json!({ "instances": [1], "mode": "remove" }))?;
    assert_eq!(removed["instances"], json!([0]));

    let all = s.execute("sel.all", &Value::Null)?;
    assert_eq!(all["wires"], json!([0, 1]));
    assert_eq!(all["instances"], json!([0, 1]));

    let cleared = s.execute("sel.clear", &Value::Null)?;
    assert_eq!(cleared["count"], json!(0));
    assert_eq!(s.execute("sel.get", &Value::Null)?["count"], json!(0));
    Ok(())
}

#[test]
fn sel_box_distinguishes_crossing_vs_enclosed_and_clips_diagonals() -> Result<(), EngineError> {
    let mut s = sample_session()?;

    // Wire 1 runs diagonally from (0, 100) to (100, 0). A small box at (0,0)-(20,20)
    // shares its bounding box with the diagonal, so exact slab clipping must NOT hit wire 1,
    // while wire 0 ((0,0)-(100,0)) passes right along its top edge.
    let corner_crossing = s.execute(
        "sel.box",
        &json!({ "min": [0.0, 0.0], "max": [20.0, 20.0], "crossing": true }),
    )?;
    assert_eq!(corner_crossing["wires"], json!([0]));
    assert_eq!(corner_crossing["instances"], json!([]));

    // Non-crossing (enclosed) mode requires the whole wire/instance inside the box.
    let enclosed_small = s.execute(
        "sel.box",
        &json!({ "min": [0.0, 0.0], "max": [75.0, 75.0], "crossing": false }),
    )?;
    assert_eq!(enclosed_small["wires"], json!([]));
    assert_eq!(enclosed_small["instances"], json!([0]));

    // Full box encloses wire 0 & 1 and instance 0, leaving instance 1 at x=200 out.
    let enclosed_wide = s.execute(
        "sel.box",
        &json!({ "min": [-10.0, -10.0], "max": [110.0, 110.0], "crossing": false }),
    )?;
    assert_eq!(enclosed_wide["wires"], json!([0, 1]));
    assert_eq!(enclosed_wide["instances"], json!([0]));
    Ok(())
}

#[test]
fn rejects_invalid_selection_indices_modes_and_coords() -> Result<(), EngineError> {
    let mut s = sample_session()?;
    assert!(matches!(
        s.execute("sel.set", &json!({ "wires": [99] })),
        Err(EngineError::InvalidParams(_))
    ));
    assert!(matches!(
        s.execute("sel.set", &json!({ "pins": [0] })),
        Err(EngineError::InvalidParams(_))
    ));
    assert!(matches!(
        s.execute("sel.set", &json!({ "mode": "bogus" })),
        Err(EngineError::InvalidParams(_))
    ));
    assert!(matches!(
        s.execute("sel.box", &json!({ "min": [0.0, 0.0], "max": "bad" })),
        Err(EngineError::InvalidParams(_))
    ));

    // Sanitize prunes stale indices when document shrinks or switches kind.
    let mut sel = SelectionSet {
        wires: [0, 5].into_iter().collect(),
        instances: [0, 3].into_iter().collect(),
        pins: [0].into_iter().collect(),
        lines: [0, 4].into_iter().collect(),
        ..SelectionSet::default()
    };
    let mut sch = Schematic::default();
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(20.0, 0.0),
        props: Properties::default(),
    });
    sch.instances.push(Instance {
        symbol: "res.sym".to_owned(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    sel.sanitize(&Document::Schematic(sch));
    assert_eq!(sel.wires, [0].into_iter().collect());
    assert_eq!(sel.instances, [0].into_iter().collect());
    assert!(sel.pins.is_empty());

    sel.sanitize(&Document::Symbol(Symbol::default()));
    assert!(sel.is_empty());
    Ok(())
}
