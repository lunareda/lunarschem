// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_render::spatial` through the public API.

use ferroschem_core::{
    Arc as CoreArc, Document, Instance, LayerRole, Line, Pin, PinDirection, Point, Polygon,
    Properties, Rect, Rotation, Schematic, Symbol, Text, Wire,
};
use ferroschem_render::bbox::BoundingBox;
use ferroschem_render::palette::LayerPalette;
use ferroschem_render::resolver::MemoryLibrary;
use ferroschem_render::scene::{Scene2d, SceneOptions};
use ferroschem_render::spatial::{Bvh2d, IndexedScene};

fn make_test_resistor_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.graphics.lines.push(Line {
        layer: LayerRole::SymbolBody,
        a: Point::new(0.0, -20.0),
        b: Point::new(0.0, 20.0),
        props: Properties::default(),
    });
    sym.graphics.rects.push(Rect {
        layer: LayerRole::SymbolBody,
        a: Point::new(-6.0, -12.0),
        b: Point::new(6.0, 12.0),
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

fn make_instance(symbol: &str, x: f64, y: f64, name: &str) -> Instance {
    let mut props = Properties::default();
    props.set("name", name);
    props.set("value", "1k");
    Instance {
        symbol: symbol.to_owned(),
        pos: Point::new(x, y),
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
fn bvh_empty_and_degenerate_coincident_boxes_query_safely() -> Result<(), &'static str> {
    let empty = Bvh2d::<usize>::build(Vec::new());
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert!(empty.bounds().is_none());

    let probe = BoundingBox::from_points(Point::new(-10.0, -10.0), Point::new(10.0, 10.0))
        .ok_or("valid probe box")?;
    let mut empty_hits = Vec::new();
    empty.query_box(probe, |_, &idx| empty_hits.push(idx));
    assert!(empty_hits.is_empty());

    let coincident = BoundingBox::from_points(Point::new(10.0, -20.0), Point::new(20.0, -10.0))
        .ok_or("valid coincident box")?;
    let entries: Vec<(BoundingBox, usize)> = (0..120).map(|i| (coincident, i)).collect();
    let bvh = Bvh2d::build(entries);
    assert!(!bvh.is_empty());
    assert_eq!(bvh.len(), 120);
    assert_eq!(bvh.bounds(), Some(coincident));

    let hit_query = BoundingBox::from_points(Point::new(15.0, -15.0), Point::new(25.0, -5.0))
        .ok_or("valid hit query")?;
    let mut hits = Vec::new();
    bvh.query_box(hit_query, |_, &idx| hits.push(idx));
    hits.sort_unstable();
    assert_eq!(hits, (0..120).collect::<Vec<_>>());

    let miss_query = BoundingBox::from_points(Point::new(100.0, 100.0), Point::new(120.0, 120.0))
        .ok_or("valid miss query")?;
    let mut misses = Vec::new();
    bvh.query_box(miss_query, |_, &idx| misses.push(idx));
    assert!(misses.is_empty());
    Ok(())
}

#[test]
fn bvh_query_box_matches_linear_scan_and_preserves_scene_draw_order() -> Result<(), &'static str> {
    let mut entries = Vec::with_capacity(240);
    for i in 0..240usize {
        let cx = ((i * 37) % 193) as f64 * 10.0 - 900.0;
        let cy = ((i * 73) % 151) as f64 * 10.0 - 700.0;
        let half_w = if i % 11 == 0 {
            0.0
        } else {
            ((i % 7) + 1) as f64 * 8.0
        };
        let half_h = if i % 13 == 0 {
            0.0
        } else {
            ((i % 5) + 1) as f64 * 6.0
        };
        let bbox = BoundingBox::from_points(
            Point::new(cx - half_w, cy - half_h),
            Point::new(cx + half_w, cy + half_h),
        )
        .ok_or("valid generated box")?;
        entries.push((bbox, i));
    }

    let bvh = Bvh2d::build(entries.clone());
    assert_eq!(bvh.len(), entries.len());

    let queries = [
        BoundingBox::from_points(Point::new(-500.0, -400.0), Point::new(100.0, 150.0))
            .ok_or("q0")?,
        BoundingBox::from_points(Point::new(-950.0, -750.0), Point::new(-850.0, -600.0))
            .ok_or("q1")?,
        BoundingBox::from_points(Point::new(0.0, -700.0), Point::new(20.0, 700.0)).ok_or("q2")?,
        BoundingBox::from_points(Point::new(5000.0, 5000.0), Point::new(5100.0, 5100.0))
            .ok_or("q3")?,
        BoundingBox::from_point(Point::new(0.0, 0.0)).ok_or("q4")?,
    ];

    for q in queries {
        let mut got = Vec::new();
        bvh.query_box(q, |_, &idx| got.push(idx));
        got.sort_unstable();

        let expected: Vec<usize> = entries
            .iter()
            .filter_map(|(b, idx)| b.intersects(&q).then_some(*idx))
            .collect();
        assert_eq!(got, expected);
    }

    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("res.sym", make_test_resistor_symbol());

    let mut sch = Schematic::default();
    for idx in 0..16usize {
        let x = (idx % 4) as f64 * 120.0;
        let y = (idx / 4) as f64 * 120.0;
        sch.instances
            .push(make_instance("res.sym", x, y, &format!("R{idx}")));
        sch.wires.push(Wire {
            a: Point::new(x, y - 40.0),
            b: Point::new(x, y - 20.0),
            props: Properties::default(),
        });
    }
    sch.graphics.lines.push(Line {
        layer: LayerRole::Wire,
        a: Point::new(-20.0, -20.0),
        b: Point::new(40.0, 40.0),
        props: Properties::default(),
    });
    sch.graphics.arcs.push(CoreArc {
        layer: LayerRole::SymbolBody,
        center: Point::new(120.0, 120.0),
        radius: 15.0,
        start_angle: 0.0,
        arc_angle: 180.0,
        props: Properties::default(),
    });
    sch.graphics.polygons.push(Polygon {
        layer: LayerRole::SymbolBody,
        points: vec![
            Point::new(300.0, 300.0),
            Point::new(340.0, 300.0),
            Point::new(320.0, 330.0),
        ],
        props: Properties::default(),
    });
    sch.graphics.texts.push(Text {
        text: "TOP".to_owned(),
        pos: Point::new(10.0, -60.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.3,
        yscale: 0.3,
        layer: LayerRole::Text,
        props: Properties::default(),
    });

    let doc = Document::Schematic(sch.clone());
    let scene = Scene2d::from_schematic_with_resolver(
        &sch,
        &LayerPalette::default(),
        &SceneOptions::default(),
        &lib,
        None,
        "",
    );
    let indexed = IndexedScene::build(scene, &doc, &lib);

    let vp = BoundingBox::from_points(Point::new(-30.0, -70.0), Point::new(160.0, 160.0))
        .ok_or("valid viewport")?;
    let mut visible = Vec::new();
    indexed.query_visible_items(vp, &mut visible);

    assert!(!visible.is_empty());
    assert!(visible.windows(2).all(|w| w[0] < w[1]));

    let brute_force: Vec<usize> = indexed
        .item_bounds
        .iter()
        .enumerate()
        .filter_map(|(idx, b)| b.filter(|bb| bb.intersects(&vp)).map(|_| idx))
        .collect();
    assert_eq!(visible, brute_force);
    Ok(())
}

#[test]
fn compute_wire_junctions_handles_t_cross_interior_and_non_touching_crossing()
-> Result<(), &'static str> {
    let mk_wire = |ax: f64, ay: f64, bx: f64, by: f64| Wire {
        a: Point::new(ax, ay),
        b: Point::new(bx, by),
        props: Properties::default(),
    };

    // 1. 3-way T-junction meeting at (0, 0).
    let mut sch_t3 = Schematic::default();
    sch_t3.wires.push(mk_wire(-40.0, 0.0, 0.0, 0.0));
    sch_t3.wires.push(mk_wire(0.0, 0.0, 40.0, 0.0));
    sch_t3.wires.push(mk_wire(0.0, 0.0, 0.0, 40.0));
    let indexed_t3 = IndexedScene::build(
        Scene2d::default(),
        &Document::Schematic(sch_t3),
        &ferroschem_render::resolver::EmptyResolver,
    );
    assert_eq!(indexed_t3.wire_junctions, vec![Point::new(0.0, 0.0)]);

    // 2. 4-way cross meeting at (50, 50).
    let mut sch_x4 = Schematic::default();
    sch_x4.wires.push(mk_wire(10.0, 50.0, 50.0, 50.0));
    sch_x4.wires.push(mk_wire(50.0, 50.0, 90.0, 50.0));
    sch_x4.wires.push(mk_wire(50.0, 10.0, 50.0, 50.0));
    sch_x4.wires.push(mk_wire(50.0, 50.0, 50.0, 90.0));
    let indexed_x4 = IndexedScene::build(
        Scene2d::default(),
        &Document::Schematic(sch_x4),
        &ferroschem_render::resolver::EmptyResolver,
    );
    assert_eq!(indexed_x4.wire_junctions, vec![Point::new(50.0, 50.0)]);

    // 3. Interior T-junction on a continuous wire segment.
    let mut sch_interior = Schematic::default();
    sch_interior.wires.push(mk_wire(0.0, 100.0, 100.0, 100.0));
    sch_interior.wires.push(mk_wire(40.0, 100.0, 40.0, 140.0));
    let indexed_interior = IndexedScene::build(
        Scene2d::default(),
        &Document::Schematic(sch_interior),
        &ferroschem_render::resolver::EmptyResolver,
    );
    assert_eq!(
        indexed_interior.wire_junctions,
        vec![Point::new(40.0, 100.0)]
    );

    // 4. Non-touching X-crossing must NOT produce a junction.
    let mut sch_cross = Schematic::default();
    sch_cross.wires.push(mk_wire(-50.0, 200.0, 50.0, 200.0));
    sch_cross.wires.push(mk_wire(0.0, 150.0, 0.0, 250.0));
    let indexed_cross = IndexedScene::build(
        Scene2d::default(),
        &Document::Schematic(sch_cross),
        &ferroschem_render::resolver::EmptyResolver,
    );
    assert!(indexed_cross.wire_junctions.is_empty());

    // 5. query_visible_junctions filters to viewport.
    let mut sch_multi = Schematic::default();
    sch_multi.wires.push(mk_wire(-40.0, 0.0, 0.0, 0.0));
    sch_multi.wires.push(mk_wire(0.0, 0.0, 40.0, 0.0));
    sch_multi.wires.push(mk_wire(0.0, 0.0, 0.0, 40.0));
    sch_multi.wires.push(mk_wire(500.0, 500.0, 600.0, 500.0));
    sch_multi.wires.push(mk_wire(540.0, 500.0, 540.0, 560.0));
    let indexed_multi = IndexedScene::build(
        Scene2d::default(),
        &Document::Schematic(sch_multi),
        &ferroschem_render::resolver::EmptyResolver,
    );
    assert_eq!(indexed_multi.wire_junctions.len(), 2);

    let vp = BoundingBox::from_points(Point::new(-50.0, -50.0), Point::new(50.0, 50.0))
        .ok_or("valid vp")?;
    let mut visible_j = Vec::new();
    indexed_multi.query_visible_junctions(vp, &mut visible_j);
    assert_eq!(visible_j, vec![Point::new(0.0, 0.0)]);
    Ok(())
}

#[test]
fn large_1500_instance_1500_wire_schematic_achieves_over_90_percent_culling()
-> Result<(), &'static str> {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("res.sym", make_test_resistor_symbol());

    let mut sch = Schematic::default();
    sch.instances.reserve(1500);
    sch.wires.reserve(1500);

    const COLS: usize = 50;
    const ROWS: usize = 30;
    const PITCH_X: f64 = 120.0;
    const PITCH_Y: f64 = 100.0;

    let mut wire_count = 0usize;
    for row in 0..ROWS {
        for col in 0..COLS {
            let x = col as f64 * PITCH_X;
            let y = row as f64 * PITCH_Y;
            let idx = row * COLS + col;
            sch.instances
                .push(make_instance("res.sym", x, y, &format!("R{idx}")));
            if wire_count < 1500 {
                sch.wires.push(Wire {
                    a: Point::new(x, y - 40.0),
                    b: Point::new(x, y - 20.0),
                    props: Properties::default(),
                });
                wire_count += 1;
            }
        }
    }
    assert_eq!(sch.instances.len(), 1500);
    assert_eq!(sch.wires.len(), 1500);

    let doc = Document::Schematic(sch.clone());
    let scene = Scene2d::from_schematic_with_resolver(
        &sch,
        &LayerPalette::default(),
        &SceneOptions::default(),
        &lib,
        None,
        "",
    );
    let indexed = IndexedScene::build(scene, &doc, &lib);

    let total = indexed.scene.items.len();
    assert!(total > 1500, "expected >1500 scene items, got {total}");

    // Zoomed-in corner quadrant covering roughly 2x2 cells out of 50x30.
    let corner_vp = BoundingBox::from_points(Point::new(-40.0, -60.0), Point::new(180.0, 140.0))
        .ok_or("valid corner viewport")?;
    let mut visible = Vec::new();
    indexed.query_visible_items(corner_vp, &mut visible);

    assert!(!visible.is_empty());
    let culled = total.saturating_sub(visible.len());
    let cull_ratio = culled as f64 / total as f64;
    assert!(
        cull_ratio > 0.90,
        "expected >90% culling ratio, got {:.2}% (visible={}, total={})",
        cull_ratio * 100.0,
        visible.len(),
        total
    );
    Ok(())
}
