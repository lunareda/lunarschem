// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_core::resolver` through the public API.

use ferroschem_core::document::{Instance, Schematic, Symbol};
use ferroschem_core::geometry::{Point, Rotation};
use ferroschem_core::props::Properties;
use ferroschem_core::resolver::{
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
    assert!(lib.resolve_symbol("devices/res.fsym").is_some());
    assert!(lib.resolve_symbol("res.sym").is_some());
    assert!(lib.resolve_symbol("res").is_some());
    assert!(lib.resolve_symbol("missing.sym").is_none());
}

#[test]
fn resolves_subcircuit_sheet_from_sibling_or_explicit_property() {
    let mut lib = MemoryLibrary::new();
    let mut q1_sch = Schematic::default();
    q1_sch.props.set("name", "Q1_sub");
    lib.insert_schematic("examples/Q1.sch", q1_sch);

    let mut custom_sch = Schematic::default();
    custom_sch.props.set("name", "custom_sub");
    lib.insert_schematic("alt/custom.fsch", custom_sch);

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
    let resolved = resolve_subcircuit_sheet(&inst_sibling, &lib);
    assert_eq!(resolved.as_ref().map(|t| t.name.as_str()), Some("Q1.sch"));
    assert_eq!(
        resolved.and_then(|t| t.schematic.props.get("name")),
        Some("Q1_sub")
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
