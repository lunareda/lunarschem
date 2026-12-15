// SPDX-License-Identifier: GPL-3.0-or-later
//! Component model files for the Downloaded library: reading the file the
//! user picks, and keeping imported files next to the preferences so they
//! are there after a restart.
//!
//! The store is a folder, `downloaded-models/`, holding `index.json` and one
//! copy of each kept file. Nothing in it is ever run; the engine reads the
//! files again with its own limits each time they are loaded.

use std::fs;
use std::path::{Path, PathBuf};

use ferroschem_files::write_file;
use ferroschem_ui_egui::{FerroSchemUi, MAX_MODEL_PICK_BYTES, SavedModelImport};
use serde_json::{Value, json};

use super::design_files::read_bounded_bytes;

const STORE_DIR: &str = "downloaded-models";
const INDEX_FILE: &str = "index.json";
/// More kept files than this is a damaged index, not a library.
const MAX_KEPT: usize = 500;

/// The store beside `prefs_path`.
#[must_use]
pub(crate) fn store_dir(prefs_path: &Path) -> Option<PathBuf> {
    prefs_path.parent().map(|dir| dir.join(STORE_DIR))
}

/// Read the picked file and hand it to the import dialog.
pub(crate) fn open_picked(ui: &mut FerroSchemUi, path: &Path) -> Result<(), String> {
    let cap = usize::try_from(MAX_MODEL_PICK_BYTES).unwrap_or(usize::MAX);
    let bytes = read_bounded_bytes(path, cap)?;
    let name = path.file_name().map_or_else(
        || "model.lib".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| d.display().to_string());
    ui.deliver_model_file_from(&name, bytes, dir);
    Ok(())
}

/// A name for the stored copy that cannot leave the folder.
fn stored_name(index: usize, file_name: &str) -> String {
    let clean: String = file_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{index:03}-{}", clean.trim_start_matches('.'))
}

/// Replace what is kept with `models`.
pub(crate) fn store(dir: &Path, models: &[SavedModelImport]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let mut index = Vec::with_capacity(models.len());
    let mut keep = Vec::with_capacity(models.len());
    for (i, model) in models.iter().enumerate() {
        let name = stored_name(i, &model.file_name);
        write_file(&dir.join(&name), &model.bytes).map_err(|e| format!("write {name}: {e}"))?;
        index.push(json!({
            "library": model.library,
            "file_name": model.file_name,
            "stored_as": name,
            "options": model.options,
        }));
        keep.push(name);
    }
    let text = serde_json::to_vec_pretty(&json!({ "version": 1, "models": index }))
        .map_err(|e| format!("encode index: {e}"))?;
    write_file(&dir.join(INDEX_FILE), &text).map_err(|e| format!("write index: {e}"))?;
    // Copies of files no longer kept.
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != INDEX_FILE && !keep.contains(&name) && entry.path().is_file() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

/// What is kept, skipping anything damaged.
#[must_use]
pub(crate) fn load(dir: &Path) -> Vec<SavedModelImport> {
    let Ok(text) = fs::read(dir.join(INDEX_FILE)) else {
        return Vec::new();
    };
    let Ok(index) = serde_json::from_slice::<Value>(&text) else {
        return Vec::new();
    };
    let cap = usize::try_from(MAX_MODEL_PICK_BYTES).unwrap_or(usize::MAX);
    let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    index
        .get("models")
        .and_then(Value::as_array)
        .map(|models| {
            models
                .iter()
                .take(MAX_KEPT)
                .filter_map(|m| {
                    let stored = str_of(m, "stored_as")?;
                    // Only plain names written by `store`.
                    if stored.contains(['/', '\\']) || stored.starts_with('.') {
                        return None;
                    }
                    let bytes = read_bounded_bytes(&dir.join(&stored), cap).ok()?;
                    Some(SavedModelImport {
                        library: str_of(m, "library")?,
                        file_name: str_of(m, "file_name")?,
                        bytes,
                        options: str_of(m, "options").unwrap_or_else(|| "{}".to_owned()),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_models_come_back_and_old_copies_go() -> Result<(), String> {
        let root = std::env::temp_dir().join(format!("fs-models-{}", std::process::id()));
        let dir = root.join(STORE_DIR);
        let one = SavedModelImport {
            library: "amp".into(),
            file_name: "../evil name.lib".into(),
            bytes: b".model d1 d".to_vec(),
            options: r#"{"library":"amp"}"#.into(),
        };
        let two = SavedModelImport {
            library: "reg".into(),
            file_name: "reg.zip".into(),
            bytes: b"PK\x03\x04".to_vec(),
            options: "{}".into(),
        };
        store(&dir, &[one.clone(), two.clone()])?;
        assert_eq!(load(&dir), vec![one.clone(), two]);
        store(&dir, std::slice::from_ref(&one))?;
        assert_eq!(load(&dir), vec![one]);
        let files = fs::read_dir(&dir).map_err(|e| e.to_string())?.count();
        assert_eq!(files, 2, "index and one copy");
        let _ = fs::remove_dir_all(&root);
        Ok(())
    }
}
