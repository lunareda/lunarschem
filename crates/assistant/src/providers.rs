// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's list of AI providers, kept in Preferences and saved between launches.
//!
//! A provider is anything the chat panel can talk to: an online endpoint the user
//! added with its own API key, a model runner found on this computer, or a coding
//! assistant found on this computer. Each one has a **Show in chat** switch; the
//! chat panel only offers the providers that are switched on, so the panel stays
//! a clean picker while all the setup lives in Preferences.
//!
//! This file is plain data with no I/O, so the desktop app and the browser build
//! save it the same way. API keys are never part of it: a provider only names the
//! keychain slot its key lives in.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::{AssistantConfig, DEFAULT_API_KEY_SLOT, MAX_COMPLETION_TOKENS, ProviderKind};
use crate::limits::{
    DEFAULT_LOCAL_LIMITS, DEFAULT_ONLINE_LIMITS, LimitSource, ModelLimits, typical_limits,
};
use crate::local::{AssistantFound, LOOPBACK_HOST, LocalDetection, RunnerStatus};

/// Prefix of the keychain slot of an online provider the user added.
pub const PROVIDER_KEY_SLOT_PREFIX: &str = "ferroschem.assistant.provider.";

/// Prefix of the keychain slot of a local runner that asks for its own key.
pub const RUNNER_KEY_SLOT_PREFIX: &str = "ferroschem.assistant.runner.";

/// What kind of provider an entry is, with what that kind needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AiProviderKind {
    /// An endpoint the user added, usually online, with its own API key.
    Endpoint {
        protocol: ProviderKind,
        endpoint_url: String,
    },
    /// A model runner found on this computer (chat completions on `127.0.0.1`).
    LocalRunner {
        runner_id: String,
        endpoint_url: String,
        /// The runner answered but asks for its own API key.
        #[serde(default)]
        needs_key: bool,
    },
    /// A coding assistant found on this computer, spoken to over its own protocol.
    CodingAssistant { assistant_id: String },
}

/// One provider in Preferences > AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProvider {
    /// Stable id: `endpoint.<n>`, `runner.<runner id>` or `assistant.<assistant id>`.
    pub id: String,
    pub name: String,
    pub kind: AiProviderKind,
    /// Offer this provider in the chat panel's picker.
    #[serde(default)]
    pub show_in_chat: bool,
    /// Models to offer in the chat panel, in order. Empty for coding assistants.
    #[serde(default)]
    pub models: Vec<String>,
    /// The model picked last; one of `models`, or typed by the user.
    #[serde(default)]
    pub model: String,
    /// Keychain slot of this provider's API key; `None` when it takes no key.
    #[serde(default)]
    pub key_slot: Option<String>,
    /// Limits the provider reported, by model.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limits: BTreeMap<String, ModelLimits>,
    /// Limits the user set in Preferences, by model; these win.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limit_overrides: BTreeMap<String, ModelLimits>,
}

/// A model's limits as used, with where each one came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsedLimits {
    pub context_window: u32,
    pub context_source: LimitSource,
    pub max_output: u32,
    pub output_source: LimitSource,
}

