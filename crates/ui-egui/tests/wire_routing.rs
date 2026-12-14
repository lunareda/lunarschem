// SPDX-License-Identifier: GPL-3.0-or-later
//! A drawn wire keeps off the parts in its way.

use ferroschem_core::Point;
use ferroschem_ui_egui::{FerroSchemUi, WireElbowMode};
use serde_json::json;

/// The ends of every wire in the shown schematic.
fn wires(app: &FerroSchemUi) -> Vec<(Point, Point)> {
    app.session
        .document
        .as_schematic()
        .map(|s| s.wires.iter().map(|w| (w.a, w.b)).collect())
        .unwrap_or_default()
}

fn on(p: Point, (a, b): (Point, Point)) -> bool {
    let between = |v: f64, x: f64, y: f64| v >= x.min(y) - 1e-6 && v <= x.max(y) + 1e-6;
    let straight = (a.x - b.x).abs() < 1e-6 || (a.y - b.y).abs() < 1e-6;
    let in_line = if (a.y - b.y).abs() < 1e-6 {
        (p.y - a.y).abs() < 1e-6
    } else {
        (p.x - a.x).abs() < 1e-6
    };
    straight && in_line && between(p.x, a.x, b.x) && between(p.y, a.y, b.y)
}

#[test]
fn a_wire_from_a_vertical_resistor_goes_round_it_not_over_its_other_pin() -> Result<(), String> {
    let mut app = FerroSchemUi::new();
    app.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "res.sym", "pos": [0.0, 0.0] }),
        )
        .map_err(|e| e.to_string())?;
    let (top, bottom) = (Point::new(0.0, -30.0), Point::new(0.0, 30.0));

    // Below and to the side: the vertical-first corner would run down through
    // the resistor and short it. The other corner is clear.
    app.commit_wire(top, Point::new(40.0, 60.0), WireElbowMode::VerticalFirst);
    // Straight below: both corners cross it, so the wire goes round.
    app.commit_wire(top, Point::new(0.0, 90.0), WireElbowMode::VerticalFirst);

    let wires = wires(&app);
    assert!(!wires.is_empty());
    for wire in &wires {
        assert!(
            !on(bottom, *wire),
            "a wire runs over the other pin: {wire:?}"
        );
        assert!(
            !(wire.0.x.abs() < 1e-6 && wire.1.x.abs() < 1e-6 && wire.0.y.min(wire.1.y) < 0.0),
            "a wire runs through the resistor: {wire:?}"
        );
    }
    for end in [Point::new(40.0, 60.0), Point::new(0.0, 90.0)] {
        assert!(wires.iter().any(|w| on(end, *w)), "no wire reaches {end:?}");
    }
    Ok(())
}

#[test]
fn a_straight_wire_drawn_through_a_resistor_puts_it_in_series() -> Result<(), String> {
    let mut app = FerroSchemUi::new();
    app.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "res.sym", "pos": [0.0, 0.0] }),
        )
        .map_err(|e| e.to_string())?;
    let (above, below) = (Point::new(0.0, -80.0), Point::new(0.0, 80.0));
    let before = wires(&app);
    app.commit_wire(above, below, WireElbowMode::HorizontalFirst);
    assert_eq!(
        wires(&app).split_off(before.len()),
        [
            (above, Point::new(0.0, -30.0)),
            (Point::new(0.0, 30.0), below)
        ]
    );
    // Both pieces are one drawn wire, so one undo takes them back.
    app.session
        .execute("edit.undo", &json!({}))
        .map_err(|e| e.to_string())?;
    assert_eq!(wires(&app), before);
    Ok(())
}
