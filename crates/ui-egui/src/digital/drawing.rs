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
        let file = self.source_file(tab)?;
        let at = byte_index(&file.text, self.digital.selected.end);
        let modules = || {
            let symbols = file.outline.symbols.iter();
            symbols.filter(|s| s.kind == SymbolKind::Module)
        };
        let here = modules().find(|m| m.span.0 <= at && at <= m.span.1);
        here.or_else(|| modules().next()).map(|m| m.name.clone())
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
