// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_core::document` through the public API.

use lunarschem_core::document::{Document, Pin, PinDirection, Schematic, Symbol, Wire};
use lunarschem_core::geometry::Point;
use lunarschem_core::props::Properties;

#[test]
fn empty_schematic_has_no_wires() {
    assert!(Schematic::default().wires.is_empty());
}

#[test]
fn first_class_pin_computes_bounds_from_center_and_size() {
    let mut pin = Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0));
    pin.props.set("pinnumber", "1");

    assert_eq!(pin.name, "P");
    assert_eq!(pin.dir.as_str(), "inout");
    assert_eq!(
        pin.bounds(),
        (Point::new(-2.5, -32.5), Point::new(2.5, -27.5))
    );
}

#[test]
fn symbol_and_schematic_wrap_cleanly_in_document_enum() {
    let mut sym = Symbol::default();
    sym.pins
        .push(Pin::new("A", PinDirection::In, Point::new(-20.0, 0.0)));

    let doc = Document::Symbol(sym);
    assert!(doc.as_symbol().is_some());
    assert!(doc.as_schematic().is_none());
}

#[test]
fn mutable_document_accessors_mutate_matching_variant_only() {
    let mut sch_doc = Document::Schematic(Schematic::default());
    assert!(sch_doc.as_symbol_mut().is_none());
    if let Some(sch) = sch_doc.as_schematic_mut() {
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(20.0, 0.0),
            props: Properties::default(),
        });
    }
    assert_eq!(sch_doc.as_schematic().map(|s| s.wires.len()), Some(1));

    let mut sym_doc = Document::Symbol(Symbol::default());
    assert!(sym_doc.as_schematic_mut().is_none());
    if let Some(sym) = sym_doc.as_symbol_mut() {
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, 0.0)));
    }
    assert_eq!(sym_doc.as_symbol().map(|s| s.pins.len()), Some(1));
}

#[test]
fn wire_reads_lab_property() {
    let mut props = Properties::default();
    props.set("lab", "VDD");
    let w = Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(100.0, 0.0),
        props,
    };
    assert_eq!(w.label(), Some("VDD"));
}
