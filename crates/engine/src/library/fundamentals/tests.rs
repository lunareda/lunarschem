// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_core::SymbolResolver;
use lunarschem_format::xschem;
use lunarschem_render::HasBounds;

use super::*;

#[test]
fn parses_all_builtin_fundamentals_with_bounds_and_xschem_roundtrip() -> Result<(), String> {
    let builtins = builtin_fundamentals();
    assert!(
        builtins.parse_errors.is_empty(),
        "builtin parse errors: {:?}",
        builtins.parse_errors
    );
    assert_eq!(builtins.entries.len(), 55);
    assert_eq!(
        builtins.memory.symbol_count(),
        55 + super::super::xschem_parts::count() + builtins.starter_entries.len()
    );

    for entry in &builtins.entries {
        let sym = builtins
            .memory
            .resolve_symbol(&entry.id)
            .ok_or_else(|| format!("registered symbol `{}` must resolve", entry.id))?;
        assert!(
            sym.bounds().is_some(),
            "symbol `{}` should have non-empty bounds",
            entry.id
        );
        let xschem_text = xschem::write_symbol(sym);
        let reparsed = xschem::parse_symbol(&xschem_text)
            .map_err(|e| format!("failed xschem round-trip for {}: {e}", entry.id))?;
        assert_eq!(reparsed.pins.len(), sym.pins.len());
    }
    Ok(())
}
