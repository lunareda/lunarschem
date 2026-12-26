// SPDX-License-Identifier: GPL-3.0-or-later
//! Placement help for callers that cannot see the drawing: automatic placement,
//! pin references as wire endpoints, pin geometry in `doc.instances`, and lenient
//! reading of `edit.batch` steps written by language models.

use lunarschem_engine::Session;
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

/// The nets on the two pins of each resistor, in netlist order.
fn resistor_nets(s: &mut Session) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let out = s.execute("netlist.spice", &json!({}))?;
    let text = out["spice"].as_str().ok_or("no netlist text")?;
    Ok(text
        .lines()
        .filter(|l| l.starts_with(['R', 'C']))
        .filter_map(|l| {
            let mut words = l.split_whitespace().skip(1);
            Some((words.next()?.to_owned(), words.next()?.to_owned()))
        })
        .collect())
}

#[test]
fn a_wire_between_two_pins_never_shorts_a_part_or_joins_another_net() -> TestResult {
    // R1 and C1 side by side: an L between opposite pins runs over a third pin.
    for (a, b) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
        let mut s = session_with_resistor()?;
        for (name, x) in [("R1", 0.0), ("C1", 90.0)] {
            s.execute(
                "sch.instance.place",
                &json!({ "symbol": "devices/res.sym", "pos": [x, 0.0], "name": name }),
            )?;
        }
        // An unrelated wire that ends right where the plain way round would turn.
        s.execute(
            "sch.wire.add",
            &json!({ "a": [40.0, 10.0], "b": [40.0, -10.0], "lab": "OTHER" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": format!("R1:{a}"), "b": format!("C1:{b}") }),
        )?;
        let nets = resistor_nets(&mut s)?;
        let [r1, c1] = nets.as_slice() else {
            return Err(format!("expected two parts, got {nets:?}").into());
        };
        assert_ne!(r1.0, r1.1, "R1 is shorted by R1:{a}-C1:{b}");
        assert_ne!(c1.0, c1.1, "C1 is shorted by R1:{a}-C1:{b}");
        let pick = |pins: &(String, String), n: i32| {
            if n == 1 {
                pins.0.clone()
            } else {
                pins.1.clone()
            }
        };
        assert_eq!(pick(r1, a), pick(c1, b), "R1:{a} and C1:{b} are joined");
        assert!(
            nets.iter().all(|(p, q)| p != "OTHER" && q != "OTHER"),
            "the wire joined an unrelated net: {nets:?}"
        );
    }
    Ok(())
}

#[test]
fn a_straight_wire_through_parts_puts_them_in_series() -> TestResult {
    let mut s = session_with_resistor()?;
    for (name, y) in [("R1", 0.0), ("R2", 100.0)] {
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [0.0, y], "name": name }),
        )?;
    }
    let add = json!({ "a": [0.0, -60.0], "b": [0.0, 160.0] });
    s.execute("sch.wire.add", &add)?;
    let nets = resistor_nets(&mut s)?;
    let [r1, r2] = nets.as_slice() else {
        return Err(format!("expected two parts, got {nets:?}").into());
    };
    assert_ne!(r1.0, r1.1);
    assert_ne!(r2.0, r2.1);
    assert_eq!(r1.1, r2.0, "the parts are joined end to end");
    assert_ne!(r1.0, r2.1);
    // A wire from one pin of a part straight to its other pin would only short it.
    assert!(
        s.execute(
            "sch.wire.add",
            &json!({ "a": [0.0, -30.0], "b": [0.0, 30.0] })
        )
        .is_err()
    );
    // The body and the source of a transistor sit side by side on its edge, and are
    // tied with a straight wire on almost every sheet.
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/nmos.sym", "pos": [200.0, 0.0], "name": "M1" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [220.0, 0.0], "b": [220.0, 30.0], "route": "manhattan_h" }),
    )?;
    Ok(())
}

#[test]
fn wires_stretched_by_a_drag_join_nothing_new_and_lose_nothing() -> TestResult {
    // R1 is wired to R2 below it, and by a long wire to R3 with R4 joined half way.
    let mut s = session_with_resistor()?;
    for (name, x, y) in [
        ("R1", 0.0, 0.0),
        ("R2", 0.0, 100.0),
        ("R3", 200.0, 0.0),
        ("R4", 100.0, 0.0),
    ] {
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [x, y], "name": name }),
        )?;
    }
    s.execute(
        "sch.wire.add",
        &json!({ "a": [0.0, 30.0], "b": [0.0, 70.0] }),
    )?;
    // One unsplit wire over R4's top pin, as an opened file may hold.
    s.execute(
        "sch.wire.add",
        &json!({ "a": [200.0, -30.0], "b": [0.0, -30.0], "split": false }),
    )?;
    let joined = |nets: &[(String, String)]| -> Vec<usize> {
        // Which pins share a net, written without net names, since those may change.
        let pins: Vec<&String> = nets.iter().flat_map(|(p, q)| [p, q]).collect();
        pins.iter()
            .map(|n| pins.iter().position(|m| m == n).unwrap_or_default())
            .collect()
    };
    let before = joined(&resistor_nets(&mut s)?);

    for mode in ["orthogonal", "straight"] {
        // Past R2, onto its column, over R4, and turned upside down beside R2.
        for (dx, dy, rot) in [
            (0.0, 200.0, 0),
            (0.0, 170.0, 0),
            (90.0, 70.0, 0),
            (150.0, 0.0, 0),
            (-40.0, 100.0, 2),
            (100.0, 100.0, 1),
        ] {
            s.execute("sel.set", &json!({ "instances": [0] }))?;
            s.execute(
                "edit.move",
                &json!({ "dx": dx, "dy": dy, "rot": rot, "snap": true, "rubberband": mode }),
            )?;
            let sch = s.document.as_schematic().ok_or("not a schematic")?;
            let wires: Vec<_> = sch.wires.iter().map(|w| (w.a, w.b)).collect();
            assert_eq!(
                joined(&resistor_nets(&mut s)?),
                before,
                "{mode} move by ({dx}, {dy}) turned {rot} changed the circuit: {wires:?}"
            );
            s.execute("edit.undo", &Value::Null)?;
        }
    }
    Ok(())
}

#[test]
fn a_second_part_cannot_take_a_name_in_use() -> TestResult {
    let mut s = session_with_resistor()?;
    let place = json!({ "symbol": "devices/res.sym", "name": "R2" });
    s.execute("sch.instance.place", &place)?;
    let err = s
        .execute("sch.instance.place", &place)
        .err()
        .ok_or("a second R2 was placed")?;
    assert!(err.to_string().contains("`R3`"), "{err}");
    assert_eq!(
        s.execute("doc.instances", &Value::Null)?
            .as_array()
            .map(Vec::len),
        Some(1)
    );

    let next = json!({ "symbol": "devices/res.sym", "name": "R2", "name_in_use": "next" });
    assert_eq!(s.execute("sch.instance.place", &next)?["name"], json!("R3"));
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
