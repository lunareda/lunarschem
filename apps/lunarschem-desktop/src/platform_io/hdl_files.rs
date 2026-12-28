// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading and writing the Digital panel's Verilog and VHDL files.
//!
//! A file inside the project folder is named by its path from there, as the
//! `[digital]` patterns and the simulators' messages name it; any other by its
//! file name.

use std::path::{Path, PathBuf};

use lunarschem_hdl::MAX_SOURCE_BYTES;
use lunarschem_hdl::native::collect_project_files;
use lunarschem_ui_egui::{LunarSchemUi, OpenedHdlFile};

use super::design_files::read_bounded_bytes;
use super::{workspace_files, write_output_file};

/// `path` from `root`, with `/`, when it is inside `root`.
fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let root = lunarschem_files::real_path(root).ok()?;
    let path = lunarschem_files::real_path(path).ok()?;
    let rel = path.strip_prefix(&root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The file that the project calls `rel`, written as this system writes paths: Windows takes a `/` too, but
/// then one file would have two names, and be listed twice.
fn inside(dir: &Path, rel: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    path.extend(rel.split('/'));
    path
}

pub(crate) fn read_source(path: &Path) -> Result<String, String> {
    let bytes = read_bounded_bytes(path, MAX_SOURCE_BYTES)?;
    String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", path.display()))
}

/// `path` as the project names it: from the project folder, or by its file name outside of one.
fn project_name(ui: &LunarSchemUi, path: &Path) -> Result<String, String> {
    ui.session
        .digital_folder()
        .and_then(|root| relative_to(Path::new(&root), path))
        .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .ok_or_else(|| format!("{} has no file name", path.display()))
}

/// Open the files the user picked.
pub(super) fn open_picked(ui: &mut LunarSchemUi, picked: &[PathBuf]) -> Result<(), String> {
    if picked.is_empty() {
        return Ok(());
    }
    let mut files = Vec::new();
    for path in picked {
        // As the project's own sources are named, so that one file is not listed twice.
        let path = &lunarschem_files::real_path(path).unwrap_or_else(|_| path.clone());
        let text = read_source(path)?;
        let name = project_name(ui, path)?;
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
    ui: &mut LunarSchemUi,
    dir: &Path,
    sources: &[String],
    include_dirs: &[String],
) -> Result<(), String> {
    let dir = &lunarschem_files::real_path(dir).unwrap_or_else(|_| dir.to_path_buf());
    let found =
        collect_project_files(dir, sources, include_dirs, &[]).map_err(|e| e.to_string())?;
    if found.sources.is_empty() {
        return Err(format!(
            "no file in {} matches the [digital] sources: {}",
            dir.display(),
            sources.join(", ")
        ));
    }
    let files = found
        .files
        .into_iter()
        .map(|f| OpenedHdlFile {
            disk_path: Some(inside(dir, &f.path).to_string_lossy().into_owned()),
            path: f.path,
            text: f.text,
        })
        .collect();
    ui.deliver_hdl_project(files);
    Ok(())
}

/// Write a source to `path`, and name it in the project by where it is now.
pub(super) fn save_source(
    ui: &mut LunarSchemUi,
    tab_id: u64,
    save_id: u64,
    path: &Path,
    text: &str,
) -> Result<(), String> {
    write_output_file(path, text.as_bytes())?;
    let path = &lunarschem_files::real_path(path).unwrap_or_else(|_| path.to_path_buf());
    let name = project_name(ui, path)?;
    ui.finish_source_save(tab_id, save_id, &name, &path.to_string_lossy());
    workspace_files::refresh_if_inside_workspace(ui, path);
    Ok(())
}
