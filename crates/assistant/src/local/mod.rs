// SPDX-License-Identifier: GPL-3.0-or-later
//! Local AI tools on the user's own machine: the catalog of tools LunarSchem
//! looks for, and the host-independent half of finding them.
//!
//! Two kinds of tool are covered:
//!
//! - **Local model runners** serve a model over HTTP on `127.0.0.1` in the chat
//!   completions format [`ProviderKind::OpenAiCompatible`] already speaks, so a
//!   runner that answers becomes a ready-made endpoint with no API key.
//! - **Coding assistants** are programs that speak the Agent Client Protocol
//!   over standard input and output.
//!
//! Every tool name, port and install path lives in one data file,
//! `data/local-tools.toml`, compiled in with `include_str!`. This module only
//! parses it and plans the look-up: the host (desktop or web) does the actual
//! network probes and file checks and hands the answers back to
//! [`LocalCatalog::assemble`]. Nothing here starts, installs or downloads
//! anything, and the only network address ever planned is `127.0.0.1`.

mod detect;
mod files;

use serde::Deserialize;

use crate::AssistantError;
use crate::config::{AssistantConfig, ProviderKind};

pub use detect::{
    AssistantFound, AssistantState, DETAILS_PROBE_SUFFIX, FoundPaths, LocalDetection, LocalModel,
    MAIN_PROGRAM_KEY_SUFFIX, ProbeAnswer, ProgramLookup, RunnerProbe, RunnerState, RunnerStatus,
    parse_model_entries, parse_model_list,
};
pub use files::{
    FolderLookup, FolderModels, MAX_FOLDER_MODELS, MAX_RUNNER_FILE_BYTES, RunnerFileSettings,
    is_model_folder_name, parse_model_config, parse_runner_settings, parse_runner_settings_from,
};

/// The data file naming every tool LunarSchem looks for.
const CATALOG_TOML: &str = include_str!("../../data/local-tools.toml");

/// Keychain slot used for local runners. It is never filled by LunarSchem, so
/// a key saved for an online provider is never sent to a local runner.
pub const LOCAL_RUNNER_KEY_SLOT: &str = "lunarschem.assistant.local_runner";

/// Loopback host every runner probe and every runner endpoint uses.
pub const LOOPBACK_HOST: &str = "127.0.0.1";

/// Operating-system name that matches every runner (the browser cannot tell).
pub const ANY_OS: &str = "any";

/// Assistant settings that point at `model` on the runner serving `endpoint`,
/// using [`LOCAL_RUNNER_KEY_SLOT`] so no online key goes along.
#[must_use]
pub fn local_runner_config(endpoint: &str, model: &str, base: &AssistantConfig) -> AssistantConfig {
    AssistantConfig {
        provider: ProviderKind::OpenAiCompatible,
        endpoint_url: endpoint.to_owned(),
        model: model.to_owned(),
        api_key_slot: LOCAL_RUNNER_KEY_SLOT.to_owned(),
        ..base.clone()
    }
}

/// One local model runner from the data file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerSpec {
    pub id: String,
    pub name: String,
    pub port: u16,
    /// Path prefix of the chat API, such as `/v1`.
    pub api_base: String,
    /// Path that lists the models, such as `/v1/models`.
    pub models_path: String,
    /// Program names to look for on the `PATH`.
    #[serde(default)]
    pub programs: Vec<String>,
    /// Files or folders whose presence shows the runner is installed.
    #[serde(default)]
    pub install_paths: Vec<String>,
    /// Model-name endings that mark a model run on the runner's own servers.
    #[serde(default)]
    pub online_model_suffixes: Vec<String>,
    /// What the user does to start the runner's server, when it is not obvious.
    #[serde(default)]
    pub start_hint: Option<String>,
    /// Operating systems the runner exists on (`macos`, `linux`, `windows`); empty means all.
    #[serde(default)]
    pub platforms: Vec<String>,
    /// A second path with more about each model (such as its context window).
    #[serde(default)]
    pub details_path: Option<String>,
    /// The runner's JSON settings file; only its port and model folders are read.
    #[serde(default)]
    pub settings_file: Option<String>,
    /// Folders holding one sub-folder per model, used when the settings name none.
    #[serde(default)]
    pub model_dirs: Vec<String>,
}

impl RunnerSpec {
    /// Base URL of the runner, always on the loopback address.
    #[must_use]
    pub fn base_url(&self) -> String {
        self.base_url_at(self.port)
    }

    /// Base URL of the runner when it serves on `port` instead of its usual one.
    #[must_use]
    pub fn base_url_at(&self, port: u16) -> String {
        format!("http://{LOOPBACK_HOST}:{port}")
    }

