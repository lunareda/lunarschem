// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_render::scene` through the public API.

use lunarschem_core::{
    Arc, Document, EvalContext, InlineEvaluator, Instance, LayerRole, Line, Pin, PinDirection,
    Point, Polygon, Properties, Rotation, Schematic, Symbol, Text, Wire,
};
use lunarschem_render::palette::{Color, LayerPalette};
use lunarschem_render::scene::{
    DrawItem, Scene2d, SceneOptions, parse_dash, parse_fill_color, resolved_schematic_bounds,
    text_is_hidden, transform_arc_start_angle,
};

#[test]
fn parses_dash_fill_and_hidden_text_rules() {
    let mut props = Properties::default();
    props.set("dash", "3");
    props.set("fill", "true");
    props.set("hide", "instance");

    assert_eq!(parse_dash(&props), Some(3.0));
    let base = Color::rgb(10, 20, 30);
    assert_eq!(parse_fill_color(&props, base), Some(base.with_alpha(96)));
    assert!(!text_is_hidden(&props, false));
    assert!(text_is_hidden(&props, true));

    props.set("fill", "full");
    props.set("hide", "true");
    assert_eq!(parse_fill_color(&props, base), Some(base));
    assert!(text_is_hidden(&props, false));
}

#[test]
fn builds_scene_from_symbol_and_filters_hidden_text() {
    let mut sym = Symbol::default();
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
    sym.graphics.lines.push(Line {
        layer: LayerRole::SymbolBody,
        a: Point::new(0.0, -20.0),
        b: Point::new(0.0, 20.0),
        props: Properties::default(),
    });
    sym.graphics.arcs.push(Arc {
        layer: LayerRole::SymbolBody,
        center: Point::new(0.0, 0.0),
        radius: 15.0,
        start_angle: 270.0,
        arc_angle: 360.0,
        props: Properties::default(),
    });
    let mut hidden_props = Properties::default();
    hidden_props.set("hide", "true");
    sym.graphics.texts.push(Text {
        text: "HIDDEN".to_owned(),
        pos: Point::new(5.0, 5.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: hidden_props,
    });

    let palette = LayerPalette::default();
    let scene = Scene2d::from_symbol(&sym, &palette, &SceneOptions::default());
    assert_eq!(scene.items.len(), 3); // 1 line + 1 arc + 1 pin marker (hidden text filtered)

    let scene_with_hidden = Scene2d::from_symbol(
        &sym,
        &palette,
        &SceneOptions {
            show_hidden_text: true,
            show_pins: false,
            ..SceneOptions::default()
        },
    );
    assert_eq!(scene_with_hidden.items.len(), 3); // 1 line + 1 arc + 1 text (pins filtered)
}

#[test]
fn builds_scene_from_schematic_with_embedded_symbol_and_placeholder() {
    let mut embedded = Symbol::default();
    let mut poly_props = Properties::default();
    poly_props.set("fill", "true");
    embedded.graphics.polygons.push(Polygon {
        layer: LayerRole::SymbolBody,
        points: vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(0.0, 10.0),
            Point::new(0.0, 0.0),
        ],
        props: poly_props,
    });
    let mut inst_hidden_props = Properties::default();
    inst_hidden_props.set("hide", "instance");
    embedded.graphics.texts.push(Text {
        text: "@#0:net_name".to_owned(),
        pos: Point::new(5.0, -5.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.15,
        yscale: 0.15,
        layer: LayerRole::NetAnnotation,
        props: inst_hidden_props,
    });

    let mut sch = Schematic::default();
    sch.wires.push(Wire {
        a: Point::new(0.0, 0.0),
        b: Point::new(100.0, 0.0),
        props: Properties::default(),
    });
    sch.instances.push(Instance {
        symbol: "embedded.sym".to_owned(),
        pos: Point::new(50.0, 20.0),
        rot: Rotation::Deg90,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: Some(embedded),
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut ext_props = Properties::default();
    ext_props.set("name", "R1");
    sch.instances.push(Instance {
        symbol: "devices/res.sym".to_owned(),
        pos: Point::new(200.0, 100.0),
        rot: Rotation::Deg0,
        flip: false,
        props: ext_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let palette = LayerPalette::default();
    let scene = Scene2d::from_document(
        &Document::Schematic(sch),
        &palette,
        &SceneOptions::default(),
    );
    assert!(scene.bounds.is_some());
    assert!(scene.items.iter().any(|i| matches!(
        i,
        DrawItem::Polygon {
            closed: true,
            fill: Some(_),
            ..
        }
    )));
    assert!(scene.items.iter().any(|i| matches!(
        i,
        DrawItem::InstancePlaceholder {
            label: Some(l),
            ..
        } if l == "R1"
    )));
}

#[test]
fn transform_arc_start_angle_matches_rotation_and_flip() {
    assert!((transform_arc_start_angle(0.0, 90.0, Rotation::Deg90, false) - 270.0).abs() < 1e-9);
    assert!((transform_arc_start_angle(0.0, 90.0, Rotation::Deg0, true) - 90.0).abs() < 1e-9);
}

#[test]
fn resolves_external_symbols_expands_templates_and_propagates_bounds() {
    use lunarschem_render::resolver::MemoryLibrary;

    let mut sym = Symbol::default();
    sym.props.set("template", "name=R1 value=1k");
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
    sym.graphics.lines.push(Line {
        layer: LayerRole::SymbolBody,
        a: Point::new(0.0, -30.0),
        b: Point::new(0.0, 30.0),
        props: Properties::default(),
    });
    sym.graphics.texts.push(Text {
        text: "@name=@value".to_owned(),
        pos: Point::new(10.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });
    sym.graphics.texts.push(Text {
        text: "@name".to_owned(),
        pos: Point::new(10.0, 20.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });

    let mut lab_sym = Symbol::default();
    lab_sym.props.set("type", "label");
    lab_sym.graphics.texts.push(Text {
        text: "@lab".to_owned(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });

    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("devices/res.sym", sym);
    lib.insert_symbol("devices/lab_pin.sym", lab_sym);

    let mut sch = Schematic::default();
    let mut r_props = Properties::default();
    r_props.set("name", "R42");
    sch.instances.push(Instance {
        symbol: "res.sym".to_owned(),
        pos: Point::new(200.0, 100.0),
        rot: Rotation::Deg90,
        flip: false,
        props: r_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });
    let mut l_props = Properties::default();
    l_props.set("lab", "OUT");
    sch.instances.push(Instance {
        symbol: "lab_pin.sym".to_owned(),
        pos: Point::new(300.0, 100.0),
        rot: Rotation::Deg0,
        flip: false,
        props: l_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let palette = LayerPalette::default();
    let scene = Scene2d::from_schematic_with_resolver(
        &sch,
        &palette,
        &SceneOptions::default(),
        &lib,
        Some("top.sch"),
        "",
    );

    assert!(scene.items.iter().any(|i| matches!(
        i,
        DrawItem::Text { content, .. } if content == "R42=1k"
    )));
    assert!(scene.items.iter().any(|i| matches!(
        i,
        DrawItem::Text {
            content,
            layer: LayerRole::Wire,
            ..
        } if content == "OUT"
    )));
    let bounds = resolved_schematic_bounds(&sch, &lib);
    assert!(bounds.is_some_and(|b| b.min.x <= 170.0 && b.max.x >= 300.0));

    // Issue #12: parameter labels off keeps the name and the net label; xschem's
    // `hide_texts=true` hides every text of that one component.
    let texts = |sch: &Schematic, opts: &SceneOptions| -> Vec<String> {
        Scene2d::from_schematic_with_resolver(sch, &palette, opts, &lib, Some("top.sch"), "")
            .items
            .into_iter()
            .filter_map(|i| match i {
                DrawItem::Text { content, .. } => Some(content),
                _ => None,
            })
            .collect()
    };
    let no_params = SceneOptions {
        show_param_labels: false,
        ..SceneOptions::default()
    };
    assert_eq!(texts(&sch, &no_params), ["R42", "OUT"]);
    if let Some(r) = sch.instances.first_mut() {
        r.props.set("hide_texts", "true");
    }
    assert_eq!(texts(&sch, &SceneOptions::default()), ["OUT"]);
}

struct MockRenderEval;

impl InlineEvaluator for MockRenderEval {
    fn needs_eval(&self, input: &str) -> bool {
        input.contains("tcleval(")
    }

    fn eval_inline(&mut self, input: &str, _ctx: &EvalContext<'_>) -> Result<String, String> {
        if input.contains("BAD") {
            return Err("missing simulation".into());
        }
        Ok(input.replace("tcleval(1k)", "1.0k"))
    }
}

#[test]
fn scene_evaluates_inline_text_and_falls_back_gracefully_on_error() {
    let mut sym = Symbol::default();
    sym.props.set("template", "name=R1 value=1k");
    sym.graphics.texts.push(lunarschem_core::Text {
        text: "@name=tcleval(@value)".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });

    let mut sch = Schematic::default();
    sch.graphics.texts.push(lunarschem_core::Text {
        text: "tcleval(BAD)".into(),
        pos: Point::new(10.0, 10.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });

    let mut lib = lunarschem_render::resolver::MemoryLibrary::new();
    lib.insert_symbol("res.sym", sym);
    sch.instances.push(Instance {
        symbol: "res.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    });

    let palette = LayerPalette::default();
    let mut eval = MockRenderEval;
    let scene = Scene2d::from_schematic_with_evaluator(
        &sch,
        &palette,
        &SceneOptions::default(),
        &lib,
        Some("top.sch"),
        "",
        Some(&mut eval),
    );

    assert!(scene.items.iter().any(|i| matches!(
        i,
        DrawItem::Text { content, .. } if content == "R1=1.0k"
    )));
    // Error in standalone text falls back to raw text rather than blanking.
    assert!(scene.items.iter().any(|i| matches!(
        i,
        DrawItem::Text { content, .. } if content == "tcleval(BAD)"
    )));
}

#[test]
fn instance_label_offsets_transform_under_rotation_and_flip() {
    let mut sym = Symbol::default();
    sym.graphics.texts.push(lunarschem_core::Text {
        text: "@name".into(),
        pos: Point::new(10.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });
    let mut lib = lunarschem_render::resolver::MemoryLibrary::new();
    lib.insert_symbol("res.sym", sym.clone());

    let mut sch = Schematic::default();
    let mut offsets = std::collections::BTreeMap::new();
    offsets.insert(0, Point::new(20.0, 5.0));
    sch.instances.push(Instance {
        symbol: "res.sym".into(),
        pos: Point::new(100.0, 200.0),
        rot: Rotation::Deg90,
        flip: true,
        props: {
            let mut p = Properties::new();
            p.set("name", "R1");
            p
        },
        raw_text: None,
        embedded_symbol: None,
        label_offsets: offsets,
        hidden_labels: Default::default(),
    });

    let scene = Scene2d::from_schematic_with_resolver(
        &sch,
        &LayerPalette::default(),
        &SceneOptions::default(),
        &lib,
        None,
        "",
    );
    // local = (10+20, 0+5) = (30, 5); flip -> (-30, 5); rot 90 CW -> (-5, -30); + (100, 200) = (95, 170)
    assert!(scene.items.iter().any(|item| matches!(
        item,
        DrawItem::Text { content, pos, .. }
            if content == "R1" && (pos.x - 95.0).abs() < 1e-6 && (pos.y - 170.0).abs() < 1e-6
    )));
    let boxes = lunarschem_render::instance_label_boxes(&sch.instances[0], &sym, None, "", 1.0);
    assert_eq!(boxes.len(), 1);
    assert!((boxes[0].anchor.x - 95.0).abs() < 1e-6);
    assert!((boxes[0].anchor.y - 170.0).abs() < 1e-6);

    // Larger canvas text (a view setting) draws the label twice as big at the same anchor,
    // and its hit box grows with it, so a click lands where the text is drawn.
    let font_of = |opts: &SceneOptions| {
        Scene2d::from_schematic_with_resolver(&sch, &LayerPalette::default(), opts, &lib, None, "")
            .items
            .iter()
            .find_map(|item| match item {
                DrawItem::Text {
                    content, font_size, ..
                } if content == "R1" => Some(*font_size),
                _ => None,
            })
    };
    let double = SceneOptions {
        text_scale_percent: 200,
        ..SceneOptions::default()
    };
    let base = font_of(&SceneOptions::default()).unwrap_or_default();
    let big = font_of(&double).unwrap_or_default();
    assert!(base > 0.0, "label not drawn");
    assert!((big - 2.0 * base).abs() < 1e-9);
    let big_boxes = lunarschem_render::instance_label_boxes(&sch.instances[0], &sym, None, "", 2.0);
    assert_eq!(big_boxes[0].anchor, boxes[0].anchor);
    let width = |b: &lunarschem_render::InstanceLabelBox| b.bounds.max.x - b.bounds.min.x;
    let height = |b: &lunarschem_render::InstanceLabelBox| b.bounds.max.y - b.bounds.min.y;
    assert!(width(&big_boxes[0]) > width(&boxes[0]) * 1.9);
    assert!(height(&big_boxes[0]) > height(&boxes[0]) * 1.9);

    // `hcenter` and `vcenter` put the middle of the text on its anchor, turned or not.
    for name in ["hcenter", "vcenter"] {
        sym.graphics.texts[0].props.set(name, "true");
    }
    let centred = lunarschem_render::instance_label_boxes(&sch.instances[0], &sym, None, "", 1.0);
    let b = &centred[0].bounds;
    assert!((f64::midpoint(b.min.x, b.max.x) - 95.0).abs() < 1e-6);
    assert!((f64::midpoint(b.min.y, b.max.y) - 170.0).abs() < 1e-6);
}

#[test]
fn hidden_labels_hide_only_selected_symbol_texts_and_keep_metadata() {
    let mut sym = Symbol::default();
    for (text, y) in [("@name", 0.0), ("@value", 12.0), ("id=@id", 24.0)] {
        sym.graphics.texts.push(lunarschem_core::Text {
            text: text.into(),
            pos: Point::new(10.0, y),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });
    }
    let mut lib = lunarschem_render::resolver::MemoryLibrary::new();
    lib.insert_symbol("fet.sym", sym.clone());

    let mut hidden_labels = std::collections::BTreeSet::new();
    hidden_labels.insert(2);
    let mut props = Properties::new();
    props.set("name", "M1");
    props.set("value", "10u/0.5u");
    props.set("id", "1.2m");

    let mut sch = Schematic::default();
    sch.instances.push(Instance {
        symbol: "fet.sym".into(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels,
    });

    let scene = Scene2d::from_schematic_with_resolver(
        &sch,
        &LayerPalette::default(),
        &SceneOptions::default(),
        &lib,
        None,
        "",
    );
    let drawn: Vec<&str> = scene
        .items
        .iter()
        .filter_map(|i| match i {
            DrawItem::Text { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, vec!["M1", "10u/0.5u"]);

    // Hidden label is excluded from hit boxes, but still returned by `instance_label_info`.
    let boxes = lunarschem_render::instance_label_boxes(&sch.instances[0], &sym, None, "", 1.0);
    assert_eq!(boxes.len(), 2);
    let info = lunarschem_render::instance_label_info(&sch.instances[0], &sym, None, "");
    assert_eq!(info.len(), 3);
    assert!(info[2].hidden);
    assert!(info[2].is_param);
    assert!(!info[0].is_param);

    // `show_hidden_text` still reveals it for inspection.
    let revealed = Scene2d::from_schematic_with_resolver(
        &sch,
        &LayerPalette::default(),
        &SceneOptions {
            show_hidden_text: true,
            ..SceneOptions::default()
        },
        &lib,
        None,
        "",
    );
    assert!(revealed.items.iter().any(|i| matches!(
        i,
        DrawItem::Text { content, .. } if content == "id=1.2m"
    )));
}
