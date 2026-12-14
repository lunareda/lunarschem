// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a runner's model folders, for runners whose server cannot list
//! its models (stopped, or asking for a key FerroSchem does not have).
//!
//! Only three things are read: the port and the model folders from the
//! runner's settings file (parsed by the assistant crate into a struct with
//! just those fields, straight from the file), the names of the model
//! sub-folders, and each model's own `config.json` for its context window.
//! Nothing read here is logged, and a file that cannot be read is skipped
//! without a message.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;

use ferroschem_assistant::ModelLimits;
use ferroschem_assistant::local::{
    FolderLookup, FolderModels, MAX_FOLDER_MODELS, MAX_RUNNER_FILE_BYTES, is_model_folder_name,
    parse_model_config, parse_runner_settings_from,
};

use super::expand_path;

/// The marker file of a model folder.
const MODEL_CONFIG: &str = "config.json";

/// What each runner's files say, keyed by runner id. Runners whose files
/// give nothing are left out.
pub(super) fn read_folders(lookups: &[FolderLookup]) -> BTreeMap<String, FolderModels> {
    lookups
        .iter()
        .map(|lookup| (lookup.runner_id.clone(), read_one(lookup)))
        .filter(|(_, found)| found.port.is_some() || !found.models.is_empty())
        .collect()
}

fn read_one(lookup: &FolderLookup) -> FolderModels {
    let settings = lookup
        .settings_file
        .as_deref()
        .and_then(expand_path)
        .and_then(|path| File::open(path).ok())
        .and_then(|file| {
            parse_runner_settings_from(BufReader::new(file.take(MAX_RUNNER_FILE_BYTES)))
        })
        .unwrap_or_default();
    let dirs = if settings.model_dirs.is_empty() {
        lookup.model_dirs.clone()
    } else {
        settings.model_dirs
    };
    let mut models = Vec::new();
    for dir in dirs.iter().filter_map(|d| expand_path(d)) {
        list_models(&dir, &mut models);
    }
    FolderModels {
        port: settings.port,
        models,
    }
}

/// Add the models in `dir`: each sub-folder with a `config.json`, or one
/// level further down for a publisher folder holding model folders.
fn list_models(dir: &Path, out: &mut Vec<(String, ModelLimits)>) {
    for (name, path) in sub_folders(dir) {
        if out.len() >= MAX_FOLDER_MODELS {
            return;
        }
        if path.join(MODEL_CONFIG).is_file() {
            push_model(out, name, &path);
            continue;
        }
        for (child, child_path) in sub_folders(&path) {
            if out.len() >= MAX_FOLDER_MODELS {
                return;
            }
            if child_path.join(MODEL_CONFIG).is_file() {
                push_model(out, child, &child_path);
            }
        }
    }
}

fn push_model(out: &mut Vec<(String, ModelLimits)>, name: String, path: &Path) {
    if out.iter().any(|(n, _)| *n == name) {
        return;
    }
    let limits = read_small(&path.join(MODEL_CONFIG))
        .map(|text| parse_model_config(&text))
        .unwrap_or_default();
    out.push((name, limits));
}

/// Sub-folders of `dir` with names fit to show, sorted by name.
fn sub_folders(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()))
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            let path = e.path();
            (is_model_folder_name(&name) && path.is_dir()).then_some((name, path))
        })
        .take(4 * MAX_FOLDER_MODELS)
        .collect();
    out.sort();
    out
}

/// A model's small `config.json`; a missing, unreadable or oversized file is `None`.
fn read_small(path: &Path) -> Option<String> {
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(MAX_RUNNER_FILE_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    (u64::try_from(text.len()).ok()? < MAX_RUNNER_FILE_BYTES).then_some(text)
}
