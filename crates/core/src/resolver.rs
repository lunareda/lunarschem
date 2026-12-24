// SPDX-License-Identifier: GPL-3.0-or-later
//! Format- and filesystem-agnostic symbol and subcircuit schematic resolution
//! ([`SymbolResolver`], [`MemoryLibrary`], and [`resolve_subcircuit_sheet`]).

use std::collections::BTreeMap;

use crate::document::{Instance, Pin, PinDirection, Schematic, Symbol};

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

    /// The key [`SymbolResolver::resolve_subcircuit`] finds `schematic_ref` under, which
    /// may differ from the reference: `"Q1.sch"` finds a sheet stored as `"Q1.fsch"`.
    fn subcircuit_key(&self, schematic_ref: &str) -> Option<&str> {
        let _ = schematic_ref;
        None
    }

    /// The symbol to draw and hit-test for `symbol_ref` when compact helper badges are on
    /// (ADR 0033): its badge when it has one, otherwise the symbol itself. Netlisting and saving
    /// use [`SymbolResolver::resolve_symbol`].
    fn resolve_display_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        self.resolve_symbol(symbol_ref)
    }
}

/// A resolver for drawing: answers [`SymbolResolver::resolve_symbol`] with the display symbol
/// when `compact` is on, so every bound, hit test and paint that goes through it sees the badge.
#[derive(Debug, Clone, Copy)]
pub struct DisplayResolver<R> {
    pub inner: R,
    pub compact: bool,
}

impl<R: SymbolResolver> SymbolResolver for DisplayResolver<R> {
    fn resolve_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        if self.compact {
            self.inner.resolve_display_symbol(symbol_ref)
        } else {
            self.inner.resolve_symbol(symbol_ref)
        }
    }

    fn resolve_subcircuit(&self, schematic_ref: &str) -> Option<&Schematic> {
        self.inner.resolve_subcircuit(schematic_ref)
    }

    fn subcircuit_key(&self, schematic_ref: &str) -> Option<&str> {
        self.inner.subcircuit_key(schematic_ref)
    }

    fn resolve_display_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        self.inner.resolve_display_symbol(symbol_ref)
    }
}

impl<T: SymbolResolver + ?Sized> SymbolResolver for &T {
    fn resolve_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        (**self).resolve_symbol(symbol_ref)
    }

    fn resolve_subcircuit(&self, schematic_ref: &str) -> Option<&Schematic> {
        (**self).resolve_subcircuit(schematic_ref)
    }

    fn subcircuit_key(&self, schematic_ref: &str) -> Option<&str> {
        (**self).subcircuit_key(schematic_ref)
    }

    fn resolve_display_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        (**self).resolve_display_symbol(symbol_ref)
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
    /// Compact badges of helper symbols, under the same keys (built on insert, ADR 0033).
    badges: BTreeMap<String, Symbol>,
    schematics: BTreeMap<String, Schematic>,
}

impl MemoryLibrary {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every symbol held, with its key.
    pub fn symbols(&self) -> impl Iterator<Item = (&str, &Symbol)> {
        self.symbols.iter().map(|(key, sym)| (key.as_str(), sym))
    }

    /// Insert or replace a [`Symbol`] under `key` (normalized `/` separators).
    pub fn insert_symbol(&mut self, key: impl Into<String>, sym: Symbol) {
        let normalized = normalize_ref(&key.into());
        match crate::symbol_view::compact_view(&sym) {
            Some(badge) => self.badges.insert(normalized.clone(), badge),
            None => self.badges.remove(&normalized),
        };
        self.symbols.insert(normalized, sym);
    }

    /// Remove the [`Symbol`] under `key`, returning it if it was there.
    pub fn remove_symbol(&mut self, key: &str) -> Option<Symbol> {
        let normalized = normalize_ref(key);
        self.badges.remove(&normalized);
        self.symbols.remove(&normalized)
    }

