// SPDX-License-Identifier: GPL-3.0-or-later
//! Planning the look-up for local tools and turning the host's answers into
//! one [`LocalDetection`] the settings panel can show.
//!
//! The split keeps this crate free of I/O (it builds for `wasm32`): the host
//! runs each [`RunnerProbe`] (one `GET` on `127.0.0.1`) and each
//! [`ProgramLookup`] (file checks, never running anything), then passes the
//! raw answers to [`LocalCatalog::assemble`].

use std::collections::BTreeMap;

use serde_json::Value;

use super::files::{FolderLookup, FolderModels};
use super::{AssistantSpec, LocalCatalog, RunnerSpec, Runs, local_runner_config};
use crate::config::AssistantConfig;
use crate::limits::ModelLimits;

/// Most models listed for one runner; the rest are dropped.
const MAX_MODELS: usize = 256;
/// Longest model id kept; longer ones are dropped as hostile.
const MAX_MODEL_ID_LEN: usize = 256;
/// Suffix of a [`ProgramLookup::key`] that looks for an assistant's main program.
pub const MAIN_PROGRAM_KEY_SUFFIX: &str = "#main";
/// Suffix of a [`RunnerProbe::runner_id`] that asks a runner's details path.
pub const DETAILS_PROBE_SUFFIX: &str = "#details";

/// One `GET` the host should send to see whether a runner is serving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerProbe {
    /// The runner's id, or id + [`DETAILS_PROBE_SUFFIX`] for its details path.
    /// The host files the answer under this key.
    pub runner_id: String,
    /// Always `http://127.0.0.1:<port>/...`.
    pub url: String,
}

/// Program files the host should look for, by name on the `PATH` and at fixed paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramLookup {
    /// Tool id, or tool id + [`MAIN_PROGRAM_KEY_SUFFIX`] for an adapter's main program.
    pub key: String,
    pub programs: Vec<String>,
    /// Raw paths from the data file (`~/` and `{ENV}` not yet expanded).
    pub paths: Vec<String>,
}

/// What came back from one [`RunnerProbe`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeAnswer {
    /// Nothing listening, refused, or timed out.
    NoAnswer,
    Answered {
        status: u16,
        body: String,
    },
}

/// Paths the host found, keyed by [`ProgramLookup::key`].
pub type FoundPaths = BTreeMap<String, String>;

/// One model a runner offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModel {
    pub id: String,
    /// The runner sends this model's requests to its own online servers.
    pub online: bool,
    /// What the runner (or the model's own files) said about its limits.
    pub limits: ModelLimits,
}

/// How a runner looked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerStatus {
    /// Serving, with at least one model.
    Ready,
    /// Serving, but no model is loaded or downloaded.
    NoModels,
    /// Serving, but it asks for an API key (one set in the runner itself).
    NeedsKey,
    /// Something answers on the port, but not with a model list.
    Unrecognized,
    /// Installed, but its server is not running.
    NotRunning,
    NotFound,
}

/// One runner's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerState {
    pub id: String,
    pub name: String,
    pub status: RunnerStatus,
    /// Its program or app was found on this machine (always false in the browser).
    pub installed: bool,
    pub models: Vec<LocalModel>,
    pub endpoint: String,
    pub start_hint: Option<String>,
}

impl RunnerState {
    /// Assistant settings that send chats to `model` on this runner, keeping
    /// everything else in `base` and using the empty local key slot.
    #[must_use]
    pub fn config_for(&self, model: &str, base: &AssistantConfig) -> AssistantConfig {
        local_runner_config(&self.endpoint, model, base)
    }
}

/// How a coding assistant looked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssistantFound {
    /// Ready to start from this program file.
    Ready {
        program_path: String,
    },
    /// The assistant is installed but its protocol adapter is not.
    NeedsAdapter {
        install_hint: String,
    },
    NotFound,
}

/// One coding assistant's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantState {
    pub id: String,
    pub name: String,
    pub runs: Runs,
    pub found: AssistantFound,
}

/// Everything one look-up found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalDetection {
    pub runners: Vec<RunnerState>,
    pub assistants: Vec<AssistantState>,
}

impl LocalDetection {
    /// Runners the user can pick now.
    pub fn ready_runners(&self) -> impl Iterator<Item = &RunnerState> {
        self.runners
            .iter()
            .filter(|r| r.status == RunnerStatus::Ready)
    }
}

impl LocalCatalog {
    /// The `GET`s to send for every runner that exists on `os`: its model
    /// list, and its details path when it has one.
    #[must_use]
    pub fn runner_probes(&self, os: &str) -> Vec<RunnerProbe> {
        self.runner_probes_at(os, &BTreeMap::new())
    }

