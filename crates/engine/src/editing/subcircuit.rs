// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning a part of a sheet into a subcircuit, and a subcircuit back into parts:
//! `sch.subcircuit.make` and `sch.subcircuit.dissolve`.
//!
//! Both move parts between two sheets and keep every connection. A net that is cut on the way is
//! joined again by its name, with labels, so no wire is drawn that nobody asked for. Before anything
//! is changed, the net of every pin is compared with what it was ([`nets::Flat`]); a selection that
//! cannot be moved safely is refused with the reason.

mod dissolve;
mod make;
mod nets;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{Document, Schematic};
use lunarschem_netlist::SymbolRole;

use crate::history::LibraryDelta;
use crate::selection::SelectionSet;
use crate::{EngineError, Session};

fn refused(why: impl Into<String>) -> EngineError {
    EngineError::InvalidParams(why.into())
}

impl Session {
    /// How many parts of the netlist are selected: labels and wires are none.
    #[must_use]
    pub fn selected_parts(&self) -> usize {
        let Some(sheet) = self.document.as_schematic() else {
            return 0;
        };
        let resolver = self.resolver();
        let selected = self.selection.instances.iter();
        let selected = selected.filter_map(|i| sheet.instances.get(*i));
        selected
            .filter(|inst| nets::role(inst, &resolver) == Some(SymbolRole::Device))
            .count()
    }

    fn sheet_to_change(&self) -> Result<&Schematic, EngineError> {
        self.document
            .as_schematic()
            .ok_or_else(|| refused("active document is not a schematic"))
    }

    /// Load what the instances of `sheet` stand for, or say which symbol is missing: without its
    /// pins nobody knows what it connects.
    fn load_symbols_of(&mut self, sheet: &Schematic) -> Result<(), EngineError> {
        for inst in &sheet.instances {
            self.ensure_symbol_loaded(&inst.symbol);
            if nets::role(inst, &self.resolver()).is_none() {
                let name = inst.instance_name().unwrap_or("a part");
                let symbol = &inst.symbol;
                return Err(refused(format!(
                    "the symbol `{symbol}` of {name} is not loaded"
                )));
            }
        }
        Ok(())
    }

    /// Show `sheet` with `selected` selected, as one undo step together with what `library` says.
    fn finish_subcircuit(
        &mut self,
        sheet: Schematic,
        selected: SelectionSet,
        library: BTreeMap<String, Option<Document>>,
        label: String,
        command: &str,
    ) {
        let mut deltas = BTreeMap::new();
        for (key, after) in library {
            let delta = LibraryDelta {
                before: self.library_document(&key),
                after: after.clone(),
                was_unsaved: self.unsaved_sheets.contains(&key),
            };
            let unsaved = after.is_some();
            self.set_library_document(&key, after, unsaved);
            deltas.insert(key, delta);
        }
        self.document = Document::Schematic(sheet);
        self.selection = selected;
        if !self.in_batch {
            self.record_history_with_library_deltas(label, command, false, 1, deltas);
        }
    }

    /// Commands on `sheet` that name one of `parts`: those now have another name in the netlist.
    fn commands_naming(&self, sheet: &Schematic, parts: &BTreeSet<String>) -> Vec<String> {
        let resolver = self.resolver();
        let commands = sheet
            .instances
            .iter()
            .filter(|inst| nets::role(inst, &resolver) == Some(SymbolRole::Ignored));
        let mut found = Vec::new();
        for inst in commands {
            let words = nets::words_of(inst);
            for part in parts {
                if words.contains(&part.to_ascii_lowercase()) {
                    let name = inst.instance_name().unwrap_or(&inst.symbol);
                    found.push(format!(
                        "{name} names {part}, which has another name in the netlist now"
                    ));
                }
            }
        }
        found
    }
}
