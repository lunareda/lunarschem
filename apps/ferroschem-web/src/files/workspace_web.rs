// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening a folder as the workspace in the browser.
//!
//! The browser reads the folder's files once, when it is picked: the workspace files, the
//! `xschemrc`, the designs and the libraries. Its PDK, libraries and simulation defaults
//! apply as on the desktop. Its `[tools]` table is not used, since the browser runs its
//! own simulator and starts no programs. Settings are read-only here: the browser cannot
//! write back into the folder.

use serde_json::{Map, Value, json};

use ferroschem_ui_egui::FerroSchemUi;

use crate::file_io::{WebPickedFile, is_schematic_filename};
use crate::files::library_web::{WebLibraryHost, normalize_rel_path, sanitize_bundle_name};

/// Settings files read from the picked folder (at any depth, so member workspaces load).
const SETTINGS_FILES: &[&str] = &[
    "ferroschem.toml",
    "ferroschem.yaml",
    "ferroschem.yml",
    "ferroschem.local.toml",
    "ferroschem.local.yaml",
    "ferroschem.local.yml",
    "xschemrc",
];

/// The picked folder's workspace root inside the browser, `/<folder name>`.
#[must_use]
pub fn workspace_root(bundle_name: &str) -> String {
    format!("/{}", sanitize_bundle_name(bundle_name))
}

/// Load the workspace from the files of the picked folder `bundle_name` into the active tab.
pub fn open_picked_workspace(
    ui: &mut FerroSchemUi,
    bundle_name: &str,
    files: &[WebPickedFile],
) -> Result<(), String> {
    let root = workspace_root(bundle_name);
    let mut texts = Map::new();
    let mut designs = Vec::new();
    for file in files {
        let rel = normalize_rel_path(&file.name);
        let base = rel.rsplit('/').next().unwrap_or(&rel);
        if SETTINGS_FILES.contains(&base) {
            let text =
                String::from_utf8(file.bytes.clone()).map_err(|_| format!("{rel} is not text"))?;
            texts.insert(format!("{root}/{rel}"), Value::String(text));
        } else if is_schematic_filename(&rel) {
            designs.push(rel);
        }
    }
    designs.sort();
    if ui.source_path.is_some() {
        ui.open_new_tab();
    }
    ui.session
        .execute(
            "workspace.load",
            &json!({ "root": root, "files": texts, "trust_tools": false }),
        )
        .map_err(|e| e.to_string())?;
    ui.workspace_opened(&root, designs);
    Ok(())
}

/// Open `id` when it names a design of the open browser workspace. `None` when it is not
/// one, so the caller treats it as an ordinary recent file.
pub fn open_workspace_design(
    ui: &mut FerroSchemUi,
    library: &WebLibraryHost,
    id: &str,
) -> Option<Result<(), String>> {
    let root = ui.workspace_ui.root.clone()?;
    let rel = id.strip_prefix(&root)?.strip_prefix('/')?;
    let bundle = root.trim_start_matches('/');
    let Some(text) = library.schematic_text(bundle, rel) else {
        return Some(Err(format!("{rel} was not read from the folder")));
    };
    let text = text.to_owned();
    let name = rel.rsplit('/').next().unwrap_or(rel).to_owned();
    Some(ui.open_document(&name, &text, None).map(|_| ()))
}

/// Search inside the picked folder's designs, as read when it was picked.
pub fn search_workspace(ui: &mut FerroSchemUi, library: &WebLibraryHost, query: &str) {
    let Some(root) = ui.workspace_ui.root.clone() else {
        return;
    };
    let bundle = root.trim_start_matches('/').to_owned();
    let files = ui.workspace_ui.files.clone();
    let found = ferroschem_ui_egui::search_texts(
        query,
        files
            .iter()
            .filter_map(|rel| Some((rel.as_str(), library.schematic_text(&bundle, rel)?))),
    );
    ui.set_workspace_search(found);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picked(name: &str, text: &str) -> WebPickedFile {
        WebPickedFile {
            name: name.to_owned(),
            bytes: text.as_bytes().to_vec(),
            handle_id: None,
            declared_size_bytes: None,
        }
    }

    #[test]
    fn a_picked_folder_opens_as_the_workspace() {
        let mut ui = FerroSchemUi::new();
        ui.env_status = ferroschem_ui_egui::HostEnvironmentStatus::web_initial();
        let files = vec![
            picked(
                "ferroschem.toml",
                "[pdk]\ncorner = \"ss\"\n[corners.ss]\ntemperature = \"125\"\n",
            ),
            picked("designs/amp.sch", "v {xschem version=3.4.5}\n"),
        ];
        let opened = open_picked_workspace(&mut ui, "amp project", &files);
        assert!(opened.is_ok(), "{opened:?}");
        let info = ui.session.workspace_info();
        assert_eq!(info["pdk"]["corner"], "ss");
        assert_eq!(ui.workspace_ui.files, vec!["designs/amp.sch".to_owned()]);
        // The browser starts no programs, so it never asks about tool paths.
        assert!(ui.workspace_ui.trust_prompt.is_none());
    }
}