impl AiProvider {
    /// A new online endpoint with an empty model list and its own key slot.
    #[must_use]
    pub fn new_endpoint(id: &str, name: &str, protocol: ProviderKind, endpoint_url: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: AiProviderKind::Endpoint {
                protocol,
                endpoint_url: endpoint_url.to_owned(),
            },
            show_in_chat: true,
            models: Vec::new(),
            model: String::new(),
            key_slot: Some(format!("{PROVIDER_KEY_SLOT_PREFIX}{id}")),
            limits: BTreeMap::new(),
            limit_overrides: BTreeMap::new(),
        }
    }

    /// True when the provider runs on this computer.
    #[must_use]
    pub fn is_on_this_computer(&self) -> bool {
        match &self.kind {
            AiProviderKind::LocalRunner { .. } => true,
            AiProviderKind::Endpoint { endpoint_url, .. } => {
                let rest = endpoint_url
                    .trim()
                    .trim_start_matches("http://")
                    .trim_start_matches("https://");
                rest.starts_with(LOOPBACK_HOST) || rest.starts_with("localhost")
            }
            AiProviderKind::CodingAssistant { .. } => false,
        }
    }

    /// The context window and longest answer used for `model`: the user's
    /// setting, else what the provider said, else what is typical for the
    /// model's family, else a plain default.
    #[must_use]
    pub fn limits_for(&self, model: &str) -> UsedLimits {
        let user = self.limit_overrides.get(model).copied().unwrap_or_default();
        let reported = self.limits.get(model).copied().unwrap_or_default();
        let typical = typical_limits(model).unwrap_or_default();
        let default = if self.is_on_this_computer() {
            DEFAULT_LOCAL_LIMITS
        } else {
            DEFAULT_ONLINE_LIMITS
        };
        let pick = |get: fn(&ModelLimits) -> Option<u32>| {
            [
                (user, LimitSource::User),
                (reported, LimitSource::Provider),
                (typical, LimitSource::Typical),
                (default, LimitSource::Default),
            ]
            .into_iter()
            .find_map(|(l, source)| get(&l.sane()).map(|v| (v, source)))
            .unwrap_or((2048, LimitSource::Default))
        };
        let (context_window, context_source) = pick(|l| l.context_window);
        let (max_output, output_source) = pick(|l| l.max_output);
        UsedLimits {
            context_window,
            context_source,
            max_output,
            output_source,
        }
    }

    /// Short words for where this provider runs, shown next to its name.
    #[must_use]
    pub const fn kind_label(&self) -> &'static str {
        match self.kind {
            AiProviderKind::Endpoint { .. } => "Endpoint",
            AiProviderKind::LocalRunner { .. } => "On this computer",
            AiProviderKind::CodingAssistant { .. } => "Coding assistant",
        }
    }

    #[must_use]
    pub const fn is_coding_assistant(&self) -> bool {
        matches!(self.kind, AiProviderKind::CodingAssistant { .. })
    }

    /// Chat settings for `model` on this provider, keeping the rest of `base`.
    /// `None` for a coding assistant, which is not reached over HTTP.
    #[must_use]
    pub fn config_for(&self, model: &str, base: &AssistantConfig) -> Option<AssistantConfig> {
        let (provider, endpoint_url) = match &self.kind {
            AiProviderKind::Endpoint {
                protocol,
                endpoint_url,
            } => (*protocol, endpoint_url.clone()),
            AiProviderKind::LocalRunner { endpoint_url, .. } => {
                (ProviderKind::OpenAiCompatible, endpoint_url.clone())
            }
            AiProviderKind::CodingAssistant { .. } => return None,
        };
        let limits = self.limits_for(model);
        // Ask for at most half the context for the answer, so the chat has room.
        let max_tokens = limits
            .max_output
            .min(MAX_COMPLETION_TOKENS)
            .min((limits.context_window / 2).max(1))
            .max(1);
        Some(AssistantConfig {
            provider,
            endpoint_url,
            model: model.to_owned(),
            max_tokens,
            context_window: Some(limits.context_window),
            api_key_slot: self
                .key_slot
                .clone()
                .unwrap_or_else(|| crate::local::LOCAL_RUNNER_KEY_SLOT.to_owned()),
            ..base.clone()
        })
    }

    /// Models to offer, with the picked model first added if the list lacks it.
    #[must_use]
    pub fn model_choices(&self) -> Vec<String> {
        let mut out = self.models.clone();
        if !self.model.trim().is_empty() && !out.iter().any(|m| m == &self.model) {
            out.insert(0, self.model.clone());
        }
        out
    }
}

/// Everything in Preferences > AI that is saved between launches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AiSettings {
    pub providers: Vec<AiProvider>,
    /// Id of the provider the chat panel uses.
    pub active: Option<String>,
    /// Draw the chat panel with less padding and smaller bubbles.
    pub compact: bool,
    /// Sites model files may be downloaded from (`model.sources.set`), as
    /// `host` or `host/path/prefix`. `None` keeps the built-in list.
    pub model_sources: Option<Vec<String>>,
}

