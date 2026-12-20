// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_render::bbox` through the public API.

use ferroschem_core::{
    Arc, Document, Instance, LayerRole, Line, Pin, PinDirection, Point, Polygon, Properties, Rect,
    Rotation, Schematic, Symbol, Text, Wire, transform_symbol_point,
};
use ferroschem_render::bbox::{BoundingBox, HasBounds, symbol_body_bounds};

fn approx_eq(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn bounding_box_normalizes_corners_and_rejects_non_finite() -> Result<(), &'static str> {
    let bbox = BoundingBox::from_points(Point::new(30.0, -10.0), Point::new(-20.0, 40.0));
    assert_eq!(
        bbox,
        Some(BoundingBox {
            min: Point::new(-20.0, -10.0),
            max: Point::new(30.0, 40.0),
        })
    );
    let b = bbox.ok_or("expected finite bbox")?;
    assert!(approx_eq(b.width(), 50.0));
    assert!(approx_eq(b.height(), 50.0));
    assert_eq!(b.center(), Point::new(5.0, 15.0));

    assert!(BoundingBox::from_point(Point::new(f64::NAN, 0.0)).is_none());
    assert!(
        BoundingBox::from_points(Point::new(0.0, 0.0), Point::new(f64::INFINITY, 1.0)).is_none()
    );
    Ok(())
}

#[test]
fn bounding_box_union_pad_contains_and_intersects_behave_cleanly() -> Result<(), &'static str> {
    let a = BoundingBox::from_points(Point::new(0.0, 0.0), Point::new(10.0, 10.0));
    let b = BoundingBox::from_points(Point::new(20.0, -5.0), Point::new(30.0, 5.0));
    let union = BoundingBox::union_opt(a, b);
    assert_eq!(
        union,
        BoundingBox::from_points(Point::new(0.0, -5.0), Point::new(30.0, 10.0))
    );
    assert_eq!(BoundingBox::union_opt(a, None), a);
    assert_eq!(BoundingBox::union_opt(None, None), None);

    let ba = a.ok_or("expected box a")?;
    let bb = b.ok_or("expected box b")?;
    assert!(!ba.intersects(&bb));
    assert!(ba.pad(10.0).intersects(&bb));
    assert!(ba.contains(Point::new(10.0, 10.0)));
    assert!(!ba.contains(Point::new(10.1, 5.0)));
    assert_eq!(ba.pad(-5.0), ba);
    Ok(())
}

#[test]
fn arc_bounds_covers_full_circles_partial_sweeps_and_negative_sweeps() -> Result<(), &'static str> {
    let full = Arc {
        layer: LayerRole::SymbolBody,
        center: Point::new(10.0, 20.0),
        radius: 15.0,
        start_angle: 0.0,
        arc_angle: 360.0,
        props: Properties::default(),
    };
    assert_eq!(
        full.bounds(),
        BoundingBox::from_points(Point::new(-5.0, 5.0), Point::new(25.0, 35.0))
    );

    // 45° to 135° passes through 90° (top extreme cy - r = -10.0 in +y-down coordinates).
    let top_cap = Arc {
        layer: LayerRole::SymbolBody,
        center: Point::new(0.0, 0.0),
        radius: 10.0,
        start_angle: 45.0,
        arc_angle: 90.0,
        props: Properties::default(),
    };
    let tb = top_cap.bounds().ok_or("expected finite arc bounds")?;
    let s45 = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
    assert!(approx_eq(tb.min.x, -s45));
    assert!(approx_eq(tb.max.x, s45));
    assert!(approx_eq(tb.min.y, -10.0));
    assert!(approx_eq(tb.max.y, -s45));

    // Negative sweep spanning 270° (bottom extreme cy + r = 10.0 in +y-down coordinates).
    let neg_sweep = Arc {
        layer: LayerRole::SymbolBody,
        center: Point::new(0.0, 0.0),
        radius: 10.0,
        start_angle: 315.0,
        arc_angle: -90.0,
        props: Properties::default(),
    };
    let nb = neg_sweep.bounds().ok_or("expected finite arc bounds")?;
    assert!(approx_eq(nb.min.x, -s45));
    assert!(approx_eq(nb.max.x, s45));
    assert!(approx_eq(nb.min.y, s45));
    assert!(approx_eq(nb.max.y, 10.0));
    Ok(())
}

