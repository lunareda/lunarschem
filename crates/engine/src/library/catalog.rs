// SPDX-License-Identifier: GPL-3.0-or-later
//! Layered symbol resolution (`Project > User/PDK > Built-in Fundamentals`),
//! provider traits, catalog entry metadata, and deterministic fuzzy search scoring.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{MemoryLibrary, Schematic, Symbol, SymbolResolver};
use lunarschem_netlist::ConnectivityDiagnostic;
use serde::{Deserialize, Serialize};

/// Origin tier of a symbol library, ordered from highest to lowest override precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    Project,
    Pdk,
    User,
    /// Third-party models imported with `model.import`.
    Downloaded,
    Builtin,
}

impl LibraryKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Pdk => "pdk",
            Self::User => "user",
            Self::Downloaded => "downloaded",
            Self::Builtin => "builtin",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "project" => Some(Self::Project),
            "pdk" => Some(Self::Pdk),
            "user" => Some(Self::User),
            "downloaded" => Some(Self::Downloaded),
            "builtin" | "fundamentals" => Some(Self::Builtin),
            _ => None,
        }
    }
}

/// Summary metadata for a discovered or built-in symbol library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryInfo {
    pub name: String,
    pub kind: LibraryKind,
    pub root_path: Option<String>,
    pub symbol_count: usize,
    pub model_dirs: Vec<String>,
}

/// Searchable metadata row for one symbol in the merged catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    /// Canonical symbol reference passed to `sch.instance.place` / `lib.inspect`
    /// (e.g. `"devices/res.sym"` or `"sky130_fd_pr/nfet_01v8.sym"`).
    pub id: String,
    pub name: String,
    pub library: String,
    pub library_kind: LibraryKind,
    pub category: String,
    pub device_type: Option<String>,
    pub description: String,
    pub keywords: Vec<String>,
    pub pin_count: Option<usize>,
}

/// Discovered PDK environment variables and SPICE model search directories.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdkEnvironment {
    pub vars: BTreeMap<String, String>,
    pub model_dirs: Vec<String>,
    /// The folder that holds each PDK found outside `$PDK_ROOT`, such as a downloaded pack, by
    /// the PDK's name.
    #[serde(default)]
    pub other_roots: BTreeMap<String, String>,
    /// The model variables of each PDK found, by its name. `vars` holds those of the PDK in use.
    #[serde(default)]
    pub by_pdk: BTreeMap<String, BTreeMap<String, String>>,
}

impl PdkEnvironment {
    /// This environment with `name` as the PDK in use, in place of the one `$PDK` names.
    #[must_use]
    pub fn for_pdk(mut self, name: &str) -> Self {
        if let Some(own) = self.by_pdk.get(name) {
            self.vars
                .extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        let folder = format!("/{name}/libs.tech/ngspice");
        // The sort is stable, so the others keep their order.
        self.model_dirs
            .sort_by_key(|dir| !dir.replace('\\', "/").ends_with(&folder));
        self.vars.insert("PDK".to_owned(), name.to_owned());
        self
    }
}

/// Host-supplied external symbol library provider (native filesystem PDK discovery
/// on desktop/CLI, or `IndexedDB`/imported bundle provider on web).
pub trait LibraryProvider: Send + Sync + std::fmt::Debug {
    fn libraries(&self) -> &[LibraryInfo];
    fn entries(&self) -> &[CatalogEntry];
    fn load_symbol(&self, symbol_ref: &str) -> Result<Option<(String, Symbol)>, String>;
    fn load_schematic(&self, _schematic_ref: &str) -> Result<Option<(String, Schematic)>, String> {
        Ok(None)
    }
    fn load_script(&self, _script_ref: &str) -> Result<Option<(String, String)>, String> {
        Ok(None)
    }
    fn pdk_environment(&self) -> PdkEnvironment {
        PdkEnvironment::default()
    }
}

/// Layered [`SymbolResolver`] checking `project > external (PDK/User) > built-in`.
///
/// Project symbols win so design-local overrides and web companion uploads take precedence
/// without mutating or duplicating shared built-in libraries. A reference that names a built-in
/// by its path (`devices/digital/not.sym`) is only overridden by a file of that path: a PDK's
/// unrelated `tests/not.sym` shares its file name and nothing else.
#[derive(Debug, Clone, Copy)]
pub struct SessionResolver<'a> {
    pub project: &'a MemoryLibrary,
    pub external: &'a MemoryLibrary,
    pub builtins: &'a MemoryLibrary,
}

