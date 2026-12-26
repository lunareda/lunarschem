// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening and attaching folders as multi-root workspaces in the browser.
//!
//! The browser reads the folder's files once, when it is picked: the workspace files, the
//! `xschemrc`, the designs and the libraries. Layouts and waveforms are large, so they are only
//! listed, and read when they are opened. Its PDK, libraries and simulation defaults
//! apply as on the desktop. Its `[tools]` table is not used, since the browser runs its
//! own simulator and starts no programs. Settings are read-only here: the browser cannot
//! write back into the folder.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use lunarschem_ui_egui::{LunarSchemUi, OpenedHdlFile};

use crate::file_io::{WebFileIoHost, WebPickedFile};
use crate::files::library_web::{WebLibraryHost, normalize_rel_path, sanitize_bundle_name};
use lunarschem_ui_egui::workspace::{SKIPPED_DIRS, WorkspaceFileKind};

/// Settings files read from the picked folder (at any depth, so member workspaces load).
const SETTINGS_FILES: &[&str] = &[
    "lunarschem.toml",
    "lunarschem.yaml",
    "lunarschem.yml",
    "ferroschem.toml",
    "lunarschem.local.toml",
    "lunarschem.local.yaml",
    "lunarschem.local.yml",
    "ferroschem.local.toml",
    "xschemrc",
];

/// What the folder picker does with one file of the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum FolderFileUse {
    Skip = 0,
    Read = 1,
    /// Shown in the explorer, and read when it is opened.
    List = 2,
}

/// What to do with file `rel` of a folder picked as a workspace.
#[must_use]
pub fn workspace_file_use(rel: &str) -> FolderFileUse {
    let rel = normalize_rel_path(rel);
    let (dirs, base) = rel.rsplit_once('/').unwrap_or(("", &rel));
    if SETTINGS_FILES.contains(&base) {
        return FolderFileUse::Read;
    }
    let kind = WorkspaceFileKind::classify(&rel);
    let output = dirs.split('/').any(|dir| SKIPPED_DIRS.contains(&dir));
    match kind {
        WorkspaceFileKind::Config | WorkspaceFileKind::Other => FolderFileUse::Skip,
        WorkspaceFileKind::Hdl | WorkspaceFileKind::Layout | WorkspaceFileKind::Waveform
            if output =>
        {
            FolderFileUse::Skip
        }
        WorkspaceFileKind::Layout | WorkspaceFileKind::Waveform => FolderFileUse::List,
        _ => FolderFileUse::Read,
    }
}

struct CollectedWorkspace {
    texts: Map<String, Value>,
    entries: Vec<String>,
    dirs: Vec<String>,
}

fn collect_entries_and_dirs(
    root: &str,
    files: &[WebPickedFile],
    extra_dirs: &[String],
) -> Result<CollectedWorkspace, String> {
    let mut texts = Map::new();
    let mut entries = Vec::new();
    let mut dir_set: BTreeSet<String> = BTreeSet::new();
    for d in extra_dirs {
        let norm = normalize_rel_path(d);
        if !norm.is_empty() {
            add_parent_dirs(&norm, &mut dir_set);
            dir_set.insert(norm);
        }
    }
    for file in files {
        let rel = normalize_rel_path(&file.name);
        if rel.is_empty() {
            continue;
        }
        add_parent_dirs(&rel, &mut dir_set);
        let base = rel.rsplit('/').next().unwrap_or(&rel);
        if SETTINGS_FILES.contains(&base) {
            let text =
                String::from_utf8(file.bytes.clone()).map_err(|_| format!("{rel} is not text"))?;
            texts.insert(format!("{root}/{rel}"), Value::String(text));
        } else if workspace_file_use(&rel) != FolderFileUse::Skip {
            entries.push(rel);
        }
    }
    entries.sort();
    entries.dedup();
    Ok(CollectedWorkspace {
        texts,
        entries,
        dirs: dir_set.into_iter().collect(),
    })
}

fn add_parent_dirs(rel: &str, dir_set: &mut BTreeSet<String>) {
    let mut parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 1 {
        return;
    }
    parts.pop();
    let mut acc = String::new();
    for part in parts {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(part);
        dir_set.insert(acc.clone());
    }
}

/// The picked folder's workspace root inside the browser, `/<folder name>`.
#[must_use]
pub fn workspace_root(bundle_name: &str) -> String {
    format!("/{}", sanitize_bundle_name(bundle_name))
}

