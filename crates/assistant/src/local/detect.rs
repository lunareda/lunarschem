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

use super::{AssistantSpec, LocalCatalog, RunnerSpec, Runs, local_runner_config};
use crate::config::AssistantConfig;

/// Most models listed for one runner; the rest are dropped.
const MAX_MODELS: usize = 256;
/// Longest model id kept; longer ones are dropped as hostile.
const MAX_MODEL_ID_LEN: usize = 256;
/// Suffix of a [`ProgramLookup::key`] that looks for an assistant's main program.
pub const MAIN_PROGRAM_KEY_SUFFIX: &str = "#main";

/// One `GET` the host should send to see whether a runner is serving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerProbe {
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
    /// The `GET`s to send, one per runner that exists on `os`.
    #[must_use]
    pub fn runner_probes(&self, os: &str) -> Vec<RunnerProbe> {
        self.runners
            .iter()
            .filter(|r| r.runs_on(os))
            .map(|r| RunnerProbe {
                runner_id: r.id.clone(),
                url: r.models_url(),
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
        let runners = self
            .runners
            .iter()
            .filter(|r| r.runs_on(os))
            .map(|spec| runner_state(spec, answers.get(&spec.id), found.contains_key(&spec.id)))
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

fn runner_state(spec: &RunnerSpec, answer: Option<&ProbeAnswer>, installed: bool) -> RunnerState {
    let mut models = Vec::new();
    let status = match answer {
        Some(ProbeAnswer::Answered { status, body }) => match *status {
            200..=299 => match parse_model_list(body) {
                Some(ids) if ids.is_empty() => RunnerStatus::NoModels,
                Some(ids) => {
                    models = ids
                        .into_iter()
                        .map(|id| LocalModel {
                            online: spec.is_online_model(&id),
                            id,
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
        endpoint: spec.chat_url(),
        start_hint: spec.start_hint.clone(),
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
///
/// Accepts the chat-completions shape (`{"data": [{"id": ...}]}`) and the
/// `{"models": [{"name": ...}]}` shape some runners use. The body comes from
/// whatever listens on the port, so ids are capped in count and length and
/// ids with control characters are dropped.
#[must_use]
pub fn parse_model_list(body: &str) -> Option<Vec<String>> {
    let value: Value = serde_json::from_str(body).ok()?;
    let (list, field) = match value.get("data").and_then(Value::as_array) {
        Some(list) => (list, "id"),
        None => (value.get("models").and_then(Value::as_array)?, "name"),
    };
    let ids = list
        .iter()
        .filter_map(|m| m.get(field).or_else(|| m.get("id")).and_then(Value::as_str))
        .filter(|id| {
            !id.is_empty() && id.len() <= MAX_MODEL_ID_LEN && !id.chars().any(char::is_control)
        })
        .take(MAX_MODELS)
        .map(str::to_owned)
        .collect();
    Some(ids)
}
