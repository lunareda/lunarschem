// SPDX-License-Identifier: GPL-3.0-or-later
//! Each subcircuit sheet is saved to its own file, as in xschem.
//!
//! A tab's file holds the top sheet. A child sheet opened by descending comes
//! from the library under a key such as `subcell.sch`, and its edits belong in
//! that sheet's own file, never in the parent's. The session remembers which
//! child sheets hold edits that are in no file yet:
//!
//! - the shown sheet and every level between it and the top have a saved mark,
//!   the history entry at which the sheet matched its file;
//! - a child left by ascending with edits is kept in the library and listed in
//!   `unsaved_sheets` until a host writes it.
//!
//! `doc.sheets.unsaved` hands a host the text of each such sheet, and
//! `doc.sheets.mark_saved` records that the host wrote them.
//! `doc.subcircuit_refs` names the sheets and symbols the hierarchy refers to
//! but the session does not have yet, so a host can load them from files next
//! to the design.

use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{Document, Properties, SymbolResolver};
use serde_json::{Value, json};

use crate::{EngineError, Session};

/// Most sheets visited when listing what the hierarchy refers to.
const MAX_SHEETS_VISITED: usize = 4_096;

/// Format a sheet called `name` is written in: xschem for `.sch` and `.sym`.
fn format_for_name(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".sch") || lower.ends_with(".sym") {
        "xschem"
    } else {
        "native"
    }
}

/// `document` as the file `name` holds it, and its format.
fn write_sheet(name: &str, document: &Document) -> (&'static str, String) {
    let format = format_for_name(name);
    let text = if format == "xschem" {
        lunarschem_format::xschem::write_document(document)
    } else {
        lunarschem_format::native::write_document(document)
    };
    (format, text)
}

impl Session {
    /// Library keys of the child sheets in the hierarchy stack, with the
    /// level's document, whether it changed since its saved mark: from the
    /// first level below the top down to the sheet shown.
    fn child_levels(&self) -> Vec<(&str, &Document, bool)> {
        let mut out = Vec::new();
        let mut keys = self
            .hierarchy_stack
            .iter()
            .map(|level| level.child_library_key.as_str());
        for level in self.hierarchy_stack.iter().skip(1) {
            if let Some(key) = keys.next() {
                let changed = level.history.current_id() != level.sheet_saved;
                out.push((key, &level.document, changed));
            }
        }
        if let Some(key) = keys.next() {
            let changed = self.history.current_id() != self.sheet_saved;
            out.push((key, &self.document, changed));
        }
        out
    }

    /// The sheet `name` is open in the hierarchy, or holds edits that are in no file. A
    /// newer copy of its file must not take its place then.
    #[must_use]
    pub fn is_sheet_in_use(&self, name: &str) -> bool {
        self.unsaved_sheets.contains(name)
            || self
                .hierarchy_stack
                .iter()
                .any(|level| level.child_library_key == name)
    }

    /// Whether every child sheet matches its file: none was left by
    /// ascending with edits, and no level below the top changed.
    pub(crate) fn child_sheets_saved(&self) -> bool {
        self.unsaved_sheets.is_empty() && self.child_levels().iter().all(|(_, _, changed)| !changed)
    }

    /// Child sheets with edits in no file, and symbols made for new ones, by library key. A level open in
    /// the hierarchy is newer than its copy in the library.
    fn unsaved_sheet_documents(&self) -> BTreeMap<String, Document> {
        let mut out = BTreeMap::new();
        for key in &self.unsaved_sheets {
            if let Some(document) = self.library_document(key) {
                out.insert(key.clone(), document);
            }
        }
        for (key, document, changed) in self.child_levels() {
            if changed || self.unsaved_sheets.contains(key) {
                out.insert(key.to_owned(), document.clone());
            }
        }
        out
    }

    /// `doc.sheets.unsaved`: `[{ name, format, text }]` for every child sheet
    /// whose edits are in no file. `name` is the sheet's library key, the name
    /// its instances refer to it by; `format` follows its extension.
    pub(crate) fn cmd_doc_sheets_unsaved(&self) -> Value {
        let sheets = self
            .unsaved_sheet_documents()
            .into_iter()
            .map(|(name, document)| {
                let (format, text) = write_sheet(&name, &document);
                json!({ "name": name, "format": format, "text": text })
            })
            .collect();
        Value::Array(sheets)
    }

    /// The sheets and symbols below the top sheet that this project has itself, each with its library key,
    /// format and text: what a copy of the design needs to be whole. One that a library folder or the
    /// program brings along is not among them.
    #[must_use]
    pub fn sheets_of_design(&self) -> Vec<(String, &'static str, String)> {
        let open: BTreeMap<&str, &Document> = self
            .child_levels()
            .into_iter()
            .map(|(key, document, _)| (key, document))
            .collect();
        let mut out: BTreeMap<String, Document> = BTreeMap::new();
        let mut waiting = vec![self.top_document().clone()];
        while let Some(sheet) = waiting.pop() {
            let Some(sch) = sheet.as_schematic() else {
                continue;
            };
            for inst in &sch.instances {
                let symbol = self.library.resolve_symbol(&inst.symbol);
                let symbol = symbol.and_then(|own| {
                    self.library
                        .symbols()
                        .find(|(_, sym)| std::ptr::eq(own, *sym))
                });
                if let Some((key, sym)) = symbol
                    && !out.contains_key(key)
                {
                    out.insert(key.to_owned(), Document::Symbol(sym.clone()));
                }
                let candidates = self.subcircuit_candidates(&inst.symbol, &inst.props);
                let key = candidates
                    .iter()
                    .find_map(|name| self.library.subcircuit_key(name));
                let Some(key) = key.filter(|key| !out.contains_key(*key)) else {
                    continue;
                };
                // A sheet that is open is newer than its copy in the library.
                let shown = open.get(key).map(|document| (*document).clone());
                if let Some(document) = shown.or_else(|| self.library_document(key))
                    && out.len() < MAX_SHEETS_VISITED
                {
                    waiting.push(document.clone());
                    out.insert(key.to_owned(), document);
                }
            }
        }
        out.into_iter()
            .map(|(name, document)| {
                let (format, text) = write_sheet(&name, &document);
                (name, format, text)
            })
            .collect()
    }

