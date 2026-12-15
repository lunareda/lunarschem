// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a runner's own files for its models, when its server cannot list
//! them (it is stopped, or it asks for a key FerroSchem does not have).
//!
//! A runner's settings file can hold secrets such as its API key. So the
//! settings file is parsed into a struct with **only** the fields used here
//! (the port and the model folders); every other value is skipped by the
//! parser and never kept. A file that does not parse gives `None`, never the
//! parser's message, because some parsers quote the offending line.
//!
//! The host does the file reads; this module only turns their text into data.

use serde::Deserialize;
use serde_json::Value;

use crate::limits::ModelLimits;

/// Largest settings or model-config file the host should read.
pub const MAX_RUNNER_FILE_BYTES: u64 = 256 * 1024;
/// Most model folders listed for one runner.
pub const MAX_FOLDER_MODELS: usize = 256;

/// Files the host should read for one runner's models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderLookup {
    pub runner_id: String,
    /// The runner's settings file (raw path from the data file), if it has one.
    pub settings_file: Option<String>,
    /// Model folders used when the settings file names none (raw paths).
    pub model_dirs: Vec<String>,
}

/// What the host found in one runner's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderModels {
    /// The port the runner's settings file names, when it is not the usual one.
    pub port: Option<u16>,
    /// Model names (folder names) with what each model's own config says.
    pub models: Vec<(String, ModelLimits)>,
}

/// The two things FerroSchem takes from a runner's settings file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunnerFileSettings {
    pub port: Option<u16>,
    /// Model folders, raw as written (may start with `~/`).
    pub model_dirs: Vec<String>,
}

// Only these fields are ever deserialised. Unknown keys (keys, tokens, anything
// else) are skipped by serde without being stored.
#[derive(Deserialize)]
struct SettingsFile {
    #[serde(default)]
    server: Option<ServerPart>,
    #[serde(default)]
    model: Option<ModelPart>,
}

#[derive(Deserialize)]
struct ServerPart {
    #[serde(default)]
    port: Option<Value>,
}

#[derive(Deserialize)]
struct ModelPart {
    #[serde(default)]
    model_dirs: Option<Value>,
    #[serde(default)]
    model_dir: Option<Value>,
}

/// The port and model folders from a runner's JSON settings file, or `None`
/// when the text is not such a file.
#[must_use]
pub fn parse_runner_settings(text: &str) -> Option<RunnerFileSettings> {
    settings_from(serde_json::from_str(text).ok()?)
}

/// [`parse_runner_settings`] straight from a reader, so the host never holds
/// the whole file (and whatever secrets it has) as one string.
#[must_use]
pub fn parse_runner_settings_from(reader: impl std::io::Read) -> Option<RunnerFileSettings> {
    settings_from(serde_json::from_reader(reader).ok()?)
}

fn settings_from(file: SettingsFile) -> Option<RunnerFileSettings> {
    let port = file
        .server
        .and_then(|s| s.port)
        .and_then(|v| v.as_u64())
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n != 0);
    let mut model_dirs = Vec::new();
    if let Some(model) = file.model {
        if let Some(Value::Array(dirs)) = model.model_dirs {
            model_dirs.extend(dirs.iter().filter_map(Value::as_str).map(str::to_owned));
        }
        if model_dirs.is_empty() {
            if let Some(Value::String(dir)) = model.model_dir {
                model_dirs.push(dir);
            }
        }
    }
    model_dirs.retain(|d| is_plain_path(d));
    model_dirs.truncate(16);
    Some(RunnerFileSettings { port, model_dirs })
}

fn is_plain_path(path: &str) -> bool {
    !path.trim().is_empty() && path.len() <= 1024 && !path.chars().any(char::is_control)
}

/// The keys a model's `config.json` uses for its context window, best first,
/// plus the nested parts some multimodal models keep their language model in.
#[derive(Deserialize)]
struct ModelConfigFile {
    #[serde(default)]
    max_position_embeddings: Option<Value>,
    #[serde(default)]
    max_seq_len: Option<Value>,
    #[serde(default)]
    max_seq_length: Option<Value>,
    #[serde(default)]
    seq_length: Option<Value>,
    #[serde(default)]
    n_positions: Option<Value>,
    #[serde(default)]
    text_config: Option<Box<ModelConfigFile>>,
    #[serde(default)]
    language_config: Option<Box<ModelConfigFile>>,
}

impl ModelConfigFile {
    fn context(&self) -> Option<u32> {
        let values = [
            &self.max_position_embeddings,
            &self.max_seq_len,
            &self.max_seq_length,
            &self.seq_length,
            &self.n_positions,
        ];
        values
            .iter()
            .filter_map(|v| v.as_ref().and_then(Value::as_u64))
            .find_map(|n| u32::try_from(n).ok())
            .or_else(|| self.text_config.as_ref().and_then(|c| c.context()))
            .or_else(|| self.language_config.as_ref().and_then(|c| c.context()))
    }
}

/// The context window a model folder's `config.json` declares, if any.
#[must_use]
pub fn parse_model_config(text: &str) -> ModelLimits {
    let context = serde_json::from_str::<ModelConfigFile>(text)
        .ok()
        .and_then(|c| c.context());
    ModelLimits {
        context_window: context,
        max_output: None,
    }
    .sane()
}

/// True when `name` can be shown as a model name taken from a folder name.
#[must_use]
pub fn is_model_folder_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.len() <= 256
        && !name.chars().any(char::is_control)
}
