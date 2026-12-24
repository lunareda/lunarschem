// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading and writing the Digital panel's Verilog and VHDL files.
//!
//! A file inside the project folder is named by its path from there, as the
//! `[digital]` patterns and the simulators' messages name it; any other by its
//! file name.

use std::path::{Path, PathBuf};

use ferroschem_hdl::MAX_SOURCE_BYTES;
use ferroschem_hdl::native::collect_project_files;
use ferroschem_ui_egui::{FerroSchemUi, OpenedHdlFile};

use super::design_files::read_bounded_bytes;
use super::{FileDialogProvider, write_output_file};

/// `path` from `root`, with `/`, when it is inside `root`.
fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let root = ferroschem_files::real_path(root).ok()?;
    let path = ferroschem_files::real_path(path).ok()?;
    let rel = path.strip_prefix(&root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(crate) fn read_source(path: &Path) -> Result<String, String> {
    let bytes = read_bounded_bytes(path, MAX_SOURCE_BYTES)?;
    String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", path.display()))
}

/// Open the files the user picked.
pub(super) fn open_picked(ui: &mut FerroSchemUi, picked: &[PathBuf]) -> Result<(), String> {
    if picked.is_empty() {
        return Ok(());
    }
    let project = ui.project_folder().map(PathBuf::from);
    let mut files = Vec::new();
    for path in picked {
        let text = read_source(path)?;
        let name = project
            .as_deref()
            .and_then(|root| relative_to(root, path))
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .ok_or_else(|| format!("{} has no file name", path.display()))?;
        files.push(OpenedHdlFile {
            path: name,
            text,
            disk_path: Some(path.to_string_lossy().into_owned()),
        });
    }
    ui.deliver_hdl_files(files);
    Ok(())
}

/// Open the sources the project's `[digital]` patterns pick, with their headers.
pub(super) fn load_project(
    ui: &mut FerroSchemUi,
    dir: &Path,
    sources: &[String],
    include_dirs: &[String],
) -> Result<(), String> {
    let found =
        collect_project_files(dir, sources, include_dirs, &[]).map_err(|e| e.to_string())?;
    if found.sources.is_empty() {
        return Err("no file in the project matches the [digital] sources".to_owned());
    }
    let files = found
        .files
        .into_iter()
        .map(|f| OpenedHdlFile {
            disk_path: Some(dir.join(&f.path).to_string_lossy().into_owned()),
            path: f.path,
            text: f.text,
        })
        .collect();
    ui.deliver_hdl_files(files);
    Ok(())
}

/// Write a source where it came from, or where the user picks.
pub(super) fn save(
    ui: &mut FerroSchemUi,
    dialogs: &dyn FileDialogProvider,
    path: &str,
    disk_path: Option<String>,
    text: &str,
) -> Result<(), String> {
    let target = match disk_path {
        Some(p) => PathBuf::from(p),
        None => {
            let name = path.rsplit('/').next().unwrap_or(path);
            // The symbol of a block is saved the same way.
            let picked = if name.ends_with(".fsym") {
                dialogs.pick_save_file(name, true)
            } else {
                dialogs.pick_save_hdl(name)
            };
            match picked {
                Some(p) => p,
                None => return Ok(()),
            }
        }
    };
    write_output_file(&target, text.as_bytes())?;
    ui.mark_hdl_saved(path, Some(target.to_string_lossy().into_owned()), text);
    Ok(())
}