impl AiSettings {
    /// Add an online endpoint and return its id. The first endpoint ever added
    /// keeps the key slot older versions saved their key in, so a key saved
    /// before providers existed keeps working.
    pub fn add_endpoint(&mut self, protocol: ProviderKind, endpoint_url: &str) -> String {
        let id = self.next_endpoint_id();
        let first = !self
            .providers
            .iter()
            .any(|p| matches!(p.kind, AiProviderKind::Endpoint { .. }));
        let number = self
            .providers
            .iter()
            .filter(|p| matches!(p.kind, AiProviderKind::Endpoint { .. }))
            .count()
            + 1;
        let name = if number == 1 {
            "My endpoint".to_owned()
        } else {
            format!("My endpoint {number}")
        };
        let mut provider = AiProvider::new_endpoint(&id, &name, protocol, endpoint_url);
        if first {
            provider.key_slot = Some(DEFAULT_API_KEY_SLOT.to_owned());
        }
        self.providers.push(provider);
        self.repair_active();
        id
    }

    #[must_use]
    pub fn provider(&self, id: &str) -> Option<&AiProvider> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn provider_mut(&mut self, id: &str) -> Option<&mut AiProvider> {
        self.providers.iter_mut().find(|p| p.id == id)
    }

    /// The provider the chat uses, if it still exists and is shown in chat.
    #[must_use]
    pub fn active_provider(&self) -> Option<&AiProvider> {
        self.active
            .as_deref()
            .and_then(|id| self.provider(id))
            .filter(|p| p.show_in_chat)
    }

    /// Providers the chat panel offers, in Preferences order.
    pub fn chat_providers(&self) -> impl Iterator<Item = &AiProvider> {
        self.providers.iter().filter(|p| p.show_in_chat)
    }

    /// Make the active provider valid again: keep it if it is still shown in chat,
    /// else move to the first provider that is. Returns `true` when it changed.
    pub fn repair_active(&mut self) -> bool {
        if self.active_provider().is_some() {
            return false;
        }
        let next = self.chat_providers().next().map(|p| p.id.clone());
        let changed = next != self.active;
        self.active = next;
        changed
    }

    /// Id for the next online endpoint the user adds.
    #[must_use]
    pub fn next_endpoint_id(&self) -> String {
        (1_u32..)
            .map(|n| format!("endpoint.{n}"))
            .find(|id| self.provider(id).is_none())
            .unwrap_or_else(|| "endpoint.new".to_owned())
    }

    /// Bring the runners and coding assistants from a look-up into the list.
    ///
    /// Tools seen for the first time are added, switched on in chat when they are
    /// ready to use. Tools already in the list keep the user's switch and picked
    /// model; their model list and address are refreshed. Tools that were not
    /// found this time stay in the list (they may only be stopped).
    pub fn merge_detection(&mut self, detection: &LocalDetection) {
        for runner in &detection.runners {
            let usable = matches!(
                runner.status,
                RunnerStatus::Ready | RunnerStatus::NoModels | RunnerStatus::NeedsKey
            );
            if !usable {
                continue;
            }
            let id = format!("runner.{}", runner.id);
            let needs_key = runner.status == RunnerStatus::NeedsKey;
            let models: Vec<String> = runner.models.iter().map(|m| m.id.clone()).collect();
            let limits: BTreeMap<String, ModelLimits> = runner
                .models
                .iter()
                .filter(|m| !m.limits.is_empty())
                .map(|m| (m.id.clone(), m.limits))
                .collect();
            let first_local = runner
                .models
                .iter()
                .find(|m| !m.online)
                .or_else(|| runner.models.first())
                .map(|m| m.id.clone())
                .unwrap_or_default();
            if let Some(existing) = self.provider_mut(&id) {
                if !models.is_empty() {
                    existing.models.clone_from(&models);
                    existing.limits.clone_from(&limits);
                }
                // It could not be used until the user gave it a key; now it can.
                let was_locked = matches!(
                    existing.kind,
                    AiProviderKind::LocalRunner {
                        needs_key: true,
                        ..
                    }
                );
                if was_locked && runner.status == RunnerStatus::Ready {
                    existing.show_in_chat = true;
                }
                if existing.model.is_empty() || !existing.model_choices().contains(&existing.model)
                {
                    existing.model.clone_from(&first_local);
                }
                existing.kind = AiProviderKind::LocalRunner {
                    runner_id: runner.id.clone(),
                    endpoint_url: runner.endpoint.clone(),
                    needs_key,
                };
                if needs_key && existing.key_slot.is_none() {
                    existing.key_slot = Some(format!("{RUNNER_KEY_SLOT_PREFIX}{}", runner.id));
                }
            } else {
                self.providers.push(AiProvider {
                    id,
                    name: runner.name.clone(),
                    kind: AiProviderKind::LocalRunner {
                        runner_id: runner.id.clone(),
                        endpoint_url: runner.endpoint.clone(),
                        needs_key,
                    },
                    show_in_chat: runner.status == RunnerStatus::Ready,
                    models,
                    model: first_local,
                    key_slot: needs_key.then(|| format!("{RUNNER_KEY_SLOT_PREFIX}{}", runner.id)),
                    limits,
                    limit_overrides: BTreeMap::new(),
                });
            }
        }
        for assistant in &detection.assistants {
            if matches!(assistant.found, AssistantFound::NotFound) {
                continue;
            }
            let id = format!("assistant.{}", assistant.id);
            let ready = matches!(assistant.found, AssistantFound::Ready { .. });
            if let Some(existing) = self.provider_mut(&id) {
                if !ready {
                    existing.show_in_chat = false;
                }
            } else {
                self.providers.push(AiProvider {
                    id,
                    name: assistant.name.clone(),
                    kind: AiProviderKind::CodingAssistant {
                        assistant_id: assistant.id.clone(),
                    },
                    show_in_chat: ready,
                    models: Vec::new(),
                    model: String::new(),
                    key_slot: None,
                    limits: BTreeMap::new(),
                    limit_overrides: BTreeMap::new(),
                });
            }
        }
        self.repair_active();
    }