    /// URL that lists the runner's models.
    #[must_use]
    pub fn models_url(&self) -> String {
        format!("{}{}", self.base_url(), self.models_path)
    }

    /// Chat completions endpoint for [`ProviderKind::OpenAiCompatible`].
    #[must_use]
    pub fn chat_url(&self) -> String {
        self.chat_url_at(self.port)
    }

    /// [`Self::chat_url`] when the runner serves on `port`.
    #[must_use]
    pub fn chat_url_at(&self, port: u16) -> String {
        format!(
            "{}{}/chat/completions",
            self.base_url_at(port),
            self.api_base.trim_end_matches('/')
        )
    }

    /// True when `model` runs online rather than on this machine.
    #[must_use]
    pub fn is_online_model(&self, model: &str) -> bool {
        self.online_model_suffixes
            .iter()
            .any(|suffix| model.ends_with(suffix.as_str()))
    }

    /// True when the runner exists on operating system `os` (as `std::env::consts::OS`
    /// names it). [`ANY_OS`] matches every runner, for hosts that cannot tell.
    #[must_use]
    pub fn runs_on(&self, os: &str) -> bool {
        os == ANY_OS || self.platforms.is_empty() || self.platforms.iter().any(|p| p == os)
    }
}

/// Where a coding assistant's model usually runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runs {
    /// Always on the assistant maker's servers: the design leaves the machine.
    Online,
    /// Online or on a local model, as the user set the assistant up.
    Either,
}

impl Runs {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Either => "online or local",
        }
    }
}

/// One coding assistant from the data file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssistantSpec {
    pub id: String,
    pub name: String,
    /// Program that speaks the protocol (the assistant itself, or its adapter).
    pub program: String,
    /// Arguments that start the protocol over standard input and output.
    #[serde(default)]
    pub args: Vec<String>,
    /// Usual locations of `program` outside the `PATH`.
    #[serde(default)]
    pub install_paths: Vec<String>,
    /// The assistant itself, when `program` is a separate adapter.
    #[serde(default)]
    pub main_program: Option<String>,
    /// Usual locations of `main_program` outside the `PATH`.
    #[serde(default)]
    pub main_install_paths: Vec<String>,
    /// Command the user can run to add the adapter.
    #[serde(default)]
    pub install_hint: Option<String>,
    pub runs: Runs,
}

/// Every local tool LunarSchem looks for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalCatalog {
    #[serde(default, rename = "runner")]
    pub runners: Vec<RunnerSpec>,
    #[serde(default, rename = "assistant")]
    pub assistants: Vec<AssistantSpec>,
}

impl LocalCatalog {
    /// The built-in catalog from `data/local-tools.toml`.
    pub fn builtin() -> Result<Self, AssistantError> {
        Self::parse(CATALOG_TOML)
    }

    /// Parse and check a catalog. Every planned URL must stay on the loopback
    /// address, so paths have to start with `/` and ids must be unique.
    pub fn parse(text: &str) -> Result<Self, AssistantError> {
        let catalog: Self = toml::from_str(text)
            .map_err(|e| AssistantError::InvalidConfig(format!("local tools list: {e}")))?;
        let mut ids = std::collections::BTreeSet::new();
        for runner in &catalog.runners {
            let path_ok = |p: &str| p.starts_with('/') && !p.contains("//") && !p.contains('@');
            let details_ok = runner.details_path.as_deref().is_none_or(path_ok);
            if runner.port == 0
                || !path_ok(&runner.api_base)
                || !path_ok(&runner.models_path)
                || !details_ok
            {
                return Err(AssistantError::InvalidConfig(format!(
                    "local tools list: runner `{}` needs a port and paths starting with `/`",
                    runner.id
                )));
            }
            if !ids.insert(runner.id.as_str()) {
                return Err(duplicate(&runner.id));
            }
        }
        for assistant in &catalog.assistants {
            if assistant.program.trim().is_empty() || !ids.insert(assistant.id.as_str()) {
                return Err(duplicate(&assistant.id));
            }
        }
        Ok(catalog)
    }

    #[must_use]
    pub fn runner(&self, id: &str) -> Option<&RunnerSpec> {
        self.runners.iter().find(|r| r.id == id)
    }

    #[must_use]
    pub fn assistant(&self, id: &str) -> Option<&AssistantSpec> {
        self.assistants.iter().find(|a| a.id == id)
    }
}

fn duplicate(id: &str) -> AssistantError {
    AssistantError::InvalidConfig(format!(
        "local tools list: entry `{id}` is repeated or has no program"
    ))
}