    /// [`Self::runner_probes`], with runners whose files named another port
    /// (`folders`, from [`Self::folder_lookups`]) probed there.
    #[must_use]
    pub fn runner_probes_at(
        &self,
        os: &str,
        folders: &BTreeMap<String, FolderModels>,
    ) -> Vec<RunnerProbe> {
        let mut out = Vec::new();
        for r in self.runners.iter().filter(|r| r.runs_on(os)) {
            let base = r.base_url_at(port_of(r, folders));
            out.push(RunnerProbe {
                runner_id: r.id.clone(),
                url: format!("{base}{}", r.models_path),
            });
            if let Some(details) = &r.details_path {
                out.push(RunnerProbe {
                    runner_id: format!("{}{DETAILS_PROBE_SUFFIX}", r.id),
                    url: format!("{base}{details}"),
                });
            }
        }
        out
    }

    /// The files to read for runners that keep their models in folders.
    #[must_use]
    pub fn folder_lookups(&self, os: &str) -> Vec<FolderLookup> {
        self.runners
            .iter()
            .filter(|r| r.runs_on(os))
            .filter(|r| r.settings_file.is_some() || !r.model_dirs.is_empty())
            .map(|r| FolderLookup {
                runner_id: r.id.clone(),
                settings_file: r.settings_file.clone(),
                model_dirs: r.model_dirs.clone(),
            })
            .collect()
    }

    /// The program files to look for on `os`.
    #[must_use]
    pub fn program_lookups(&self, os: &str) -> Vec<ProgramLookup> {
        let mut out: Vec<ProgramLookup> = self
            .runners
            .iter()
            .filter(|r| r.runs_on(os))
            .map(|r| ProgramLookup {
                key: r.id.clone(),
                programs: r.programs.clone(),
                paths: r.install_paths.clone(),
            })
            .collect();
        for a in &self.assistants {
            out.push(ProgramLookup {
                key: a.id.clone(),
                programs: vec![a.program.clone()],
                paths: a.install_paths.clone(),
            });
            if let Some(main) = &a.main_program {
                out.push(ProgramLookup {
                    key: format!("{}{MAIN_PROGRAM_KEY_SUFFIX}", a.id),
                    programs: vec![main.clone()],
                    paths: a.main_install_paths.clone(),
                });
            }
        }
        out
    }

    /// Combine the host's answers into one result. Runners the host did not
    /// probe (another OS) are left out; a missing answer counts as no answer.
    #[must_use]
    pub fn assemble(
        &self,
        os: &str,
        answers: &BTreeMap<String, ProbeAnswer>,
        found: &FoundPaths,
    ) -> LocalDetection {
        self.assemble_with(os, answers, found, &BTreeMap::new())
    }

    /// [`Self::assemble`] with what the host found in runners' own files.
    #[must_use]
    pub fn assemble_with(
        &self,
        os: &str,
        answers: &BTreeMap<String, ProbeAnswer>,
        found: &FoundPaths,
        folders: &BTreeMap<String, FolderModels>,
    ) -> LocalDetection {
        let runners = self
            .runners
            .iter()
            .filter(|r| r.runs_on(os))
            .map(|spec| {
                let details = answers.get(&format!("{}{DETAILS_PROBE_SUFFIX}", spec.id));
                let mut state = runner_state(
                    spec,
                    answers.get(&spec.id),
                    found.contains_key(&spec.id),
                    port_of(spec, folders),
                );
                add_limits(&mut state, details, folders.get(&spec.id), spec);
                state
            })
            .collect();
        let assistants = self
            .assistants
            .iter()
            .map(|spec| assistant_state(spec, found))
            .collect();
        LocalDetection {
            runners,
            assistants,
        }
    }
}

fn port_of(spec: &RunnerSpec, folders: &BTreeMap<String, FolderModels>) -> u16 {
    folders
        .get(&spec.id)
        .and_then(|f| f.port)
        .unwrap_or(spec.port)
}

fn runner_state(
    spec: &RunnerSpec,
    answer: Option<&ProbeAnswer>,
    installed: bool,
    port: u16,
) -> RunnerState {
    let mut models = Vec::new();
    let status = match answer {
        Some(ProbeAnswer::Answered { status, body }) => match *status {
            200..=299 => match parse_model_entries(body) {
                Some(entries) if entries.is_empty() => RunnerStatus::NoModels,
                Some(entries) => {
                    models = entries
                        .into_iter()
                        .map(|(id, limits)| LocalModel {
                            online: spec.is_online_model(&id),
                            id,
                            limits,
                        })
                        .collect();
                    RunnerStatus::Ready
                }
                None => RunnerStatus::Unrecognized,
            },
            401 | 403 => RunnerStatus::NeedsKey,
            _ => RunnerStatus::Unrecognized,
        },
        Some(ProbeAnswer::NoAnswer) | None if installed => RunnerStatus::NotRunning,
        Some(ProbeAnswer::NoAnswer) | None => RunnerStatus::NotFound,
    };
    // Some ports are shared by more than one runner: an odd answer from a
    // runner that is not installed is someone else's server.
    let status = match status {
        RunnerStatus::Unrecognized if !installed => RunnerStatus::NotFound,
        other => other,
    };
    RunnerState {
        id: spec.id.clone(),
        name: spec.name.clone(),
        status,
        installed,
        models,
        endpoint: spec.chat_url_at(port),
        start_hint: spec.start_hint.clone(),
    }
}