/// Load the workspace from the files of the picked folder `bundle_name` into the active tab.
pub fn open_picked_workspace(
    ui: &mut LunarSchemUi,
    bundle_name: &str,
    files: &[WebPickedFile],
) -> Result<(), String> {
    open_picked_workspace_with_dirs(ui, bundle_name, files, &[])
}

fn open_picked_workspace_with_dirs(
    ui: &mut LunarSchemUi,
    bundle_name: &str,
    files: &[WebPickedFile],
    extra_dirs: &[String],
) -> Result<(), String> {
    let root = workspace_root(bundle_name);
    let collected = collect_entries_and_dirs(&root, files, extra_dirs)?;
    if ui.source_path.is_some() {
        ui.open_new_tab();
    }
    ui.session
        .execute(
            "workspace.load",
            &json!({ "root": root, "files": collected.texts, "trust_tools": false }),
        )
        .map_err(|e| e.to_string())?;
    ui.workspace_opened_with_dirs(&root, collected.entries, collected.dirs);
    Ok(())
}

/// Attach a picked folder as an additional multi-root folder in the Explorer.
pub fn attach_picked_workspace(
    ui: &mut LunarSchemUi,
    bundle_name: &str,
    files: &[WebPickedFile],
) -> Result<(), String> {
    attach_picked_workspace_with_dirs(ui, bundle_name, files, &[])
}

fn attach_picked_workspace_with_dirs(
    ui: &mut LunarSchemUi,
    bundle_name: &str,
    files: &[WebPickedFile],
    extra_dirs: &[String],
) -> Result<(), String> {
    let root = workspace_root(bundle_name);
    let collected = collect_entries_and_dirs(&root, files, extra_dirs)?;
    ui.attach_workspace_folder(root, collected.entries, collected.dirs);
    Ok(())
}

/// Seed a workspace directly from a bridge JSON map (used by `open_workspace_bundle`).
pub fn open_workspace_bundle(
    ui: &mut LunarSchemUi,
    library: &mut WebLibraryHost,
    bundle_name: &str,
    files: &BTreeMap<String, String>,
    extra_dirs: &[String],
) -> Result<(), String> {
    let picked = to_picked_files(files);
    open_picked_workspace_with_dirs(ui, bundle_name, &picked, extra_dirs)?;
    let _ = library.ingest_library_files(ui, bundle_name.to_owned(), picked);
    Ok(())
}

/// Attach a secondary workspace folder directly from a bridge JSON map.
pub fn attach_workspace_bundle(
    ui: &mut LunarSchemUi,
    library: &mut WebLibraryHost,
    bundle_name: &str,
    files: &BTreeMap<String, String>,
    extra_dirs: &[String],
) -> Result<(), String> {
    let picked = to_picked_files(files);
    attach_picked_workspace_with_dirs(ui, bundle_name, &picked, extra_dirs)?;
    let _ = library.ingest_library_files(ui, bundle_name.to_owned(), picked);
    Ok(())
}

fn to_picked_files(files: &BTreeMap<String, String>) -> Vec<WebPickedFile> {
    files
        .iter()
        .map(|(name, text)| WebPickedFile {
            name: name.clone(),
            bytes: text.as_bytes().to_vec(),
            handle_id: None,
            declared_size_bytes: None,
        })
        .collect()
}

/// Open `id` when it names a file of the open browser workspace or an attached folder. One that was
/// not read with the folder is asked for through `file_host` and opens when it arrives.
/// `None` when it is not one, so the caller treats it as an ordinary recent file.
pub fn open_workspace_design(
    ui: &mut LunarSchemUi,
    library: &WebLibraryHost,
    file_host: &WebFileIoHost,
    id: &str,
) -> Option<Result<(), String>> {
    let mut roots: Vec<String> = ui.workspace_ui.root.iter().cloned().collect();
    roots.extend(ui.workspace_ui.extra_folders.iter().map(|e| e.root.clone()));
    for root in roots {
        let Some(rel) = id.strip_prefix(&root).and_then(|s| s.strip_prefix('/')) else {
            continue;
        };
        if WorkspaceFileKind::classify(rel) == WorkspaceFileKind::Config {
            return None;
        }
        let bundle = root.trim_start_matches('/');
        let Some(text) = library.design_text(bundle, rel) else {
            file_host.dispatch_open_folder_file(bundle, rel);
            return Some(Ok(()));
        };
        let text = text.to_owned();
        if !matches!(
            WorkspaceFileKind::classify(rel),
            WorkspaceFileKind::Schematic | WorkspaceFileKind::Symbol
        ) {
            ui.deliver_hdl_files(vec![OpenedHdlFile {
                path: rel.to_owned(),
                text,
                disk_path: None,
            }]);
            return Some(Ok(()));
        }
        let name = rel.rsplit('/').next().unwrap_or(rel).to_owned();
        return Some(
            ui.open_document(&name, &text, Some(id.to_owned()))
                .map(|_| ()),
        );
    }
    None
}