#[test]
fn polygon_rect_and_unresolved_instance_compute_expected_bounds() {
    let poly = Polygon {
        layer: LayerRole::SymbolBody,
        points: vec![
            Point::new(-10.0, 5.0),
            Point::new(15.0, -20.0),
            Point::new(0.0, 30.0),
        ],
        props: Properties::default(),
    };
    assert_eq!(
        poly.bounds(),
        BoundingBox::from_points(Point::new(-10.0, -20.0), Point::new(15.0, 30.0))
    );
    assert_eq!(
        Polygon {
            layer: LayerRole::SymbolBody,
            points: Vec::new(),
            props: Properties::default(),
        }
        .bounds(),
        None
    );

    let rect = Rect {
        layer: LayerRole::SymbolBody,
        a: Point::new(40.0, 10.0),
        b: Point::new(-5.0, -15.0),
        props: Properties::default(),
    };
    assert_eq!(
        rect.bounds(),
        BoundingBox::from_points(Point::new(-5.0, -15.0), Point::new(40.0, 10.0))
    );

    let unresolved_inst = Instance {
        symbol: "devices/res.sym".to_owned(),
        pos: Point::new(80.0, -40.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };
    assert_eq!(
        unresolved_inst.bounds(),
        BoundingBox::from_point(Point::new(80.0, -40.0))
    );
}

#[test]
fn transform_symbol_point_matches_xschem_rotation_and_flip_conventions() {
    let local = Point::new(10.0, 20.0);
    let origin = Point::new(100.0, 200.0);

    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg0, false),
        Point::new(110.0, 220.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg90, false),
        Point::new(80.0, 210.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg180, false),
        Point::new(90.0, 180.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg270, false),
        Point::new(120.0, 190.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg0, true),
        Point::new(90.0, 220.0)
    );
    assert_eq!(
        transform_symbol_point(local, origin, Rotation::Deg90, true),
        Point::new(80.0, 190.0)
    );
}

#[test]
fn symbol_instance_schematic_and_document_compute_expected_bounds() {
    assert_eq!(Schematic::default().bounds(), None);
    assert_eq!(Symbol::default().bounds(), None);

    let mut sym = Symbol::default();
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
    sym.pins
        .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
    sym.graphics.lines.push(Line {
        layer: LayerRole::SymbolBody,
        a: Point::new(-5.0, -15.0),
        b: Point::new(5.0, 15.0),
        props: Properties::default(),
    });
    sym.graphics.texts.push(Text {
        text: "@name".to_owned(),
        pos: Point::new(25.0, -10.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });

    // Body bounds omit text templates when pins/shapes exist (pins extend ±2.5 horizontally,
    // lines extend ±5.0 horizontally and pins reach -32.5..=32.5 vertically).
    assert_eq!(
        symbol_body_bounds(&sym),
        BoundingBox::from_points(Point::new(-5.0, -32.5), Point::new(5.0, 32.5))
    );
    // Full Symbol::bounds includes text anchor at x=25.0.
    assert_eq!(
        sym.bounds(),
        BoundingBox::from_points(Point::new(-5.0, -32.5), Point::new(25.0, 32.5))
    );

    let mut sch = Schematic::default();
    sch.wires.push(Wire {
        a: Point::new(100.0, 0.0),
        b: Point::new(200.0, 0.0),
        props: Properties::default(),
    });
    sch.instances.push(Instance {
        symbol: "res.sym".to_owned(),
        pos: Point::new(150.0, 100.0),
        rot: Rotation::Deg90,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: Some(sym),
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    // Rotated 90°: local y (-32.5..=32.5) maps to -ry -> x = 150 + (-32.5..=32.5) = 117.5..=182.5,
    // local x (-5..=5) maps to y = 100 + (-5..=5) = 95..=105. Combined with wire (100..=200, 0):
    let doc = Document::Schematic(sch);
    assert_eq!(
        doc.bounds(),
        BoundingBox::from_points(Point::new(100.0, 0.0), Point::new(200.0, 105.0))
    );

    // Text-only symbol falls back to text anchor positions in `symbol_body_bounds`.
    let mut text_only = Symbol::default();
    text_only.graphics.texts.push(Text {
        text: "NOTE".to_owned(),
        pos: Point::new(12.0, -8.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });
    assert_eq!(
        symbol_body_bounds(&text_only),
        BoundingBox::from_point(Point::new(12.0, -8.0))
    );

    // Flipped + 270°-rotated instance transform on an asymmetric symbol box.
    let mut asym = Symbol::default();
    asym.graphics.rects.push(Rect {
        layer: LayerRole::SymbolBody,
        a: Point::new(0.0, 0.0),
        b: Point::new(10.0, 20.0),
        props: Properties::default(),
    });
    let inst_flipped = Instance {
        symbol: "asym.sym".to_owned(),
        pos: Point::new(100.0, 50.0),
        rot: Rotation::Deg270,
        flip: true,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: Some(asym),
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };
    // flip: x in [0,10] -> [-10,0], y in [0,20]; rot 270: (y, -fx) -> x_local in [0,20], y_local in [0,10].
    assert_eq!(
        inst_flipped.bounds(),
        BoundingBox::from_points(Point::new(100.0, 50.0), Point::new(120.0, 60.0))
    );
}