/// Fill in limits the model list left out, from the runner's details path and
/// the models' own files. When the runner asks for a key FerroSchem does not
/// have, or is not running, the models found in its folders are listed.
fn add_limits(
    state: &mut RunnerState,
    details: Option<&ProbeAnswer>,
    folder: Option<&FolderModels>,
    spec: &RunnerSpec,
) {
    let mut known: BTreeMap<String, ModelLimits> = BTreeMap::new();
    if let Some(ProbeAnswer::Answered { status, body }) = details {
        if (200..300).contains(status) {
            for (id, limits) in parse_model_entries(body).unwrap_or_default() {
                known.insert(id, limits);
            }
        }
    }
    if let Some(folder) = folder {
        for (id, limits) in &folder.models {
            let entry = known.entry(id.clone()).or_default();
            *entry = entry.or(*limits);
        }
    }
    let lacks_list = matches!(
        state.status,
        RunnerStatus::NeedsKey | RunnerStatus::NotRunning
    );
    if lacks_list && state.models.is_empty() {
        if let Some(folder) = folder {
            state.models = folder
                .models
                .iter()
                .map(|(id, _)| LocalModel {
                    online: spec.is_online_model(id),
                    id: id.clone(),
                    limits: ModelLimits::default(),
                })
                .collect();
        }
    }
    for model in &mut state.models {
        if let Some(extra) = known.get(&model.id).or_else(|| {
            // Folder names drop the publisher part a runner may put in front.
            let leaf = model.id.rsplit('/').next().unwrap_or(&model.id);
            known.get(leaf)
        }) {
            model.limits = model.limits.or(*extra);
        }
    }
}

fn assistant_state(spec: &AssistantSpec, found: &FoundPaths) -> AssistantState {
    let found_state = if let Some(path) = found.get(&spec.id) {
        AssistantFound::Ready {
            program_path: path.clone(),
        }
    } else if found.contains_key(&format!("{}{MAIN_PROGRAM_KEY_SUFFIX}", spec.id)) {
        AssistantFound::NeedsAdapter {
            install_hint: spec.install_hint.clone().unwrap_or_default(),
        }
    } else {
        AssistantFound::NotFound
    };
    AssistantState {
        id: spec.id.clone(),
        name: spec.name.clone(),
        runs: spec.runs,
        found: found_state,
    }
}

/// Model ids from a runner's model list, or `None` when `body` is not one.
/// See [`parse_model_entries`] for the shapes accepted.
#[must_use]
pub fn parse_model_list(body: &str) -> Option<Vec<String>> {
    parse_model_entries(body).map(|entries| entries.into_iter().map(|(id, _)| id).collect())
}

/// Fields that give a model's context window, best first (the size it is
/// loaded with before the size it was trained for).
const CONTEXT_FIELDS: [&[&str]; 9] = [
    &["max_model_len"],
    &["loaded_context_length"],
    &["context_length"],
    &["context_window"],
    &["max_context_length"],
    &["max_input_tokens"],
    &["meta", "n_ctx"],
    &["meta", "n_ctx_train"],
    &["top_provider", "context_length"],
];

/// Fields that give a model's longest answer.
const OUTPUT_FIELDS: [&[&str]; 4] = [
    &["max_output_tokens"],
    &["max_completion_tokens"],
    &["max_tokens"],
    &["top_provider", "max_completion_tokens"],
];

/// Model ids and any limits they carry, from a runner's model list, or `None`
/// when `body` is not one.
///
/// Accepts the chat-completions shape (`{"data": [{"id": ...}]}`) and the
/// `{"models": [{"name": ...}]}` shape some runners use. Entries marked as
/// embedding models are left out, as they cannot chat. The body comes from
/// whatever listens on the port, so ids are capped in count and length, ids
/// with control characters are dropped and absurd limits are ignored.
#[must_use]
pub fn parse_model_entries(body: &str) -> Option<Vec<(String, ModelLimits)>> {
    let value: Value = serde_json::from_str(body).ok()?;
    let (list, field) = match value.get("data").and_then(Value::as_array) {
        Some(list) => (list, "id"),
        None => (value.get("models").and_then(Value::as_array)?, "name"),
    };
    let entries = list
        .iter()
        .filter(|m| {
            let kind = m.get("type").and_then(Value::as_str).unwrap_or_default();
            !kind.starts_with("embedding")
        })
        .filter_map(|m| {
            let id = m
                .get(field)
                .or_else(|| m.get("id"))
                .and_then(Value::as_str)?;
            let ok =
                !id.is_empty() && id.len() <= MAX_MODEL_ID_LEN && !id.chars().any(char::is_control);
            ok.then(|| (id.to_owned(), entry_limits(m)))
        })
        .take(MAX_MODELS)
        .collect();
    Some(entries)
}

fn entry_limits(model: &Value) -> ModelLimits {
    let first = |fields: &[&[&str]]| {
        fields.iter().find_map(|path| {
            path.iter()
                .try_fold(model, |v, key| v.get(*key))
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
        })
    };
    ModelLimits {
        context_window: first(&CONTEXT_FIELDS),
        max_output: first(&OUTPUT_FIELDS),
    }
    .sane()
}