    /// Keep the models coding assistant `assistant_id` offered and the one it
    /// uses (`current`) in its `assistant.<id>` provider, so the chat panel and
    /// Preferences show them after a restart and the next start asks for the
    /// same model. Without a `current`, a picked model the list no longer has
    /// is cleared. Does nothing when there is no such provider.
    pub fn record_assistant_models(
        &mut self,
        assistant_id: &str,
        models: &[String],
        current: Option<&str>,
    ) {
        let id = format!("assistant.{assistant_id}");
        let Some(provider) = self.provider_mut(&id).filter(|p| p.is_coding_assistant()) else {
            return;
        };
        provider.models = models.to_vec();
        match current {
            Some(current) => current.clone_into(&mut provider.model),
            None if !models.contains(&provider.model) => provider.model.clear(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::{AssistantState, LocalModel, RunnerState, Runs};

    fn runner(id: &str, status: RunnerStatus, models: &[&str]) -> RunnerState {
        RunnerState {
            id: id.to_owned(),
            name: id.to_uppercase(),
            status,
            installed: true,
            models: models
                .iter()
                .map(|m| LocalModel {
                    id: (*m).to_owned(),
                    online: false,
                    limits: ModelLimits::default(),
                })
                .collect(),
            endpoint: format!("http://127.0.0.1:1/{id}"),
            start_hint: None,
        }
    }

    #[test]
    fn first_endpoint_keeps_the_old_key_slot() {
        let mut settings = AiSettings::default();
        let first = settings.add_endpoint(ProviderKind::Anthropic, "https://example.invalid");
        let second = settings.add_endpoint(ProviderKind::OpenAiCompatible, "");
        assert_ne!(first, second);
        assert_eq!(
            settings
                .provider(&first)
                .and_then(|p| p.key_slot.as_deref()),
            Some(DEFAULT_API_KEY_SLOT)
        );
        assert!(
            settings
                .provider(&second)
                .and_then(|p| p.key_slot.as_deref())
                .is_some_and(|s| s.starts_with(PROVIDER_KEY_SLOT_PREFIX))
        );
        assert_eq!(settings.active.as_deref(), Some(first.as_str()));
    }

    #[test]
    fn detection_adds_ready_tools_in_chat_and_keeps_user_choices() {
        let mut settings = AiSettings::default();
        let detection = LocalDetection {
            runners: vec![
                runner("a", RunnerStatus::Ready, &["small", "big"]),
                runner("b", RunnerStatus::NeedsKey, &[]),
                runner("c", RunnerStatus::NotRunning, &[]),
            ],
            assistants: vec![AssistantState {
                id: "x".to_owned(),
                name: "X".to_owned(),
                runs: Runs::Either,
                found: AssistantFound::Ready {
                    program_path: "/bin/x".to_owned(),
                },
            }],
        };
        settings.merge_detection(&detection);
        let ids: Vec<&str> = settings.providers.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["runner.a", "runner.b", "assistant.x"]);
        assert_eq!(settings.active.as_deref(), Some("runner.a"));
        assert!(
            !settings
                .provider("runner.b")
                .is_some_and(|p| p.show_in_chat)
        );
        assert!(
            settings
                .provider("runner.b")
                .and_then(|p| p.key_slot.as_deref())
                .is_some_and(|s| s.starts_with(RUNNER_KEY_SLOT_PREFIX))
        );

        // The user switches runner.a off and picks the big model; a new look-up keeps both.
        if let Some(a) = settings.provider_mut("runner.a") {
            a.show_in_chat = false;
            a.model = "big".to_owned();
        }
        settings.merge_detection(&detection);
        let a = settings.provider("runner.a");
        assert_eq!(
            a.map(|p| (p.show_in_chat, p.model.as_str())),
            Some((false, "big"))
        );
        assert_eq!(settings.providers.len(), 3);
    }

    #[test]
    fn local_runner_config_has_no_online_key() {
        let mut settings = AiSettings::default();
        settings.merge_detection(&LocalDetection {
            runners: vec![runner("a", RunnerStatus::Ready, &["small"])],
            assistants: Vec::new(),
        });
        let config = settings
            .active_provider()
            .and_then(|p| p.config_for("small", &AssistantConfig::default()));
        assert_eq!(
            config.map(|c| c.api_key_slot),
            Some(crate::local::LOCAL_RUNNER_KEY_SLOT.to_owned())
        );
    }

    #[test]
    fn limits_come_from_the_user_then_the_runner_then_the_family_then_a_default() {
        let mut settings = AiSettings::default();
        let mut found = runner(
            "a",
            RunnerStatus::Ready,
            &["qwen3:8b", "mystery", "reported"],
        );
        found.models[2].limits = ModelLimits {
            context_window: Some(16384),
            max_output: Some(4096),
        };
        settings.merge_detection(&LocalDetection {
            runners: vec![found],
            assistants: Vec::new(),
        });
        let Some(provider) = settings.provider_mut("runner.a") else {
            return;
        };
        let typical = provider.limits_for("qwen3:8b");
        assert_eq!(typical.context_window, 40960);
        assert_eq!(typical.context_source, LimitSource::Typical);
        let reported = provider.limits_for("reported");
        assert_eq!(
            (reported.context_window, reported.context_source),
            (16384, LimitSource::Provider)
        );
        let unknown = provider.limits_for("mystery");
        assert_eq!(unknown.context_source, LimitSource::Default);
        assert_eq!(
            Some(unknown.context_window),
            DEFAULT_LOCAL_LIMITS.context_window
        );

        provider.limit_overrides.insert(
            "reported".to_owned(),
            ModelLimits {
                context_window: None,
                max_output: Some(100_000),
            },
        );
        let mine = provider.limits_for("reported");
        assert_eq!(
            (mine.max_output, mine.output_source),
            (100_000, LimitSource::User)
        );
        assert_eq!(mine.context_source, LimitSource::Provider);
        // The request asks for at most half the context, and never past the ceiling.
        let config = provider.config_for("reported", &AssistantConfig::default());
        assert_eq!(config.as_ref().map(|c| c.max_tokens), Some(8192));
        assert_eq!(config.and_then(|c| c.context_window), Some(16384));
    }

    #[test]
    fn settings_survive_a_json_round_trip_and_tolerate_missing_fields() {
        let mut settings = AiSettings::default();
        settings.add_endpoint(ProviderKind::OpenAiCompatible, "http://127.0.0.1:9/v1");
        let text = serde_json::to_string(&settings).unwrap_or_default();
        let back: AiSettings = serde_json::from_str(&text).unwrap_or_default();
        assert_eq!(back, settings);
        let partial: AiSettings = serde_json::from_str(r#"{"compact": true}"#).unwrap_or_default();
        assert!(partial.compact && partial.providers.is_empty());
    }
}