    /// `doc.sheets.mark_saved { names }`: the host wrote these child sheets as
    /// `doc.sheets.unsaved` gave them. Call it only if nothing changed since.
    pub(crate) fn cmd_doc_sheets_mark_saved(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let names = params
            .get("names")
            .and_then(Value::as_array)
            .ok_or_else(|| EngineError::InvalidParams("missing array parameter `names`".into()))?;
        let mut marked = BTreeSet::new();
        for name in names {
            let name = name.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`names` elements must be strings".into())
            })?;
            marked.insert(name.to_owned());
        }
        self.unsaved_sheets.retain(|key| !marked.contains(key));
        let depth = self.hierarchy_stack.len();
        for index in 1..depth {
            let key_matches = self
                .hierarchy_stack
                .get(index - 1)
                .is_some_and(|parent| marked.contains(&parent.child_library_key));
            if key_matches && let Some(level) = self.hierarchy_stack.get_mut(index) {
                level.sheet_saved = level.history.current_id();
            }
        }
        if self
            .hierarchy_stack
            .last()
            .is_some_and(|parent| marked.contains(&parent.child_library_key))
        {
            self.sheet_saved = self.history.current_id();
        }
        self.bump_revision();
        Ok(json!({ "marked": marked.into_iter().collect::<Vec<_>>() }))
    }

    /// Names a subcircuit sheet for an instance of `symbol` may have, in the
    /// order they are tried: the instance's `schematic` property, the symbol's
    /// `schematic` property (each with generator arguments expanded first),
    /// then the symbol's name with `.sch` and `.lsch`.
    pub(crate) fn subcircuit_candidates(&self, symbol: &str, props: &Properties) -> Vec<String> {
        let mut out = Vec::new();
        let push_ref = |out: &mut Vec<String>, reference: &str| {
            if let Some(expanded) = lunarschem_core::expand_generator_ref(reference, props) {
                out.push(expanded);
            }
            out.push(reference.to_owned());
        };
        out.extend(lunarschem_core::instance_schematic_ref(symbol, props));
        if let Some(sym_sch) = self
            .resolver()
            .resolve_symbol(symbol)
            .and_then(|sym| sym.props.get("schematic").map(str::to_owned))
        {
            push_ref(&mut out, &sym_sch);
        }
        let norm = symbol.trim().replace('\\', "/");
        let clean = norm.strip_prefix("./").unwrap_or(&norm);
        if !clean.is_empty() && !lunarschem_core::is_generator_ref(clean) {
            let stem = clean
                .strip_suffix(".sym")
                .or_else(|| clean.strip_suffix(".lsym"))
                .or_else(|| clean.strip_suffix(".fsym"))
                .unwrap_or(clean);
            out.push(format!("{stem}.sch"));
            out.push(format!("{stem}.lsch"));
            out.push(format!("{stem}.fsch"));
        }
        out
    }

    /// `doc.subcircuit_refs`: what the hierarchy refers to but the session
    /// does not have, `{ symbols: [name], schematics: [[candidate name]] }`.
    /// A symbol only a built-in answers is listed, so a file of that name is
    /// still looked for.
    /// Each inner list holds the names one missing sheet may have, in the
    /// order they are tried. Looks at the top sheet, the sheet shown and every
    /// sheet in the project library.
    pub(crate) fn cmd_doc_subcircuit_refs(&self) -> Value {
        let mut sheets = vec![self.top_document(), &self.document];
        let library_sheets: Vec<Document> = self
            .library
            .schematics()
            .take(MAX_SHEETS_VISITED)
            .map(|(_, sch)| Document::Schematic(sch.clone()))
            .collect();
        sheets.extend(library_sheets.iter());
        let resolver = self.resolver();
        let mut symbols = BTreeSet::new();
        let mut schematics = Vec::new();
        let mut seen = BTreeSet::new();
        for sheet in sheets {
            let Some(sch) = sheet.as_schematic() else {
                continue;
            };
            for inst in &sch.instances {
                if inst.symbol.is_empty() || lunarschem_core::is_generator_ref(&inst.symbol) {
                    continue;
                }
                // A built-in of the same name does not count: a symbol file beside the
                // design or in its library folders wins over it, as on the top sheet.
                if self.library.resolve_symbol(&inst.symbol).is_none()
                    && self.external_symbols.resolve_symbol(&inst.symbol).is_none()
                {
                    symbols.insert(inst.symbol.clone());
                }
                let candidates = self.subcircuit_candidates(&inst.symbol, &inst.props);
                let resolved = candidates
                    .iter()
                    .any(|name| resolver.resolve_subcircuit(name).is_some());
                if !resolved && seen.insert(candidates.clone()) {
                    schematics.push(candidates);
                }
            }
        }
        json!({ "symbols": symbols.into_iter().collect::<Vec<_>>(), "schematics": schematics })
    }
}
