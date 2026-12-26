// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_core::{PinDirection, Rotation, Schematic, Symbol};

use super::*;

fn mk_instance(name: &str, symbol: &str, pos: Point, val: &str) -> Instance {
    let mut props = Properties::new();
    props.set("name", name);
    props.set("value", val);
    Instance {
        symbol: symbol.to_owned(),
        pos,
        rot: Rotation::Deg0,
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    }
}

#[test]
fn identical_documents_produce_empty_diff() {
    let mut sch = Schematic::default();
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(40.0, 0.0),
        props: Properties::default(),
    });
    sch.instances.push(mk_instance(
        "R1",
        "devices/res.sym",
        Point::new(60.0, 0.0),
        "1k",
    ));
    let doc = Document::Schematic(sch);
    let diff = compute_document_diff(&doc, &doc);
    assert!(diff.is_empty());
    assert_eq!(diff.summary(), "no changes");
}

#[test]
fn tracks_instance_modifications_despite_index_shifts_and_wire_label_edits() {
    let mut before = Schematic::default();
    before.instances.push(mk_instance(
        "R1",
        "devices/res.sym",
        Point::new(0.0, 0.0),
        "1k",
    ));
    before.instances.push(mk_instance(
        "R2",
        "devices/res.sym",
        Point::new(80.0, 0.0),
        "2k",
    ));
    before.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(40.0, 0.0),
        props: Properties::default(),
    });

    let mut after = Schematic::default();
    // R1 removed, R2 shifted to index 0, moved, rotated, and value edited; C1 added.
    let mut r2_after = mk_instance("R2", "devices/res.sym", Point::new(100.0, 20.0), "10k");
    r2_after.rot = Rotation::Deg90;
    after.instances.push(r2_after);
    after.instances.push(mk_instance(
        "C1",
        "devices/capa.sym",
        Point::new(140.0, 40.0),
        "1n",
    ));

    // Existing wire had `lab=VIN` attached; one new wire added.
    let mut w_labeled = Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(40.0, 0.0),
        props: Properties::default(),
    };
    w_labeled.props.set("lab", "VIN");
    after.wires.push(w_labeled);
    after.wires.push(Wire {
        a: Point::new(40.0, 0.0),
        b: Point::new(80.0, 0.0),
        props: Properties::default(),
    });
    after.props.set("author", "lunarschem");

    let diff = compute_document_diff(&Document::Schematic(before), &Document::Schematic(after));
    assert!(!diff.is_empty());
    assert_eq!(diff.removed_instances.len(), 1);
    assert_eq!(diff.removed_instances[0].name.as_deref(), Some("R1"));
    assert_eq!(diff.added_instances.len(), 1);
    assert_eq!(diff.added_instances[0].name.as_deref(), Some("C1"));
    assert_eq!(diff.modified_instances.len(), 1);
    let r2_mod = &diff.modified_instances[0];
    assert_eq!(r2_mod.name.as_deref(), Some("R2"));
    assert_eq!(
        r2_mod.moved,
        Some((Point::new(80.0, 0.0), Point::new(100.0, 20.0)))
    );
    assert_eq!(r2_mod.rotated, Some((0, 1)));
    assert_eq!(
        r2_mod.prop_changes,
        vec![PropChange {
            key: "value".to_owned(),
            before: Some("2k".to_owned()),
            after: Some("10k".to_owned()),
        }]
    );
    assert_eq!(diff.modified_wires.len(), 1);
    assert_eq!(diff.modified_wires[0].prop_changes.len(), 1);
    assert_eq!(diff.added_wires.len(), 1);
    assert_eq!(diff.doc_prop_changes.len(), 1);
    assert_eq!(
        diff.summary(),
        "+1 instance, -1 instance, ~1 instance, +1 wire, ~1 wire, ~1 doc property"
    );
}

#[test]
fn tracks_symbol_pin_diffs() {
    let mut before = Symbol::default();
    before
        .pins
        .push(Pin::new("IN", PinDirection::In, Point::new(-20.0, 0.0)));
    let mut after = Symbol::default();
    after
        .pins
        .push(Pin::new("IN", PinDirection::InOut, Point::new(-20.0, 10.0)));
    after
        .pins
        .push(Pin::new("OUT", PinDirection::Out, Point::new(20.0, 0.0)));

    let diff = compute_document_diff(&Document::Symbol(before), &Document::Symbol(after));
    assert_eq!(diff.added_pins.len(), 1);
    assert_eq!(diff.added_pins[0].name, "OUT");
    assert_eq!(diff.modified_pins.len(), 1);
    assert_eq!(
        diff.modified_pins[0].dir_changed,
        Some(("in".into(), "inout".into()))
    );
    assert_eq!(diff.summary(), "+1 pin, ~1 pin");
}
