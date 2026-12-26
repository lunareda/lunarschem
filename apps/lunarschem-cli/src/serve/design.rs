// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a design with the symbols, sheets and settings it needs, as the desktop app finds them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lunarschem_engine::Session;
use lunarschem_files::AssetSearch;
use lunarschem_script::{DEFAULT_DISCOVERY_MAX_DEPTH, NativeVfs, find_workspace_root};
use serde_json::{Value, json};

use super::ServeState;
use super::workspace_api::{shown, stamp};
use crate::assets::{MAX_AUTOLOAD_FILES, load_project_files, read_bounded_asset_file};

/// Most rounds of loading sheets that the sheets loaded before refer to.
const MAX_HIERARCHY_PASSES: usize = 16;

/// The design at `path`: its text, and what it refers to.
pub(super) fn read(state: &ServeState, path: &Path) -> Result<Value, String> {
    let text = read_bounded_asset_file(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the file has no name")?;
    let mut parts = Parts {
        session: Session::new(),
        search: AssetSearch::default(),
        seen: BTreeSet::new(),
        symbols: Vec::new(),
        sheets: Vec::new(),
        generators: Vec::new(),
    };
    parts
        .session
        .execute("doc.load", &json!({ "text": text, "name": name }))
        .map_err(|e| e.to_string())?;
    let folder = path.parent().unwrap_or(&state.root);
    let member = find_workspace_root(
        &folder.to_string_lossy(),
        &NativeVfs,
        DEFAULT_DISCOVERY_MAX_DEPTH,
    )
    .map(PathBuf::from)
    .filter(|root| root.starts_with(&state.root));
    let home = member.as_deref().unwrap_or(&state.root);
    match parts.session.open_workspace(home) {
        Ok(_) => parts.session.trust_workspace_tools(true),
        Err(_) => load_project_files(&mut parts.session, folder, None, None, false)?,
    }
    let mut library = parts.session.resolve_project_lib_dirs(folder);
    let folders = parts.session.workspace_folders();
    for dir in state
        .lib_dirs
        .iter()
        .cloned()
        .chain(folders.into_iter().map(PathBuf::from))
    {
        if dir.is_dir() && !library.contains(&dir) {
            library.push(dir);
        }
    }
    parts.search = AssetSearch::new(Some(folder), &library);
    parts.collect()?;

    Ok(json!({
        "path": shown(path),
        "name": name,
        "stamp": stamp(text.as_bytes()),
        "text": text,
        "symbols": parts.symbols,
        "sheets": parts.sheets,
        "generators": parts.generators,
        // A workspace of its own inside the one that is served has its own settings.
        "workspace": (home != state.root).then(|| json!({
            "root": shown(home),
            "settings": super::workspace_api::settings_of(home),
        })),
    }))
}

struct Parts {
    session: Session,
    search: AssetSearch,
    seen: BTreeSet<String>,
    symbols: Vec<Value>,
    sheets: Vec<Value>,
    generators: Vec<Value>,
}

impl Parts {
    fn collect(&mut self) -> Result<(), String> {
        let refs = self.ask("doc.referenced_symbols")?;
        self.add_symbols(&refs)?;
        for _ in 0..MAX_HIERARCHY_PASSES {
            let before = self.seen.len();
            let refs = self.ask("doc.subcircuit_refs")?;
            self.add_sheets(&refs["schematics"])?;
            self.add_symbols(&refs["symbols"])?;
            if self.seen.len() == before {
                break;
            }
        }
        Ok(())
    }

    fn ask(&mut self, command: &str) -> Result<Value, String> {
        self.session
            .execute(command, &Value::Null)
            .map_err(|e| e.to_string())
    }

    fn register(&mut self, command: &str, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute(command, &json!({ "name": name, "text": text }))
            .map(|_| ())
            .map_err(|e| format!("`{name}` does not read: {e}"))
    }

    /// The file `name` means, and its text, the first time it is asked for.
    fn find(&mut self, name: &str) -> Option<(PathBuf, String)> {
        if self.seen.len() >= MAX_AUTOLOAD_FILES || self.seen.contains(name) {
            return None;
        }
        let path = self
            .search
            .find_unless_builtin(name, lunarschem_engine::is_builtin_path)?;
        self.seen.insert(name.to_owned());
        let text = read_bounded_asset_file(&path).ok()?;
        Some((path, text))
    }

    fn add_symbols(&mut self, refs: &Value) -> Result<(), String> {
        for name in refs.as_array().into_iter().flatten() {
            let Some(name) = name.as_str() else {
                continue;
            };
            if let Some((script, _)) = lunarschem_engine::parse_generator_ref(name) {
                if let Some((_, text)) = self.find(&script) {
                    self.register("lib.register_generator", &script, &text)?;
                    self.generators
                        .push(json!({ "name": script, "text": text }));
                }
            } else if let Some((_, text)) = self.find(name) {
                self.register("lib.register_symbol", name, &text)?;
                self.symbols.push(json!({ "name": name, "text": text }));
            }
        }
        Ok(())
    }

    fn add_sheets(&mut self, refs: &Value) -> Result<(), String> {
        for names in refs.as_array().into_iter().flatten() {
            // The first name found is the sheet; the rest are other spellings.
            let names: Vec<&str> = names
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if names.iter().any(|name| self.seen.contains(*name)) {
                continue;
            }
            let found = names
                .into_iter()
                .find_map(|name| self.find(name).map(|file| (name, file)));
            let Some((name, (path, text))) = found else {
                continue;
            };
            self.register("lib.register_schematic", name, &text)?;
            self.sheets.push(json!({
                "name": name,
                "path": shown(&path),
                "stamp": stamp(text.as_bytes()),
                "text": text,
            }));
        }
        Ok(())
    }
}
