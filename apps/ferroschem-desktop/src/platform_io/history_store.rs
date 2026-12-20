// SPDX-License-Identifier: GPL-3.0-or-later
//! Undo histories kept per design file, beside the preferences and never in the
//! design folder (ADR 0035).
//!
//! One JSON file per design path holds what `edit.history.export` returned. The
//! engine checks on import that the design file is the text the history was
//! exported against, so a stale entry here can only be refused, never applied.

use std::fs;
use std::path::{Path, PathBuf};

use ferroschem_engine::text_fingerprint;
use ferroschem_files::write_file;
use ferroschem_ui_egui::FerroSchemUi;
use serde_json::{Value, json};

use super::design_files::read_bounded_bytes;

/// Folder of kept histories, next to the preferences file.
const STORE_DIR: &str = "history";
/// Kept histories beyond this many lose the least recently written ones.
const MAX_KEPT_FILES: usize = 256;
/// Largest kept history read back.
const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;
/// Version of the record around a history.
const RECORD_VERSION: u64 = 1;

/// The folder kept histories live in, for the preferences at `prefs_path`.
pub(crate) fn store_dir(prefs_path: &Path) -> Option<PathBuf> {
    prefs_path.parent().map(|dir| dir.join(STORE_DIR))
}

/// The file keeping the history of the design at `design_path`.
fn record_path(dir: &Path, design_path: &str) -> PathBuf {
    let name = text_fingerprint(design_path).replace(':', "-");
    dir.join(format!("{name}.json"))
}

/// Keep `history` for the design at `design_path`, or forget what is kept for it.
pub(crate) fn keep(dir: &Path, design_path: &str, history: Option<&Value>) -> Result<(), String> {
    let path = record_path(dir, design_path);
    let Some(history) = history else {
        return match fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("failed to remove {}: {err}", path.display()))
            }
            _ => Ok(()),
        };
    };
    fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    let record = json!({ "version": RECORD_VERSION, "path": design_path, "history": history });
    let text = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    write_file(&path, text.as_bytes())
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    prune(dir);
    Ok(())
}

/// The history kept for the design at `design_path`, if any reads back.
pub(crate) fn load(dir: &Path, design_path: &str) -> Option<Value> {
    let bytes = read_bounded_bytes(&record_path(dir, design_path), MAX_KEPT_BYTES).ok()?;
    let mut record: Value = serde_json::from_slice(&bytes).ok()?;
    let fits = record.get("version").and_then(Value::as_u64) == Some(RECORD_VERSION)
        && record.get("path").and_then(Value::as_str) == Some(design_path);
    fits.then(|| record.get_mut("history").map(Value::take))
        .flatten()
}

/// Delete every kept history. Returns how many went.
pub(crate) fn forget_all(dir: &Path) -> Result<usize, String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(0);
    };
    let mut removed = 0;
    for path in entries.flatten().map(|e| e.path()) {
        if is_record(&path) {
            fs::remove_file(&path)
                .map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Put the history kept for `tab_id`'s file, just opened from `path`, back.
pub(crate) fn deliver(ui: &mut FerroSchemUi, dir: &Path, tab_id: u64, path: &str) {
    if let Some(history) = load(dir, path) {
        // A history that no longer matches the file is left for the next save
        // or close to replace.
        let _ = ui.deliver_kept_history(tab_id, history);
    }
}

fn is_record(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "json")
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("fnv1a64-"))
}

/// Remove the least recently written records past [`MAX_KEPT_FILES`].
fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut records: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_record(p))
        .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    if records.len() <= MAX_KEPT_FILES {
        return;
    }
    records.sort();
    let excess = records.len() - MAX_KEPT_FILES;
    for (_, path) in records.into_iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}