/// Whether `reference` names a built-in part by its path, folder included. The hosts ask this
/// before they fall back to looking for a file by its bare name.
#[must_use]
pub fn is_builtin_path(reference: &str) -> bool {
    names_builtin(
        &super::fundamentals::builtin_fundamentals().memory,
        reference,
    )
}

fn names_builtin(builtins: &MemoryLibrary, reference: &str) -> bool {
    has_folder(reference) && builtins.contains_symbol_path(reference)
}

fn has_folder(reference: &str) -> bool {
    reference
        .trim()
        .trim_start_matches("./")
        .contains(['/', '\\'])
}

/// Whether a built-in part answers for `reference`. One of xschem's parts does so only under its own
/// path or its bare name: a cell of the user's that is missing, such as `mylib/connect.sym`, must not
/// turn into the part `devices/connect.sym`.
pub(crate) fn builtin_answers(builtins: &MemoryLibrary, reference: &str) -> bool {
    builtins.contains_symbol(reference)
        && (!has_folder(reference)
            || builtins.contains_symbol_path(reference)
            || !super::xschem_parts::is_xschem_part(reference))
}

impl<'a> SessionResolver<'a> {
    /// The layer that answers for `symbol_ref`.
    fn symbol_layer(&self, symbol_ref: &str) -> Option<&'a MemoryLibrary> {
        let named = names_builtin(self.builtins, symbol_ref);
        [self.project, self.external]
            .into_iter()
            .find(|layer| {
                if named {
                    layer.contains_symbol_path(symbol_ref)
                } else {
                    layer.contains_symbol(symbol_ref)
                }
            })
            .or_else(|| builtin_answers(self.builtins, symbol_ref).then_some(self.builtins))
    }

    /// The layer that holds the sheet `schematic_ref`. Built-ins have no sheets.
    fn sheet_layer(&self, schematic_ref: &str) -> Option<&'a MemoryLibrary> {
        let named = names_builtin(self.builtins, schematic_ref);
        [self.project, self.external].into_iter().find(|layer| {
            if named {
                layer.contains_schematic_path(schematic_ref)
            } else {
                layer.contains_schematic(schematic_ref)
            }
        })
    }
}

impl SymbolResolver for SessionResolver<'_> {
    fn resolve_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        self.symbol_layer(symbol_ref)?.resolve_symbol(symbol_ref)
    }

    /// The badge from the same layer [`Self::resolve_symbol`] picks, so a project symbol that
    /// overrides a PDK one is never shown as the PDK one's badge.
    fn resolve_display_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        self.symbol_layer(symbol_ref)?
            .resolve_display_symbol(symbol_ref)
    }

    fn resolve_subcircuit(&self, schematic_ref: &str) -> Option<&Schematic> {
        self.sheet_layer(schematic_ref)?
            .resolve_subcircuit(schematic_ref)
    }

    fn subcircuit_key(&self, schematic_ref: &str) -> Option<&str> {
        self.sheet_layer(schematic_ref)?
            .subcircuit_key(schematic_ref)
    }
}

/// A [`SessionResolver`] that notes where one of xschem's parts answered for a bare name, such as
/// `connector.sym`: that can be a cell of the user's whose file is missing.
#[derive(Debug)]
pub(crate) struct NotingResolver<'a> {
    inner: SessionResolver<'a>,
    stand_ins: RefCell<BTreeSet<String>>,
}

impl<'a> NotingResolver<'a> {
    pub(crate) const fn new(inner: SessionResolver<'a>) -> Self {
        Self {
            inner,
            stand_ins: RefCell::new(BTreeSet::new()),
        }
    }

