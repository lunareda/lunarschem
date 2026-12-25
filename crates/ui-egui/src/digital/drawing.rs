// SPDX-License-Identifier: GPL-3.0-or-later
//! A schematic drawn from the module in the editor.

use ferroschem_hdl::SymbolKind;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::components::toast::Severity;
use crate::digital::assist::byte_index;

impl FerroSchemUi {
    /// The module of the source `tab` that the cursor is in, or its first one.
    fn module_in_front(&self, tab: u64) -> Option<String> {
        self.module_at(tab, self.digital.selected.end)
    }

    /// The module of the source `tab` that has the character `index`, or its first one.
    pub(super) fn module_at(&self, tab: u64, index: usize) -> Option<String> {
        let file = self.source_file(tab)?;
        let at = byte_index(&file.text, index);
        let modules = || {
            let symbols = file.outline.symbols.iter();
            symbols.filter(|s| s.kind == SymbolKind::Module)
        };
        let here = modules().find(|m| m.span.0 <= at && at <= m.span.1);
        here.or_else(|| modules().next()).map(|m| m.name.clone())
    }

    /// The Verilog or VHDL source in front, when it has a module.
    pub(crate) fn front_module_source(&self) -> Option<u64> {
        let tab = self.front_source()?;
        let symbols = &self.source_file(tab)?.outline.symbols;
        let has = symbols.iter().any(|s| s.kind == SymbolKind::Module);
        has.then_some(tab)
    }

    /// Make a symbol of the module at the cursor and start to place it on the schematic.
    pub(crate) fn make_symbol_of_source(&mut self, tab: u64) {
        self.refresh_hdl_modules();
        self.digital.refresh_outlines();
        let Some(module) = self.module_in_front(tab) else {
            self.digital.editor_note = "There is no module here to make a symbol of".to_owned();
            return;
        };
        let known = self.digital.modules.iter().find(|m| m.name == module);
        if known.is_some_and(|m| m.testbench) {
            self.digital.editor_note =
                format!("{module} is a testbench. Put the cursor in the module it tests");
            return;
        }
        // A file that the project does not list is the only one that has the module.
        let own = known.is_none().then(|| self.source_file(tab)).flatten();
        let own = own.map(|file| file.path.clone());
        match self.make_symbol_from(&module, own.as_deref()) {
            Ok(done) => self.toasts.push(Severity::Success, done),
            Err(problem) => self.digital.editor_note = problem,
        }
    }

    /// Draw the module at the cursor as a schematic, in a tab of its own.
    pub fn draw_source(&mut self, tab: u64) {
        let Some(module) = self.module_in_front(tab) else {
            self.digital.editor_note = "There is no module here to draw".to_owned();
            return;
        };
        let params = json!({ "files": self.digital.files_param(), "module": module });
        let made = match self.session.execute("hdl.schematic.make", &params) {
            Ok(made) => made,
            Err(e) => {
                self.digital.editor_note = e.to_string();
                return;
            }
        };
        let name = made["file_name"].as_str().unwrap_or_default().to_owned();
        let text = made["fsch"].as_str().unwrap_or_default();
        if let Err(e) = self.open_document(&name, text, None) {
            self.digital.editor_note = e;
            return;
        }
        // It is in no file yet that could be opened again.
        self.recent_docs.retain(|entry| entry.id != name);
        let shown: Vec<&str> = made["only_shown"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part.as_str())
            .collect();
        if !shown.is_empty() {
            let text = format!(
                "{} can only be shown, so this schematic does not work like {module}",
                shown.join(", ")
            );
            self.toasts.push(Severity::Info, text);
        }
    }
}
