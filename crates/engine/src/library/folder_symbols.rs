// SPDX-License-Identifier: GPL-3.0-or-later
//! The symbols in the project's folders that no open design has loaded yet.
//!
//! The host reads them and hands them over: the catalog lists them, and one is loaded when it
//! is inspected or placed. They are only found by the exact name they are listed under, so a
//! file never stands in for a PDK part that has the same file name.

use std::collections::BTreeMap;

use lunarschem_core::{Document, Symbol};

use crate::Session;

impl Session {
    /// Replace the symbols found in the project's folders: the text of each file, by the name a
    /// sheet uses for it. One that cannot be read is left out; opening it says why.
    pub fn set_folder_symbols(&mut self, files: &BTreeMap<String, String>) {
        let symbols: BTreeMap<String, Symbol> = files
            .iter()
            .filter_map(|(name, text)| {
                let symbol = lunarschem_format::parse_symbol(text).ok()?;
                Some((name.clone(), symbol))
            })
            .collect();
        let mut changed = false;
        for (name, symbol) in &symbols {
            // One that was placed from here before follows its file.
            let held = self.folder_symbols.get(name);
            if held.is_some_and(|before| before != symbol)
                && self.external_symbols.contains_symbol_path(name)
            {
                self.external_symbols
                    .insert_symbol(name.clone(), symbol.clone());
                changed = true;
            }
        }
        self.folder_symbols = symbols;
        if changed {
            self.bump_revision();
        }
    }

    /// Load the project's symbol that is listed as `name`.
    pub(crate) fn load_folder_symbol(&mut self, name: &str) -> bool {
        let Some(symbol) = self.folder_symbols.get(name) else {
            return false;
        };
        self.external_symbols
            .insert_symbol(name.to_owned(), symbol.clone());
        true
    }

    /// Forget the loaded symbols that `gone` picks, whose files were renamed or deleted. One
    /// that a sheet of this design still uses stays, so that the sheet keeps its part.
    pub fn forget_symbols(&mut self, gone: impl Fn(&str) -> bool) {
        let names: Vec<String> = self
            .library
            .symbol_names()
            .into_iter()
            .filter(|name| gone(name) && !self.uses_symbol(name))
            .map(str::to_owned)
            .collect();
        for name in &names {
            self.library.remove_symbol(name);
        }
        if !names.is_empty() {
            self.bump_revision();
        }
    }

    /// Whether a sheet of this design may mean the symbol `name`: a sheet can name it by
    /// another path or with the other extension.
    fn uses_symbol(&self, name: &str) -> bool {
        let above = self.hierarchy_stack.iter().map(|level| &level.document);
        std::iter::once(&self.document)
            .chain(above)
            .filter_map(Document::as_schematic)
            .chain(self.library.schematics().map(|(_, sheet)| sheet))
            .flat_map(|sheet| &sheet.instances)
            .any(|part| stem(&part.symbol) == stem(name))
    }
}

fn stem(reference: &str) -> &str {
    let base = reference.rsplit(['/', '\\']).next().unwrap_or(reference);
    [".lsym", ".fsym", ".sym"]
        .iter()
        .find_map(|ext| base.strip_suffix(ext))
        .unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::EngineError;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn text(pins: usize) -> String {
        let pins: String = (0..pins)
            .map(|i| format!("B 5 -2.5 {i}0 2.5 {i}5 {{name=p{i} dir=in}}\n"))
            .collect();
        format!("v {{xschem version=3.4.8 file_version=1.2}}\nK {{type=subcircuit}}\n{pins}")
    }

    fn symbol(pins: usize) -> Result<Symbol, EngineError> {
        lunarschem_format::parse_symbol(&text(pins))
            .map_err(|e| EngineError::InvalidParams(e.to_string()))
    }

    fn listed(s: &mut Session) -> Result<Vec<String>, EngineError> {
        let list = s.execute("lib.list", &json!({ "library": "project" }))?;
        let items = list["items"].as_array().cloned().unwrap_or_default();
        Ok(items
            .iter()
            .filter_map(|item| item["id"].as_str().map(str::to_owned))
            .collect())
    }

    #[test]
    fn a_symbol_on_disk_is_listed_once_and_placed() -> TestResult {
        let mut s = Session::new();
        let revision = s.revision();
        s.set_folder_symbols(
            &[
                ("amp.lsym".to_owned(), text(2)),
                ("broken.lsym".to_owned(), "(nothing".to_owned()),
            ]
            .into(),
        );
        assert_eq!(s.revision(), revision, "listing changes no design");
        assert_eq!(listed(&mut s)?, ["amp.lsym"]);
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "amp.lsym", "x": 0, "y": 0, "name": "X1" }),
        )?;
        let info = s.execute("lib.inspect", &json!({ "id": "amp.lsym" }))?;
        assert_eq!(info["pin_count"], 2);
        s.library.insert_symbol("amp.lsym", symbol(3)?);
        assert_eq!(listed(&mut s)?, ["amp.lsym"]);
        let info = s.execute("lib.inspect", &json!({ "id": "amp.lsym" }))?;
        assert_eq!(info["pin_count"], 3, "the open one is newer than the file");
        Ok(())
    }

    #[test]
    fn a_placed_symbol_follows_its_file() -> TestResult {
        let mut s = Session::new();
        for pins in [2, 4] {
            s.set_folder_symbols(&[("amp.lsym".to_owned(), text(pins))].into());
            let info = s.execute("lib.inspect", &json!({ "id": "amp.lsym" }))?;
            assert_eq!(info["pin_count"], pins);
        }
        Ok(())
    }

    #[test]
    fn a_file_does_not_stand_in_for_a_part_of_the_same_name_elsewhere() -> TestResult {
        let mut s = Session::new();
        s.set_folder_symbols(&[("nfet.sym".to_owned(), text(1))].into());
        assert!(!s.ensure_symbol_loaded("some_pdk/nfet.sym"));
        assert!(!s.load_folder_symbol("some_pdk/nfet.sym"));
        Ok(())
    }

    #[test]
    fn a_renamed_symbol_goes_unless_a_sheet_uses_it() -> TestResult {
        let mut s = Session::new();
        s.library.insert_symbol("old.lsym", symbol(1)?);
        s.library.insert_symbol("used.lsym", symbol(1)?);
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "used.sym", "x": 0, "y": 0, "name": "X1" }),
        )?;
        s.forget_symbols(|_| true);
        assert_eq!(listed(&mut s)?, ["used.lsym"]);
        Ok(())
    }
}
