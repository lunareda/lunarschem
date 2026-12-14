// SPDX-License-Identifier: GPL-3.0-or-later
//! Placement help for callers that cannot see the drawing: automatic placement,
//! pin references as wire endpoints, pin geometry in `doc.instances`, and lenient
//! reading of `edit.batch` steps written by language models.

use ferroschem_engine::Session;
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn session_with_resistor() -> Result<Session, Box<dyn std::error::Error>> {
    let mut s = Session::new();
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nL 4 -7.5 -22.5 7.5 22.5 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;
    Ok(s)
}

fn bounds(entry: &Value) -> Option<[f64; 4]> {
    let b = entry.get("bounds")?.as_array()?;
    Some([
        b.first()?.as_f64()?,
        b.get(1)?.as_f64()?,
        b.get(2)?.as_f64()?,
        b.get(3)?.as_f64()?,
    ])
}

fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn pin(entry: &Value, name: &str) -> Option<(f64, f64)> {
    entry.get("pins")?.as_array()?.iter().find_map(|p| {
        (p.get("name")?.as_str()? == name)
            .then(|| Some((p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)))?
    })
}

#[test]
fn automatic_placement_never_overlaps_existing_parts() -> TestResult {
    let mut s = session_with_resistor()?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [0.0, 0.0], "name": "R1" }),
    )?;
    // Without `pos` the part goes into free space; with `near` it goes beside R1.
    let c1 = s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "name": "C1", "near": "R1" }),
    )?;
    let r3 = s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": "auto" }),
    )?;
    assert_ne!(c1["pos"], json!([0.0, 0.0]));
    assert_ne!(r3["pos"], c1["pos"]);

    let list = s.execute("doc.instances", &Value::Null)?;
    let entries = list.as_array().ok_or("doc.instances is not a list")?;
    assert_eq!(entries.len(), 3);
    let boxes: Vec<[f64; 4]> = entries.iter().filter_map(bounds).collect();
    assert_eq!(boxes.len(), 3, "every instance reports its bounds");
    for (i, a) in boxes.iter().enumerate() {
        for b in boxes.iter().skip(i + 1) {
            assert!(!overlaps(*a, *b), "{a:?} overlaps {b:?}");
        }
    }
    // C1 sits beside R1 (to its right), not somewhere far away.
    let c1_x = c1["pos"][0].as_f64().ok_or("no x")?;
    assert!(c1_x > 0.0 && c1_x <= 100.0, "C1 at x={c1_x}");
    Ok(())
}

#[test]
fn wires_can_end_exactly_on_pins_by_reference() -> TestResult {
    let mut s = session_with_resistor()?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [0.0, 0.0], "name": "R1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [60.0, 40.0], "rot": 1, "name": "C1" }),
    )?;
    let list = s.execute("doc.instances", &Value::Null)?;
    let entries = list.as_array().ok_or("doc.instances is not a list")?;
    let r1_m = entries
        .first()
        .and_then(|e| pin(e, "M"))
        .ok_or("R1:M missing")?;
    let c1_p = entries
        .get(1)
        .and_then(|e| pin(e, "P"))
        .ok_or("C1:P missing")?;
    assert_eq!(r1_m, (0.0, 30.0));

    // Pin names, pin numbers and the `{ "pin": ... }` form all work.
    s.execute(
        "sch.wire.add",
        &json!({ "a": "R1:M", "b": { "pin": "c1:1" } }),
    )?;
    let sch = s.document.as_schematic().ok_or("not a schematic")?;
    let ends: Vec<(f64, f64)> = sch
        .wires
        .iter()
        .flat_map(|w| [(w.a.x, w.a.y), (w.b.x, w.b.y)])
        .collect();
    assert!(ends.contains(&r1_m), "a wire ends on R1:M");
    assert!(ends.contains(&c1_p), "a wire ends on C1:P");
    // Pin-to-pin wires take right angles by default.
    assert!(
        sch.wires
            .iter()
            .all(|w| (w.a.x - w.b.x).abs() < 1e-9 || (w.a.y - w.b.y).abs() < 1e-9)
    );

    let err = s
        .execute("sch.wire.add", &json!({ "a": "R1:X", "b": "C1:1" }))
        .err()
        .ok_or("unknown pin should fail")?;
    let text = err.to_string();
    assert!(text.contains("its pins are P, M"), "{text}");
    Ok(())
}

#[test]
fn batch_steps_accept_the_shapes_models_send() -> TestResult {
    let mut s = session_with_resistor()?;
    s.execute(
        "edit.batch",
        &json!({
            "source": "user",
            "commands": [
                // Tool-name spelling with string arguments.
                { "name": "sch_instance_place", "arguments": "{\"symbol\": \"devices/res.sym\", \"pos\": [0, 0], \"name\": \"R1\"}" },
                // `command` + `args`.
                { "command": "sch.instance.place", "args": { "symbol": "devices/res.sym", "name": "R2", "near": "R1" } },
                // Parameters written next to the id.
                { "id": "sch.wire.add", "a": "R1:P", "b": "R2:P" }
            ]
        }),
    )?;
    let list = s.execute("doc.instances", &Value::Null)?;
    assert_eq!(list.as_array().map(Vec::len), Some(2));
    assert!(s.execute("sch.wire.count", &Value::Null)?.as_u64() >= Some(1));
    // The whole batch is one undo step.
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(s.execute("doc.instances", &Value::Null)?, json!([]));

    let err = s
        .execute("edit.batch", &json!({ "commands": [{ "params": {} }] }))
        .err()
        .ok_or("missing id should fail")?;
    assert!(
        err.to_string().contains("\"id\": \"sch.instance.place\""),
        "{err}"
    );
    let err = s
        .execute(
            "edit.batch",
            &json!({ "commands": [{ "id": "sch.teleport" }] }),
        )
        .err()
        .ok_or("unknown command should fail")?;
    assert!(
        err.to_string().contains("unknown command `sch.teleport`"),
        "{err}"
    );
    Ok(())
}