/// Search inside the picked folder's designs, as read when it was picked.
pub fn search_workspace(ui: &mut LunarSchemUi, library: &WebLibraryHost, query: &str) {
    let Some(root) = ui.workspace_ui.root.clone() else {
        return;
    };
    let bundle = root.trim_start_matches('/').to_owned();
    let files = ui.workspace_ui.files.clone();
    let found = lunarschem_ui_egui::search_texts(
        query,
        files
            .iter()
            .filter_map(|rel| Some((rel.as_str(), library.design_text(&bundle, rel)?))),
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
        let mut ui = LunarSchemUi::new();
        ui.env_status = lunarschem_ui_egui::HostEnvironmentStatus::web_initial();
        let files = vec![
            picked(
                "lunarschem.toml",
                "[pdk]\ncorner = \"ss\"\n[corners.ss]\ntemperature = \"125\"\n",
            ),
            picked("designs/amp.sch", "v {xschem version=3.4.5}\n"),
        ];
        let opened = open_picked_workspace(&mut ui, "amp project", &files);
        assert!(opened.is_ok(), "{opened:?}");
        let info = ui.session.workspace_info();
        assert_eq!(info["pdk"]["corner"], "ss");
        assert_eq!(ui.workspace_ui.files, vec!["designs/amp.sch".to_owned()]);
        assert_eq!(ui.workspace_ui.dirs, vec!["designs".to_owned()]);
        // The browser starts no programs, so it never asks about tool paths.
        assert!(ui.workspace_ui.trust_prompt.is_none());
    }

    /// The workspace listed Verilog and VHDL files, and a click on one only gave an error.
    #[test]
    fn a_verilog_or_vhdl_file_of_the_folder_opens_in_digital_sources() {
        let mut ui = LunarSchemUi::new();
        let mut library = WebLibraryHost::default();
        let files = BTreeMap::from([("rtl/counter.vhd".to_owned(), "entity counter".to_owned())]);
        assert!(open_workspace_bundle(&mut ui, &mut library, "chip", &files, &[]).is_ok());
        let opened = open_workspace_design(
            &mut ui,
            &library,
            &WebFileIoHost::new(),
            "/chip/rtl/counter.vhd",
        );
        assert_eq!(opened, Some(Ok(())));
        let shown = ui.digital.active_file();
        assert_eq!(shown.map(|f| f.text.as_str()), Some("entity counter"));
    }

    /// The folder picker had its own list of endings, without Verilog and layouts, so a digital
    /// project opened as an empty workspace.
    #[test]
    fn a_picked_folder_shows_its_verilog_and_layouts() {
        assert_eq!(workspace_file_use("rtl/pwm.v"), FolderFileUse::Read);
        assert_eq!(workspace_file_use("layout/pwm.gds"), FolderFileUse::List);
        assert_eq!(
            workspace_file_use("simulations/tb.vcd"),
            FolderFileUse::Skip
        );
        assert_eq!(
            workspace_file_use("ferroschem.local.toml"),
            FolderFileUse::Read
        );

        let mut ui = LunarSchemUi::new();
        let mut library = WebLibraryHost::default();
        let files = BTreeMap::from([
            ("rtl/pwm.v".to_owned(), "module pwm; endmodule".to_owned()),
            ("layout/pwm.gds".to_owned(), String::new()),
        ]);
        assert!(open_workspace_bundle(&mut ui, &mut library, "chip", &files, &[]).is_ok());
        assert_eq!(ui.workspace_ui.files, ["layout/pwm.gds", "rtl/pwm.v"]);

        // The layout was only listed: opening it asks the page for its bytes.
        let host = WebFileIoHost::with_dispatcher(|action, channel| {
            if let crate::file_io::WebFileAction::OpenFolderFile { folder, rel_path } = action {
                channel.push_event(crate::file_io::WebFileEvent::Error(format!(
                    "{folder}:{rel_path}"
                )));
            }
        });
        let opened = open_workspace_design(&mut ui, &library, &host, "/chip/layout/pwm.gds");
        assert_eq!(opened, Some(Ok(())));
        assert_eq!(
            host.channel().drain_events(),
            [crate::file_io::WebFileEvent::Error(
                "chip:layout/pwm.gds".to_owned()
            )]
        );
    }
}
