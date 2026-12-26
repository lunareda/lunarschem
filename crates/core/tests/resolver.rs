// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_core::resolver` through the public API.

use lunarschem_core::document::{Instance, Schematic, Symbol};
use lunarschem_core::geometry::{Point, Rotation};
use lunarschem_core::props::Properties;
use lunarschem_core::resolver::{
    MemoryLibrary, SymbolResolver, expand_generator_ref, instance_schematic_ref, is_generator_ref,
    parse_generator_ref, resolve_instance_symbol, resolve_subcircuit_sheet,
};

#[test]
fn resolves_symbols_across_exact_extension_swap_and_basename() {
    let mut lib = MemoryLibrary::new();
    let mut sym = Symbol::default();
    sym.props.set("type", "resistor");
    lib.insert_symbol("./devices\\res.sym", sym);

    assert_eq!(lib.symbol_count(), 1);
    assert_eq!(lib.symbol_names(), vec!["devices/res.sym"]);
    assert!(lib.resolve_symbol("devices/res.sym").is_some());
    assert!(lib.resolve_symbol("devices/res.lsym").is_some());
    assert!(lib.resolve_symbol("res.sym").is_some());
    assert!(lib.resolve_symbol("res").is_some());
    assert!(lib.resolve_symbol("missing.sym").is_none());
    // Names from FerroSchem designs find the new files, and the other way round.
    assert!(lib.resolve_symbol("devices/res.fsym").is_some());
    lib.insert_symbol("old/cell.fsym", Symbol::default());
    assert!(lib.resolve_symbol("old/cell.lsym").is_some());
    assert!(lib.resolve_symbol("cell").is_some());
}

#[test]
fn resolves_subcircuit_sheet_from_sibling_or_explicit_property() {
    let mut lib = MemoryLibrary::new();
    let mut q1_sch = Schematic::default();
    q1_sch.props.set("name", "Q1_sub");
    lib.insert_schematic("examples/Q1.sch", q1_sch);

    let mut custom_sch = Schematic::default();
    custom_sch.props.set("name", "custom_sub");
    lib.insert_schematic("alt/custom.lsch", custom_sch);

    let inst_sibling = Instance {
        symbol: "Q1.sym".to_owned(),
        pos: Point::default(),
        rot: Rotation::Deg0,
        flip: false,
        props: Properties::default(),
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };
    // The target is named by the key the sheet is stored under, which is where its
    // edits are saved.
    let resolved = resolve_subcircuit_sheet(&inst_sibling, &lib);
    assert_eq!(
        resolved.as_ref().map(|t| t.name.as_str()),
        Some("examples/Q1.sch")
    );
    assert_eq!(
        resolved.and_then(|t| t.schematic.props.get("name")),
        Some("Q1_sub")
    );

    // A native symbol's sheet is its `.lsch`, never a `.sch` of the same stem.
    lib.insert_schematic("buffer.lsch", Schematic::default());
    let inst_native = Instance {
        symbol: "buffer.lsym".to_owned(),
        ..inst_sibling.clone()
    };
    assert_eq!(
        resolve_subcircuit_sheet(&inst_native, &lib).map(|t| t.name),
        Some("buffer.lsch".to_owned())
    );

    let mut explicit_props = Properties::default();
    explicit_props.set("schematic", "custom.sch");
    let inst_explicit = Instance {
        symbol: "Q1.sym".to_owned(),
        pos: Point::default(),
        rot: Rotation::Deg0,
        flip: false,
        props: explicit_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };
    let resolved_explicit = resolve_subcircuit_sheet(&inst_explicit, &lib);
    assert_eq!(
        resolved_explicit.as_ref().map(|t| t.name.as_str()),
        Some("alt/custom.lsch")
    );
    assert_eq!(
        resolved_explicit.and_then(|t| t.schematic.props.get("name")),
        Some("custom_sub")
    );

    let mut derived = Properties::default();
    derived.set("schematic", "@symname_2.sch");
    assert_eq!(
        instance_schematic_ref("lib/Q1.sym", &derived).as_deref(),
        Some("Q1_2.sch")
    );
}