    /// Insert or replace a [`Schematic`] under `key` (normalized `/` separators).
    pub fn insert_schematic(&mut self, key: impl Into<String>, sch: Schematic) {
        let normalized = normalize_ref(&key.into());
        self.schematics.insert(normalized, sch);
    }

    /// Remove the [`Schematic`] under `key`, returning it if it was there.
    pub fn remove_schematic(&mut self, key: &str) -> Option<Schematic> {
        self.schematics.remove(&normalize_ref(key))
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

    /// Whether a symbol is held under the path `symbol_ref` names ([`same_ref_path`]), not
    /// merely under the same file name in some other folder.
    #[must_use]
    pub fn contains_symbol_path(&self, symbol_ref: &str) -> bool {
        holds_path(&self.symbols, symbol_ref)
    }

    /// [`Self::contains_symbol_path`] for a subcircuit sheet.
    #[must_use]
    pub fn contains_schematic_path(&self, schematic_ref: &str) -> bool {
        holds_path(&self.schematics, schematic_ref)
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

    fn resolve_display_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        let (key, sym) = resolve_entry_in_map(&self.symbols, symbol_ref, &[".sym", ".fsym"])?;
        self.badges.get(key).or(Some(sym))
    }

    fn resolve_subcircuit(&self, schematic_ref: &str) -> Option<&Schematic> {
        resolve_in_map(&self.schematics, schematic_ref, &[".sch", ".fsch"])
    }

    fn subcircuit_key(&self, schematic_ref: &str) -> Option<&str> {
        resolve_entry_in_map(&self.schematics, schematic_ref, &[".sch", ".fsch"])
            .map(|(key, _)| key.as_str())
    }
}

/// Resolved subcircuit sheet returned by [`resolve_subcircuit_sheet`].
#[derive(Debug, Clone)]
pub struct SubcircuitTarget<'a> {
    pub name: String,
    pub schematic: &'a Schematic,
}

/// Return `true` when `sym_ref` uses xschem's generator invocation syntax `<script>(<args>)`.
#[must_use]
pub fn is_generator_ref(sym_ref: &str) -> bool {
    split_generator_ref(sym_ref).is_some()
}

/// Parse `<script>(<args>)` into `(script_path, arg_list)` when `sym_ref` is a generator ref.
#[must_use]
pub fn parse_generator_ref(sym_ref: &str) -> Option<(String, Vec<String>)> {
    let (path, inner) = split_generator_ref(sym_ref)?;
    let args = split_generator_args(inner);
    Some((normalize_ref(path), args))
}

/// Expand `@param` / `%param` tokens inside a generator reference's `(...)` argument list
/// against `props` (e.g. `res.tcl(@value\)` + `value=100` -> `res.tcl(100)`).
#[must_use]
pub fn expand_generator_ref(sym_ref: &str, props: &crate::props::Properties) -> Option<String> {
    let (path, inner) = split_generator_ref(sym_ref)?;
    let norm_path = normalize_ref(path);
    let expanded_args = expand_tokens(inner, |key| props.get(key));
    Some(format!("{norm_path}({expanded_args})"))
}

