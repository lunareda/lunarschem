// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_core::{
    MemoryLibrary, Pin, PinDirection, Properties, Rotation, Schematic, Symbol, Wire,
};
use lunarschem_render::{EmptyResolver, Scene2d};

use super::*;

#[test]
fn hit_test_selects_instances_and_wires() {
    let mut sch = Schematic::default();
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(100.0, 0.0),
        props: Properties::default(),
    });
    sch.instances.push(Instance {
        symbol: "res.sym".to_owned(),
        pos: Point::new(200.0, 50.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let doc = Document::Schematic(sch);
    assert_eq!(
        hit_test_document(&doc, &EmptyResolver, Point::new(202.0, 51.0), 8.0),
        HitTarget::Instance(0)
    );
    assert_eq!(
        hit_test_document(&doc, &EmptyResolver, Point::new(50.0, 3.0), 8.0),
        HitTarget::Wire(0)
    );
    assert_eq!(
        hit_test_document(&doc, &EmptyResolver, Point::new(500.0, 500.0), 8.0),
        HitTarget::None
    );
}

#[test]
fn hit_test_prioritizes_small_wire_near_component_pin() {
    let mut sch = Schematic::default();
    sch.wires.push(Wire {
        a: Point::new(120.0, -40.0),
        b: Point::new(120.0, -10.0),
        props: Properties::default(),
    });
    sch.instances.push(Instance {
        symbol: "capa.sym".to_owned(),
        pos: Point::new(120.0, 20.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let doc = Document::Schematic(sch);
    assert_eq!(
        hit_test_document(&doc, &EmptyResolver, Point::new(120.0, -25.0), 12.0),
        HitTarget::Wire(0)
    );
    assert_eq!(
        hit_test_document(&doc, &EmptyResolver, Point::new(120.0, 20.0), 12.0),
        HitTarget::Instance(0)
    );
}

/// A net label on a pin of a block lies over the block, which comes first in the sheet.
#[test]
fn hit_test_picks_the_smaller_of_two_parts_over_each_other() -> Result<(), String> {
    let mut lib = MemoryLibrary::new();
    for (name, size) in [("block.sym", 60.0), ("label.sym", 10.0)] {
        let mut sym = Symbol::default();
        sym.graphics.lines.push(lunarschem_core::Line {
            layer: lunarschem_core::LayerRole::SymbolBody,
            a: Point::new(-size, -size),
            b: Point::new(size, size),
            props: Properties::default(),
        });
        lib.insert_symbol(name, sym);
    }
    let mut sch = Schematic::default();
    for (symbol, x) in [("block.sym", 0.0), ("label.sym", 50.0)] {
        sch.instances.push(Instance {
            symbol: symbol.to_owned(),
            pos: Point::new(x, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
            label_offsets: Default::default(),
            hidden_labels: Default::default(),
        });
    }
    let doc = Document::Schematic(sch);
    let scene = IndexedScene::build(Scene2d::default(), &doc, &lib);
    for (x, expected) in [(50.0, 1), (0.0, 0)] {
        let at = Point::new(x, 0.0);
        assert_eq!(
            hit_test_document(&doc, &lib, at, 8.0),
            HitTarget::Instance(expected)
        );
        assert_eq!(
            hit_test_indexed(&scene, &doc, &lib, at, 8.0),
            HitTarget::Instance(expected)
        );
    }
    Ok(())
}

#[test]
fn wire_snap_prioritizes_pin_over_coarse_grid_and_projects_t_junctions() {
    let mut lib = MemoryLibrary::new();
    let mut sym = Symbol::default();
    sym.pins.push(Pin {
        name: "P".to_owned(),
        dir: PinDirection::InOut,
        pos: Point::new(30.0, 0.0),
        size: Point::new(5.0, 5.0),
        props: Properties::default(),
    });
    lib.insert_symbol("devices/res.sym", sym);

    let mut sch = Schematic::default();
    sch.instances.push(Instance {
        symbol: "devices/res.sym".to_owned(),
        pos: Point::new(40.0, -40.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(100.0, 0.0),
        props: Properties::default(),
    });
    let doc = Document::Schematic(sch);

    // Magnetic pin snap resolves (70, -40) even when grid spacing is a coarse 20.0.
    assert_eq!(
        resolve_wire_snap(&doc, &lib, Point::new(71.2, -38.9), 1.0, true, 20.0, None),
        (Point::new(70.0, -40.0), SnapKind::Pin)
    );

    // Wire body T-junction snap projects onto horizontal wire cleanly with grid snap on.
    assert_eq!(
        resolve_wire_snap(&doc, &lib, Point::new(37.0, 2.5), 1.0, true, 10.0, None),
        (Point::new(40.0, 0.0), SnapKind::WireBody)
    );

    // Orthogonal assist removes tiny 1px jitter when freehand routing.
    assert_eq!(
        resolve_wire_snap(
            &doc,
            &lib,
            Point::new(201.0, 80.0),
            1.0,
            false,
            10.0,
            Some(Point::new(200.0, -40.0)),
        ),
        (Point::new(200.0, 80.0), SnapKind::Free)
    );
}

fn make_snap_test_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.graphics.lines.push(lunarschem_core::Line {
        layer: lunarschem_core::LayerRole::SymbolBody,
        a: Point::new(0.0, -20.0),
        b: Point::new(0.0, 20.0),
        props: Properties::default(),
    });
    sym.graphics.rects.push(lunarschem_core::Rect {
        layer: lunarschem_core::LayerRole::SymbolBody,
        a: Point::new(-8.0, -12.0),
        b: Point::new(8.0, 12.0),
        props: Properties::default(),
    });
    sym.pins.push(Pin {
        name: "P".to_owned(),
        dir: PinDirection::InOut,
        pos: Point::new(0.0, -20.0),
        size: Point::new(5.0, 5.0),
        props: Properties::default(),
    });
    sym.pins.push(Pin {
        name: "M".to_owned(),
        dir: PinDirection::InOut,
        pos: Point::new(0.0, 20.0),
        size: Point::new(5.0, 5.0),
        props: Properties::default(),
    });
    sym
}

#[test]
fn indexed_hit_test_and_wire_snap_match_linear_reference_across_grid_and_200_instances() {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("devices/res.sym", make_snap_test_symbol());

    let mut sch = Schematic::default();
    // Instances (including rotated & flipped)
    sch.instances.push(Instance {
        symbol: "devices/res.sym".to_owned(),
        pos: Point::new(40.0, 40.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    sch.instances.push(Instance {
        symbol: "devices/res.sym".to_owned(),
        pos: Point::new(140.0, 40.0),
        rot: Rotation::Deg90,
        flip: true,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    // Wires forming a T-junction at (90, 20) and an abutting pin wire at (40, 20)
    sch.wires.push(Wire {
        a: Point::new(40.0, 0.0),
        b: Point::new(40.0, 20.0),
        props: Properties::default(),
    });
    sch.wires.push(Wire {
        a: Point::new(40.0, 0.0),
        b: Point::new(160.0, 0.0),
        props: Properties::default(),
    });
    sch.wires.push(Wire {
        a: Point::new(90.0, 0.0),
        b: Point::new(90.0, 60.0),
        props: Properties::default(),
    });

    // Graphics of every variant: Text, Line, Arc, Polygon, Rect
    sch.graphics.texts.push(lunarschem_core::Text {
        text: "NOTE".to_owned(),
        pos: Point::new(220.0, 20.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.3,
        yscale: 0.3,
        layer: lunarschem_core::LayerRole::Text,
        props: Properties::default(),
    });
    sch.graphics.lines.push(lunarschem_core::Line {
        layer: lunarschem_core::LayerRole::SymbolBody,
        a: Point::new(220.0, 80.0),
        b: Point::new(260.0, 80.0),
        props: Properties::default(),
    });
    sch.graphics.arcs.push(lunarschem_core::Arc {
        layer: lunarschem_core::LayerRole::SymbolBody,
        center: Point::new(240.0, 140.0),
        radius: 20.0,
        start_angle: 0.0,
        arc_angle: 180.0,
        props: Properties::default(),
    });
    sch.graphics.polygons.push(lunarschem_core::Polygon {
        layer: lunarschem_core::LayerRole::SymbolBody,
        points: vec![
            Point::new(300.0, 40.0),
            Point::new(330.0, 40.0),
            Point::new(315.0, 70.0),
        ],
        props: Properties::default(),
    });
    sch.graphics.rects.push(lunarschem_core::Rect {
        layer: lunarschem_core::LayerRole::SymbolBody,
        a: Point::new(300.0, 100.0),
        b: Point::new(340.0, 130.0),
        props: Properties::default(),
    });

    let doc = Document::Schematic(sch.clone());
    let scene = lunarschem_render::Scene2d::from_schematic_with_resolver(
        &sch,
        &lunarschem_render::LayerPalette::default(),
        &lunarschem_render::SceneOptions::default(),
        &lib,
        None,
        "",
    );
    let indexed = IndexedScene::build(scene, &doc, &lib);

    // Dense grid + targeted probes covering instances, pins, wires, T-junctions,
    // every graphic primitive, and empty space.
    let mut probe_points = vec![
        Point::new(40.0, 40.0),   // instance 0 center
        Point::new(40.0, 20.0),   // instance 0 pin P + wire 0 endpoint
        Point::new(40.0, 60.0),   // instance 0 pin M
        Point::new(140.0, 40.0),  // instance 1 center
        Point::new(40.0, 10.0),   // wire 0 body near pin
        Point::new(90.0, 0.0),    // T-junction
        Point::new(90.0, 30.0),   // vertical wire body
        Point::new(222.0, 22.0),  // text
        Point::new(240.0, 81.0),  // line
        Point::new(240.0, 120.0), // arc
        Point::new(315.0, 41.0),  // polygon edge
        Point::new(320.0, 115.0), // rect
        Point::new(500.0, 500.0), // empty space
    ];
    for gx in (0..=360).step_by(20) {
        for gy in (-10..=160).step_by(20) {
            probe_points.push(Point::new(f64::from(gx), f64::from(gy)));
        }
    }

    for pt in &probe_points {
        for tol in [6.0, 10.0, 14.0] {
            let expected_hit = hit_test_document(&doc, &lib, *pt, tol);
            let actual_hit = hit_test_indexed(&indexed, &doc, &lib, *pt, tol);
            assert_eq!(
                actual_hit, expected_hit,
                "hit_test mismatch at {pt:?} tol={tol}"
            );
        }
        for (snap_grid, active_start) in [(true, None), (false, Some(Point::new(90.0, -40.0)))] {
            let expected_snap =
                resolve_wire_snap(&doc, &lib, *pt, 1.0, snap_grid, 10.0, active_start);
            let actual_snap =
                resolve_wire_snap_indexed(&indexed, &doc, *pt, 1.0, snap_grid, 10.0, active_start);
            assert_eq!(
                actual_snap, expected_snap,
                "wire_snap mismatch at {pt:?} snap_grid={snap_grid}"
            );
        }
    }

    // 200-instance + 200-wire schematic parity check.
    let mut large_sch = Schematic::default();
    for i in 0..200usize {
        let x = (i % 20) as f64 * 80.0;
        let y = (i / 20) as f64 * 80.0;
        large_sch.instances.push(Instance {
            symbol: "devices/res.sym".to_owned(),
            pos: Point::new(x, y),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
            label_offsets: Default::default(),
            hidden_labels: Default::default(),
        });
        large_sch.wires.push(Wire {
            a: Point::new(x, y - 40.0),
            b: Point::new(x, y - 20.0),
            props: Properties::default(),
        });
    }
    let large_doc = Document::Schematic(large_sch.clone());
    let large_scene = lunarschem_render::Scene2d::from_schematic_with_resolver(
        &large_sch,
        &lunarschem_render::LayerPalette::default(),
        &lunarschem_render::SceneOptions::default(),
        &lib,
        None,
        "",
    );
    let large_indexed = IndexedScene::build(large_scene, &large_doc, &lib);

    for row in 0..10 {
        for col in 0..10 {
            let cx = f64::from(col * 160);
            let cy = f64::from(row * 80);
            for probe in [
                Point::new(cx, cy),
                Point::new(cx, cy - 20.0),
                Point::new(cx, cy - 30.0),
                Point::new(cx + 35.0, cy + 35.0),
            ] {
                assert_eq!(
                    hit_test_indexed(&large_indexed, &large_doc, &lib, probe, 10.0),
                    hit_test_document(&large_doc, &lib, probe, 10.0),
                    "200-instance hit_test mismatch at {probe:?}"
                );
                assert_eq!(
                    resolve_wire_snap_indexed(
                        &large_indexed,
                        &large_doc,
                        probe,
                        1.0,
                        true,
                        10.0,
                        None
                    ),
                    resolve_wire_snap(&large_doc, &lib, probe, 1.0, true, 10.0, None),
                    "200-instance wire_snap mismatch at {probe:?}"
                );
            }
        }
    }
}

/// With compact helper badges on (issue #15), a click picks the badge, and the room the full
/// corner block used to take is free canvas again.
#[test]
fn canvas_clicks_follow_compact_helper_badges() {
    use lunarschem_core::{DisplayResolver, LayerRole, Line, Text};
    let mut corner = Symbol::default();
    corner.props.set("type", "netlist_commands");
    corner.props.set("template", "name=CORNER corner=tt");
    for (a, b) in [
        ((10.0, 0.0), (100.0, 0.0)),
        ((10.0, 0.0), (10.0, 100.0)),
        ((20.0, 110.0), (110.0, 110.0)),
        ((110.0, 10.0), (110.0, 110.0)),
    ] {
        corner.graphics.lines.push(Line {
            layer: LayerRole::Custom(4),
            a: Point::new(a.0, a.1),
            b: Point::new(b.0, b.1),
            props: Properties::default(),
        });
    }
    corner.graphics.texts.push(Text {
        text: "Corner: @corner".to_owned(),
        pos: Point::new(5.0, -25.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.3,
        yscale: 0.3,
        layer: LayerRole::Text,
        props: Properties::default(),
    });
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("corner.sym", corner);
    let mut sch = Schematic::default();
    sch.instances.push(Instance {
        symbol: "corner.sym".to_owned(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let doc = Document::Schematic(sch.clone());
    let click = |compact: bool, pt: Point| {
        let resolver = DisplayResolver {
            inner: &lib,
            compact,
        };
        let scene = lunarschem_render::Scene2d::from_schematic_with_resolver(
            &sch,
            &lunarschem_render::LayerPalette::default(),
            &lunarschem_render::SceneOptions::default(),
            &resolver,
            None,
            "",
        );
        let indexed = IndexedScene::build(scene, &doc, &resolver);
        hit_test_canvas(&indexed, &doc, &resolver, pt, 6.0, &BTreeSet::new())
    };
    let old_body = Point::new(50.0, 50.0);
    let badge_text = Point::new(40.0, -20.0);
    assert_eq!(click(false, old_body), HitTarget::Instance(0));
    assert_eq!(click(true, old_body), HitTarget::None);
    assert_eq!(click(true, badge_text), HitTarget::Instance(0));
}

/// From the pin of a small capacitor to the wire one grid step above it, nothing could be drawn unless
/// the sheet was enlarged: the end always went back to the pin.
#[test]
fn a_wire_one_grid_step_long_can_end() {
    let mut lib = MemoryLibrary::new();
    let mut sym = Symbol::default();
    sym.pins.push(Pin {
        name: "P".to_owned(),
        dir: PinDirection::InOut,
        pos: Point::new(0.0, 0.0),
        size: Point::new(5.0, 5.0),
        props: Properties::default(),
    });
    lib.insert_symbol("devices/capa.sym", sym);
    let mut sch = Schematic::default();
    let pin = Point::new(50.0, 10.0);
    sch.instances.push(Instance {
        symbol: "devices/capa.sym".to_owned(),
        pos: pin,
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(100.0, 0.0),
        props: Properties::default(),
    });
    let scene = lunarschem_render::Scene2d::from_schematic_with_resolver(
        &sch,
        &lunarschem_render::LayerPalette::default(),
        &lunarschem_render::SceneOptions::default(),
        &lib,
        None,
        "",
    );
    let doc = Document::Schematic(sch);
    let indexed = IndexedScene::build(scene, &doc, &lib);
    let at = |y: f64, start| {
        let to = Point::new(50.0, y);
        let found = resolve_wire_snap_indexed(&indexed, &doc, to, 1.0, true, 10.0, start);
        assert_eq!(
            found,
            resolve_wire_snap(&doc, &lib, to, 1.0, true, 10.0, start)
        );
        found
    };
    assert_eq!(at(0.5, None), (pin, SnapKind::Pin));
    assert_eq!(at(8.0, Some(pin)), (pin, SnapKind::Pin));
    let on_wire = (Point::new(50.0, 0.0), SnapKind::WireBody);
    assert_eq!(at(0.5, Some(pin)), on_wire);
}
