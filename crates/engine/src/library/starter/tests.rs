// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_core::SymbolResolver;
use serde_json::json;

use super::*;
use crate::library::builtin_fundamentals;
use crate::{EngineError, Session};

#[test]
fn every_starter_part_has_a_symbol_in_the_catalog() -> Result<(), String> {
    let builtins = builtin_fundamentals();
    assert!(
        builtins.parse_errors.is_empty(),
        "{:?}",
        builtins.parse_errors
    );
    assert_eq!(builtins.starter_entries.len(), PARTS.len());
    assert_eq!(builtins.starter_info.symbol_count, PARTS.len());
    for entry in &builtins.starter_entries {
        let sym = builtins
            .memory
            .resolve_symbol(&entry.id)
            .ok_or_else(|| format!("`{}` must resolve", entry.id))?;
        // Each part carries its own model text, so it netlists with no files.
        let carries =
            sym.props.get("spice_sym_def").is_some() || sym.props.get("device_model").is_some();
        assert!(carries, "`{}` has no model text", entry.id);
        assert_eq!(entry.library, STARTER_LIBRARY_NAME);
    }
    let by_kind = |id: &str| {
        builtins
            .starter_entries
            .iter()
            .find(|e| e.id == starter_symbol_id(id))
            .and_then(|e| e.pin_count)
    };
    assert_eq!(by_kind("GEN_OPAMP_741"), Some(5));
    assert_eq!(by_kind("GEN_REG_ADJ"), Some(3));
    assert_eq!(by_kind("GEN_1N4148"), Some(2));
    // Board MOSFETs have no body pin.
    assert_eq!(by_kind("GEN_2N7002"), Some(3));
    assert_eq!(by_kind("GEN_PMOS_50V"), Some(3));
    Ok(())
}

#[test]
fn starter_parts_are_found_by_class_and_netlist_with_their_model() -> Result<(), EngineError> {
    let mut s = Session::new();
    let found = s.execute("lib.search", &json!({ "query": "1n4148" }))?;
    assert!(
        found.to_string().contains("starter/GEN_1N4148.sym"),
        "{found}"
    );
    let libs = s.execute("lib.list", &json!({}))?;
    assert!(libs.to_string().contains("\"starter\""), "{libs}");

    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "starter/GEN_OPAMP_741.sym", "pos": [0.0, 0.0], "name": "X1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "starter/GEN_1N4148.sym", "pos": [200.0, 0.0], "name": "D1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "starter/GEN_2N7002.sym", "pos": [400.0, 0.0], "name": "M1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "starter/GEN_PMOS_50V.sym", "pos": [600.0, 0.0], "name": "M2" }),
    )?;
    let deck = s.execute("netlist.spice", &json!({ "top_name": "t" }))?;
    let text = deck["spice"].as_str().unwrap_or("");
    assert!(
        text.contains(".subckt GEN_OPAMP_741 INP INN VCC VEE OUT"),
        "{text}"
    );
    assert!(text.contains(".model GEN_1N4148 D("), "{text}");
    assert!(text.contains(".model GEN_2N7002 VDMOS("), "{text}");
    assert!(text.contains(".model GEN_PMOS_50V VDMOS("), "{text}");
    assert!(
        text.contains("X1 net1 net2 net3 net4 net5 GEN_OPAMP_741"),
        "{text}"
    );
    Ok(())
}