#[test]
fn parses_expands_and_resolves_generator_symbol_refs() {
    assert!(is_generator_ref("sky130_tests/tier.tcl(@lab\\)"));
    assert!(is_generator_ref("res.tcl(100)"));
    assert!(!is_generator_ref("devices/res.sym"));
    assert!(!is_generator_ref("bad ref(1)"));

    let mut props = Properties::default();
    props.set("lab", "VDD");
    assert_eq!(
        expand_generator_ref("sky130_tests/tier.tcl(@lab\\)", &props).as_deref(),
        Some("sky130_tests/tier.tcl(VDD)")
    );
    assert_eq!(
        parse_generator_ref("symbolgen.tcl(inv, 50)"),
        Some((
            "symbolgen.tcl".to_owned(),
            vec!["inv".to_owned(), "50".to_owned()]
        ))
    );

    let mut lib = MemoryLibrary::new();
    let mut sym = Symbol::default();
    sym.props.set("type", "label");
    lib.insert_symbol("sky130_tests/tier.tcl(VDD)", sym);

    let inst = Instance {
        symbol: "sky130_tests/tier.tcl(@lab\\)".to_owned(),
        pos: Point::default(),
        rot: Rotation::Deg0,
        flip: false,
        props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };
    let resolved = resolve_instance_symbol(&inst, &lib);
    assert_eq!(resolved.and_then(|s| s.props.get("type")), Some("label"));
}

/// A PDK corner selector as `sky130_fd_pr/corner.sym` draws it: a 100 x 110 body under one
/// line of text (issue #15).
fn corner_symbol() -> Symbol {
    use lunarschem_core::graphics::{LayerRole, Line, Text};
    let mut sym = Symbol::default();
    sym.props.set("type", "netlist_commands");
    sym.props
        .set("template", "name=CORNER only_toplevel=false corner=tt");
    sym.props.set(
        "format",
        "tcleval(.lib $::SKYWATER_MODELS/sky130.lib.spice @corner )",
    );
    for (a, b) in [
        ((10.0, 0.0), (100.0, 0.0)),
        ((10.0, 0.0), (10.0, 100.0)),
        ((20.0, 110.0), (110.0, 110.0)),
        ((110.0, 10.0), (110.0, 110.0)),
    ] {
        sym.graphics.lines.push(Line {
            layer: LayerRole::Custom(4),
            a: Point::new(a.0, a.1),
            b: Point::new(b.0, b.1),
            props: Properties::new(),
        });
    }
    sym.graphics.texts.push(Text {
        text: "Corner: @corner".to_owned(),
        pos: Point::new(5.0, -25.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.3,
        yscale: 0.3,
        layer: LayerRole::Text,
        props: Properties::new(),
    });
    sym
}

#[test]
fn helper_symbols_get_a_compact_badge_only_for_display() -> Result<(), Box<dyn std::error::Error>> {
    use lunarschem_core::DisplayResolver;
    let corner = corner_symbol();
    let mut code_shown = corner_symbol();
    code_shown.graphics.texts[0].text = "@value".to_owned();
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol("sky130_fd_pr/corner.sym", corner.clone());
    lib.insert_symbol("devices/code_shown.sym", code_shown.clone());

    // The real symbol is what netlists and files see, whatever the view.
    assert_eq!(lib.resolve_symbol("corner.sym"), Some(&corner));
    let full = DisplayResolver {
        inner: &lib,
        compact: false,
    };
    assert_eq!(full.resolve_symbol("corner.sym"), Some(&corner));

    // The badge keeps every property and text (labels are addressed by index) and draws one
    // small frame around the text instead of the body.
    let compact = DisplayResolver {
        inner: &lib,
        compact: true,
    };
    let badge = compact.resolve_symbol("corner.sym").ok_or("no badge")?;
    assert_eq!(badge.props, corner.props);
    assert_eq!(badge.graphics.texts, corner.graphics.texts);
    assert!(badge.graphics.lines.is_empty());
    let [frame] = badge.graphics.rects.as_slice() else {
        return Err("expected one frame".into());
    };
    let area = (frame.b.x - frame.a.x) * (frame.b.y - frame.a.y);
    assert!(
        area > 0.0 && area < 100.0 * 110.0 / 2.0,
        "frame area {area}"
    );
    assert!(
        frame.a.y < -25.0 && frame.b.y > -25.0,
        "frame holds the text"
    );

    // A block that shows its code keeps its drawing; removing a symbol drops its badge.
    assert_eq!(compact.resolve_symbol("code_shown.sym"), Some(&code_shown));
    lib.remove_symbol("sky130_fd_pr/corner.sym");
    lib.insert_symbol("sky130_fd_pr/corner.sym", code_shown.clone());
    let compact = DisplayResolver {
        inner: &lib,
        compact: true,
    };
    assert_eq!(compact.resolve_symbol("corner.sym"), Some(&code_shown));
    Ok(())
}
