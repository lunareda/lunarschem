// SPDX-License-Identifier: GPL-3.0-or-later
//! Format- and filesystem-agnostic symbol and subcircuit schematic resolution
//! ([`SymbolResolver`], [`MemoryLibrary`], and [`resolve_subcircuit_sheet`]).

use std::collections::BTreeMap;

use crate::document::{Instance, Schematic, Symbol};

/// Trait decoupling `L1` crates (`ferroschem-render`, `ferroschem-netlist`) from disk/network
/// I/O so both native CLI and `wasm32` browser targets can supply symbols and subcircuit sheets.
pub trait SymbolResolver {
    /// Look up a placed instance's symbol blueprint by reference (e.g. `"devices/res.sym"`
    /// or `"res.sym"`).
    fn resolve_symbol(&self, symbol_ref: &str) -> Option<&Symbol>;

    /// Look up a subcircuit schematic sheet by reference (e.g. `"Q1.sch"` or `"Q1.fsch"`).
    fn resolve_subcircuit(&self, schematic_ref: &str) -> Option<&Schematic> {
        let _ = schematic_ref;
        None
    }
}

/// No-op resolver returning `None` for all external symbol and subcircuit references.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmptyResolver;

impl SymbolResolver for EmptyResolver {
    fn resolve_symbol(&self, _symbol_ref: &str) -> Option<&Symbol> {
        None
    }
}

/// Deterministic in-memory symbol & subcircuit library backed by [`BTreeMap`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemoryLibrary {
    symbols: BTreeMap<String, Symbol>,
    schematics: BTreeMap<String, Schematic>,
}

impl MemoryLibrary {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace a [`Symbol`] under `key` (normalized `/` separators).
    pub fn insert_symbol(&mut self, key: impl Into<String>, sym: Symbol) {
        let normalized = normalize_ref(&key.into());
        self.symbols.insert(normalized, sym);
    }

    /// Insert or replace a [`Schematic`] under `key` (normalized `/` separators).
    pub fn insert_schematic(&mut self, key: impl Into<String>, sch: Schematic) {
        let normalized = normalize_ref(&key.into());
        self.schematics.insert(normalized, sch);
    }

    #[must_use]
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    #[must_use]
    pub fn schematic_count(&self) -> usize {
        self.schematics.len()
    }

    #[must_use]
    pub fn contains_symbol(&self, symbol_ref: &str) -> bool {
        self.resolve_symbol(symbol_ref).is_some()
    }

    #[must_use]
    pub fn contains_schematic(&self, schematic_ref: &str) -> bool {
        self.resolve_subcircuit(schematic_ref).is_some()
    }

    /// Return all registered symbol keys in sorted order.
    #[must_use]
    pub fn symbol_names(&self) -> Vec<&str> {
        self.symbols.keys().map(String::as_str).collect()
    }

    /// Iterate over all registered subcircuit `(name, schematic)` pairs in sorted order.
    pub fn schematics(&self) -> impl Iterator<Item = (&str, &Schematic)> {
        self.schematics.iter().map(|(k, v)| (k.as_str(), v))
    }
}

impl SymbolResolver for MemoryLibrary {
    fn resolve_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        resolve_in_map(&self.symbols, symbol_ref, &[".sym", ".fsym"])
    }

    fn resolve_subcircuit(&self, schematic_ref: &str) -> Option<&Schematic> {
        resolve_in_map(&self.schematics, schematic_ref, &[".sch", ".fsch"])
    }
}

/// Resolved subcircuit sheet returned by [`resolve_subcircuit_sheet`].
#[derive(Debug, Clone)]
pub struct SubcircuitTarget<'a> {
    pub name: String,
    pub schematic: &'a Schematic,
}

/// Resolve the subcircuit schematic corresponding to `inst`, checking:
/// 1. `inst.props.get("schematic")`
/// 2. Resolved symbol's `sym.props.get("schematic")`
/// 3. Sibling `.sch` / `.fsch` derived from `inst.symbol` (e.g. `"Q1.sym"` -> `"Q1.sch"`).
#[must_use]
pub fn resolve_subcircuit_sheet<'a>(
    inst: &'a Instance,
    resolver: &'a dyn SymbolResolver,
) -> Option<SubcircuitTarget<'a>> {
    if let Some(explicit) = inst.props.get("schematic")
        && let Some(schematic) = resolver.resolve_subcircuit(explicit)
    {
        return Some(SubcircuitTarget {
            name: explicit.to_owned(),
            schematic,
        });
    }

    let sym = inst
        .embedded_symbol
        .as_ref()
        .or_else(|| resolver.resolve_symbol(&inst.symbol));
    if let Some(sym) = sym
        && let Some(explicit) = sym.props.get("schematic")
        && let Some(schematic) = resolver.resolve_subcircuit(explicit)
    {
        return Some(SubcircuitTarget {
            name: explicit.to_owned(),
            schematic,
        });
    }

    let norm = normalize_ref(&inst.symbol);
    let stem = norm
        .strip_suffix(".sym")
        .or_else(|| norm.strip_suffix(".fsym"))
        .unwrap_or(&norm);

    for ext in [".sch", ".fsch"] {
        let candidate = format!("{stem}{ext}");
        if let Some(schematic) = resolver.resolve_subcircuit(&candidate) {
            return Some(SubcircuitTarget {
                name: candidate,
                schematic,
            });
        }
    }

    None
}

fn normalize_ref(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    replaced.strip_prefix("./").unwrap_or(&replaced).to_owned()
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn resolve_in_map<'a, T>(
    map: &'a BTreeMap<String, T>,
    raw_ref: &str,
    exts: &[&str; 2],
) -> Option<&'a T> {
    let norm = normalize_ref(raw_ref);
    if norm.is_empty() {
        return None;
    }

    if let Some(found) = map.get(&norm) {
        return Some(found);
    }

    for candidate in extension_variants(&norm, exts) {
        if let Some(found) = map.get(&candidate) {
            return Some(found);
        }
    }

    // Fallback: match by basename suffix (e.g. "res.sym" -> "devices/res.sym").
    let target_base = basename(&norm);
    let target_variants = extension_variants(target_base, exts);
    for (key, value) in map {
        let key_base = basename(key);
        if key_base == target_base || target_variants.iter().any(|v| v == key_base) {
            return Some(value);
        }
    }

    None
}

fn extension_variants(path: &str, exts: &[&str; 2]) -> Vec<String> {
    let mut out = Vec::with_capacity(2);
    if let Some(stem) = path.strip_suffix(exts[0]) {
        out.push(format!("{stem}{}", exts[1]));
    } else if let Some(stem) = path.strip_suffix(exts[1]) {
        out.push(format!("{stem}{}", exts[0]));
    } else {
        out.push(format!("{path}{}", exts[0]));
        out.push(format!("{path}{}", exts[1]));
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::geometry::{Point, Rotation};
    use crate::props::Properties;

    use super::*;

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
        };
        let resolved_explicit = resolve_subcircuit_sheet(&inst_explicit, &lib);
        assert_eq!(
            resolved_explicit.and_then(|t| t.schematic.props.get("name")),
            Some("custom_sub")
        );
    }
}