/// The sheet an instance names itself with `schematic=`, after `@param` expansion
/// (`@symname` is the name of the symbol). Such an instance is a cell of its own,
/// with the symbol's pins but another content.
#[must_use]
pub fn instance_schematic_ref(symbol: &str, props: &crate::props::Properties) -> Option<String> {
    let raw = props.get("schematic")?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(expanded) = expand_generator_ref(raw, props) {
        return Some(expanded);
    }
    if !raw.contains(['@', '%']) {
        return Some(raw.to_owned());
    }
    let symbol = normalize_ref(symbol);
    let base = symbol.rsplit('/').next().unwrap_or(&symbol);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    // Replaced as text, as xschem does: reading the file has already removed the `\\`
    // that ended the name in `@symname\\_2.sch`.
    let raw = raw.replace("@symname\\", stem).replace("@symname", stem);
    let expanded = expand_tokens(&raw, |key| props.get(key).filter(|_| key != "schematic"));
    Some(expanded.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Replace `@key` and `%key` in `text`; a `\` ends a key. An unknown `@key` becomes
/// nothing, an unknown `%key` its own name.
fn expand_tokens<'a>(text: &str, value: impl Fn(&str) -> Option<&'a str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if ch != '@' && ch != '%' {
            out.push(ch);
            continue;
        }
        let start = idx + ch.len_utf8();
        let mut end = start;
        let mut consumed_delim = false;
        while let Some(&(nidx, nch)) = chars.peek() {
            if nch == '\\' {
                chars.next();
                consumed_delim = true;
                break;
            }
            if !nch.is_ascii_alphanumeric() && nch != '_' {
                break;
            }
            end = nidx + nch.len_utf8();
            chars.next();
        }
        let key = text.get(start..end).unwrap_or("");
        if key.is_empty() && !consumed_delim {
            out.push(ch);
            continue;
        }
        if let Some(val) = value(key) {
            out.push_str(val.trim());
        } else if ch == '%' {
            out.push_str(key);
        }
    }
    out
}

/// Resolve an [`Instance`]'s [`Symbol`], checking:
/// 1. `inst.embedded_symbol`
/// 2. Expanded generator symbol key (`expand_generator_ref(&inst.symbol, &inst.props)`)
/// 3. Direct `resolver.resolve_symbol(&inst.symbol)`
#[must_use]
pub fn resolve_instance_symbol<'a>(
    inst: &'a Instance,
    resolver: &'a dyn SymbolResolver,
) -> Option<&'a Symbol> {
    if let Some(sym) = inst.embedded_symbol.as_ref() {
        return Some(sym);
    }
    if let Some(expanded) = expand_generator_ref(&inst.symbol, &inst.props)
        && let Some(sym) = resolver.resolve_symbol(&expanded)
    {
        return Some(sym);
    }
    resolver.resolve_symbol(&inst.symbol)
}

fn split_generator_ref(raw: &str) -> Option<(&str, &str)> {
    let trimmed = raw.trim();
    let without_close = trimmed.strip_suffix(')')?;
    let open_idx = without_close.find('(')?;
    if open_idx == 0 {
        return None;
    }
    let path = without_close.get(..open_idx)?;
    if path.chars().any(char::is_whitespace) || path.contains(')') {
        return None;
    }
    let inner = without_close.get(open_idx + 1..)?;
    if inner.contains('(') || inner.contains(')') {
        return None;
    }
    Some((path, inner))
}

fn split_generator_args(inner: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in inner.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if !in_quotes && (ch == ',' || ch.is_ascii_whitespace()) {
            if !current.is_empty() {
                args.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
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
    if let Some(explicit) = instance_schematic_ref(&inst.symbol, &inst.props)
        && let Some(schematic) = resolver.resolve_subcircuit(&explicit)
    {
        return Some(SubcircuitTarget {
            name: explicit,
            schematic,
        });
    }

    if let Some(sym) = resolve_instance_symbol(inst, resolver)
        && let Some(explicit) = sym.props.get("schematic")
    {
        if let Some(expanded) = expand_generator_ref(explicit, &inst.props)
            && let Some(schematic) = resolver.resolve_subcircuit(&expanded)
        {
            return Some(SubcircuitTarget {
                name: expanded,
                schematic,
            });
        }
        if let Some(schematic) = resolver.resolve_subcircuit(explicit) {
            return Some(SubcircuitTarget {
                name: explicit.to_owned(),
                schematic,
            });
        }
    }

    let norm = normalize_ref(&inst.symbol);
    let stem = norm
        .strip_suffix(".sym")
        .or_else(|| norm.strip_suffix(".fsym"))
        .or_else(|| norm.strip_suffix(".sch"))
        .or_else(|| norm.strip_suffix(".fsch"))
        .unwrap_or(&norm);

    for ext in [".sch", ".fsch"] {
        let candidate = format!("{stem}{ext}");
        if let Some(schematic) = resolver.resolve_subcircuit(&candidate) {
            // The sheet's own name: `Q1.sch` also finds a sheet stored as `Q1.fsch`,
            // and edits made in it belong in that file.
            let name = resolver
                .subcircuit_key(&candidate)
                .map_or(candidate, str::to_owned);
            return Some(SubcircuitTarget { name, schematic });
        }
    }

    None
}

/// `true` when an instance names a sheet instead of a symbol (`C {amp.sch} ...`).
#[must_use]
pub fn is_sheet_ref(symbol_ref: &str) -> bool {
    let name = symbol_ref.trim();
    name.ends_with(".sch") || name.ends_with(".fsch")
}

/// Whether a schematic [`Instance`] can be descended into, explicitly references a missing
/// backing schematic, or is a leaf component (primitive or SPICE macro-model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceDrillKind {
    /// Resolves to a backing subcircuit schematic (`.sch` / `.fsch`).
    Subcircuit,
    /// Symbol declares an HDL module (`hdl_module=...`), or the part was drawn from a line of one
    /// (`hdl_src=...`).
    HdlBlock,
    /// Explicitly names a schematic (`schematic=...` on instance or symbol, or a `.sch`/`.fsch`
    /// sheet reference), but no matching schematic is registered.
    MissingSchematic,
    /// Normal leaf component (primitive device or SPICE macro-model without a schematic sheet).
    Leaf,
}

/// Classify how `inst` behaves when the user tries to drill down into it.
#[must_use]
pub fn classify_instance_drill(
    inst: &Instance,
    resolver: &dyn SymbolResolver,
) -> InstanceDrillKind {
    let sym = resolve_instance_symbol(inst, resolver);
    if inst.props.get("hdl_src").is_some()
        || sym.is_some_and(|s| s.props.get("hdl_module").is_some())
    {
        return InstanceDrillKind::HdlBlock;
    }
    if resolve_subcircuit_sheet(inst, resolver).is_some() {
        return InstanceDrillKind::Subcircuit;
    }
    let has_explicit_schematic = is_sheet_ref(&inst.symbol)
        || instance_schematic_ref(&inst.symbol, &inst.props).is_some()
        || sym
            .and_then(|s| s.props.get("schematic"))
            .is_some_and(|v| !v.trim().is_empty());
    if has_explicit_schematic {
        InstanceDrillKind::MissingSchematic
    } else {
        InstanceDrillKind::Leaf
    }
}

/// The pins of a sheet that is placed as its own symbol: one at every port, in file order.
#[must_use]
pub fn sheet_pins(sheet: &Schematic) -> Vec<Pin> {
    let mut pins = Vec::new();
    for inst in &sheet.instances {
        let base = basename(&inst.symbol);
        let dir = match base.rsplit_once('.').map_or(base, |(stem, _)| stem) {
            "ipin" => PinDirection::In,
            "opin" => PinDirection::Out,
            "iopin" => PinDirection::InOut,
            _ => continue,
        };
        let Some(label) = inst.props.get("lab").filter(|l| !l.trim().is_empty()) else {
            continue;
        };
        let mut pin = Pin::new(label, dir, inst.pos);
        for (key, value) in inst
            .props
            .iter()
            .filter(|(k, _)| !matches!(*k, "name" | "lab"))
        {
            pin.props.set(key, value);
        }
        pins.push(pin);
    }
    pins
}

/// A cell can be placed both as a sheet and as a symbol, and both share one definition, so the
/// pins must come in the order of the symbol. Pins that do not match keep their order.
pub fn order_pins_like(pins: &mut [Pin], symbol_pins: &[Pin]) {
    let place = |pin: &Pin| symbol_pins.iter().position(|p| p.name == pin.name);
    if pins.len() == symbol_pins.len() && pins.iter().all(|pin| place(pin).is_some()) {
        pins.sort_by_key(place);
    }
}

/// The file behind a computed reference, when it can be read off without running a script:
/// `tcleval([file join $dir amp.sym])` is `amp.sym`.
#[must_use]
pub fn static_symbol_ref(raw: &str) -> &str {
    let name = raw.trim();
    if !name.starts_with("tcleval(") {
        return name;
    }
    let inner = name.trim_end_matches([')', ']', '}', '"', ' ']);
    let last = inner
        .rsplit(|c: char| c.is_whitespace() || matches!(c, '/' | '(' | '[' | '{' | ']' | '}'))
        .next()
        .unwrap_or_default();
    let is_file = [".sym", ".fsym", ".sch", ".fsch"]
        .iter()
        .any(|ext| last.len() > ext.len() && last.ends_with(ext));
    if is_file && !last.contains(['$', '@']) {
        last
    } else {
        name
    }
}

fn normalize_ref(raw: &str) -> String {
    let raw = static_symbol_ref(raw);
    let replaced = raw.trim().replace('\\', "/");
    replaced.strip_prefix("./").unwrap_or(&replaced).to_owned()
}

/// Whether two references name the same file by path: equal, or one is the end of the other
/// with at least one folder in common (`digital/not.sym` and `devices/digital/not.sym`).
/// The extension is left out, so a symbol also matches the sheet beside it. A shared file name
/// alone (`devices/not.sym` and `tests/not.sym`) is not the same path.
#[must_use]
pub fn same_ref_path(a: &str, b: &str) -> bool {
    same_normalized_path(&normalize_ref(a), &normalize_ref(b))
}

/// Whether `map`, whose keys are normalized, holds `reference` by its path. Asked for every
/// part on every frame, so it does not allocate per key.
fn holds_path<T>(map: &BTreeMap<String, T>, reference: &str) -> bool {
    let norm = normalize_ref(reference);
    map.contains_key(&norm) || map.keys().any(|key| same_normalized_path(key, &norm))
}

fn same_normalized_path(a: &str, b: &str) -> bool {
    let (a, b) = (ref_stem(a), ref_stem(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    long == short
        || (short.contains('/')
            && long
                .strip_suffix(short)
                .is_some_and(|rest| rest.ends_with('/')))
}

/// A reference without its symbol or sheet extension.
fn ref_stem(path: &str) -> &str {
    [".sym", ".fsym", ".sch", ".fsch"]
        .iter()
        .find_map(|ext| path.strip_suffix(ext))
        .unwrap_or(path)
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn resolve_in_map<'a, T>(
    map: &'a BTreeMap<String, T>,
    raw_ref: &str,
    exts: &[&str; 2],
) -> Option<&'a T> {
    resolve_entry_in_map(map, raw_ref, exts).map(|(_, v)| v)
}

/// [`resolve_in_map`] that also returns the key it matched.
fn resolve_entry_in_map<'a, T>(
    map: &'a BTreeMap<String, T>,
    raw_ref: &str,
    exts: &[&str; 2],
) -> Option<(&'a String, &'a T)> {
    let norm = normalize_ref(raw_ref);
    if norm.is_empty() {
        return None;
    }

    if let Some(found) = map.get_key_value(&norm) {
        return Some(found);
    }

    for candidate in extension_variants(&norm, exts) {
        if let Some(found) = map.get_key_value(&candidate) {
            return Some(found);
        }
    }

    if norm.contains('/')
        && let Some(found) = map.iter().find(|(key, _)| same_normalized_path(key, &norm))
    {
        return Some(found);
    }

    // Fallback: match by basename suffix (e.g. "res.sym" -> "devices/res.sym").
    let target_base = basename(&norm);
    let target_variants = extension_variants(target_base, exts);
    for (key, value) in map {
        let key_base = basename(key);
        if key_base == target_base || target_variants.iter().any(|v| v == key_base) {
            return Some((key, value));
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