    pub(crate) fn into_notes(self) -> impl Iterator<Item = ConnectivityDiagnostic> {
        let names = self.stand_ins.into_inner().into_iter();
        names.map(|symbol| ConnectivityDiagnostic::StandIn {
            part: format!("devices/{}", symbol.trim().trim_start_matches("./")),
            symbol,
        })
    }
}

impl SymbolResolver for NotingResolver<'_> {
    fn resolve_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        let layer = self.inner.symbol_layer(symbol_ref)?;
        if std::ptr::eq(layer, self.inner.builtins)
            && !has_folder(symbol_ref)
            && super::xschem_parts::may_be_a_cell(symbol_ref)
        {
            self.stand_ins.borrow_mut().insert(symbol_ref.to_owned());
        }
        layer.resolve_symbol(symbol_ref)
    }

    fn resolve_display_symbol(&self, symbol_ref: &str) -> Option<&Symbol> {
        self.inner.resolve_display_symbol(symbol_ref)
    }

    fn resolve_subcircuit(&self, schematic_ref: &str) -> Option<&Schematic> {
        self.inner.resolve_subcircuit(schematic_ref)
    }

    fn subcircuit_key(&self, schematic_ref: &str) -> Option<&str> {
        self.inner.subcircuit_key(schematic_ref)
    }
}

/// Score `entry` against a multi-token fuzzy `query`. Returns `None` if any token fails to match.
#[must_use]
pub fn score_catalog_entry(entry: &CatalogEntry, query: &str) -> Option<u32> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return None;
    }

    let id_l = entry.id.to_ascii_lowercase();
    let name_l = entry.name.to_ascii_lowercase();
    let cat_l = entry.category.to_ascii_lowercase();
    let type_l = entry
        .device_type
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let desc_l = entry.description.to_ascii_lowercase();
    let lib_l = entry.library.to_ascii_lowercase();
    let kw_l: Vec<String> = entry
        .keywords
        .iter()
        .map(|k| k.to_ascii_lowercase())
        .collect();

    let mut total: u32 = 0;
    for tok in &tokens {
        let mut best: u32 = 0;
        if name_l == *tok || id_l == *tok {
            best = best.max(1000);
        } else if name_l.starts_with(tok) {
            best = best.max(650);
        } else if id_l.contains(tok) {
            best = best.max(450);
        } else if type_l == *tok {
            best = best.max(420);
        } else if kw_l.iter().any(|k| k == tok) {
            best = best.max(380);
        } else if type_l.contains(tok) || cat_l.contains(tok) {
            best = best.max(300);
        } else if kw_l.iter().any(|k| k.contains(tok)) {
            best = best.max(260);
        } else if desc_l.contains(tok) || lib_l.contains(tok) {
            best = best.max(180);
        } else if is_subsequence(tok, &name_l) {
            best = best.max(120);
        } else if is_subsequence(tok, &id_l) {
            best = best.max(90);
        }

        if best == 0 {
            return None;
        }
        total = total.saturating_add(best);
    }

    let kind_bonus = match entry.library_kind {
        LibraryKind::Project => 40,
        LibraryKind::Builtin => 25,
        LibraryKind::User | LibraryKind::Downloaded => 15,
        LibraryKind::Pdk => 10,
    };
    Some(total.saturating_add(kind_bonus))
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut h_chars = haystack.chars();
    for n in needle.chars() {
        if !h_chars.any(|h| h == n) {
            return false;
        }
    }
    true
}

/// Derive a short human display stem from a symbol reference (e.g. `"devices/res.sym"` -> `"res"`).
#[must_use]
pub fn symbol_display_name(sym_ref: &str) -> String {
    let base = sym_ref
        .trim()
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(sym_ref)
        .to_owned();
    base.strip_suffix(".sym")
        .or_else(|| base.strip_suffix(".lsym"))
        .or_else(|| base.strip_suffix(".fsym"))
        .unwrap_or(&base)
        .to_owned()
}
