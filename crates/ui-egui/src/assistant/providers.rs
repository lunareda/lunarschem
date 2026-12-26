// SPDX-License-Identifier: GPL-3.0-or-later
//! The provider list from Preferences > AI, and how the chat panel uses it.
//!
//! The list itself is [`AiSettings`] from the assistant crate. This file connects
//! it to the running app: picking a provider and model in the chat panel writes
//! the chat settings (or starts a coding assistant), keys are saved per provider,
//! and each look-up for local tools refreshes the list.

use lunarschem_assistant::{AiProviderKind, AiSettings, ProviderKind, SecretStore, SecretString};

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::home::thumbs::PrefsCategory;

impl LunarSchemUi {
    /// Replace the saved provider list (on launch, from the saved preferences)
    /// and point the chat at its active provider.
    pub fn set_ai_settings(&mut self, settings: AiSettings) {
        self.assistant.settings = settings;
        self.assistant.settings.repair_active();
        self.apply_active_ai_provider();
        self.apply_model_sources();
    }

    /// Write the chat settings for the active provider and its picked model.
    /// A coding assistant is only started when the user picks it, never here.
    pub(crate) fn apply_active_ai_provider(&mut self) {
        let Some(provider) = self.assistant.settings.active_provider() else {
            return;
        };
        let Some(config) = provider.config_for(&provider.model, &self.assistant.session.config)
        else {
            return;
        };
        self.assistant.session.config = config;
    }

    /// Pick the provider the chat panel talks to. Picking a coding assistant
    /// starts it; picking anything else ends a coding assistant that is open.
    /// Returns `false` for an id that is not offered in the chat.
    pub fn select_ai_provider(&mut self, id: &str) -> bool {
        let Some(provider) = self
            .assistant
            .settings
            .provider(id)
            .filter(|p| p.show_in_chat)
            .cloned()
        else {
            return false;
        };
        self.assistant.settings.active = Some(provider.id.clone());
        self.assistant.last_error = None;
        match &provider.kind {
            AiProviderKind::CodingAssistant { assistant_id } => {
                let open = self
                    .assistant
                    .agent
                    .session
                    .as_ref()
                    .is_some_and(|s| &s.assistant_id == assistant_id && s.ended.is_none());
                if !open && !self.start_coding_assistant(assistant_id) {
                    self.assistant.last_error = Some(format!(
                        "{} cannot start here. Press Detect in Preferences > AI to check it.",
                        provider.name
                    ));
                }
            }
            _ => {
                self.end_coding_assistant();
                self.apply_active_ai_provider();
                self.assistant.status_note = None;
                self.ensure_assistant_secret_requested();
            }
        }
        true
    }

    /// Pick the model of the active provider. Returns `false` when there is no
    /// active provider or it takes no model (a coding assistant).
    pub fn select_ai_model(&mut self, model: &str) -> bool {
        let Some(active) = self.assistant.settings.active.clone() else {
            return false;
        };
        let Some(provider) = self.assistant.settings.provider_mut(&active) else {
            return false;
        };
        if provider.is_coding_assistant() {
            return false;
        }
        model.clone_into(&mut provider.model);
        self.apply_active_ai_provider();
        true
    }

    /// Switch a provider on or off in the chat panel's picker.
    pub fn set_ai_provider_in_chat(&mut self, id: &str, shown: bool) {
        if let Some(provider) = self.assistant.settings.provider_mut(id) {
            provider.show_in_chat = shown;
        }
        let was = self.assistant.settings.active.clone();
        if self.assistant.settings.repair_active() {
            // The active provider went away: an open coding assistant goes with it.
            if was.as_deref().is_some_and(|w| w.starts_with("assistant.")) {
                self.end_coding_assistant();
            }
            self.apply_active_ai_provider();
        }
    }

    /// Add an online endpoint to Preferences > AI and open it for editing.
    pub fn add_ai_endpoint(&mut self) -> String {
        let id = self
            .assistant
            .settings
            .add_endpoint(ProviderKind::OpenAiCompatible, "");
        self.assistant.editing_provider = Some(id.clone());
        self.apply_active_ai_provider();
        id
    }

    /// Remove a provider the user added. Found tools come back with the next
    /// look-up, so they are switched off instead of removed.
    pub fn remove_ai_provider(&mut self, id: &str) {
        let settings = &mut self.assistant.settings;
        let is_endpoint = settings
            .provider(id)
            .is_some_and(|p| matches!(p.kind, AiProviderKind::Endpoint { .. }));
        if is_endpoint {
            settings.providers.retain(|p| p.id != id);
        } else if let Some(p) = settings.provider_mut(id) {
            p.show_in_chat = false;
        }
        if self.assistant.editing_provider.as_deref() == Some(id) {
            self.assistant.editing_provider = None;
        }
        self.assistant.key_drafts.remove(id);
        self.assistant.models_drafts.remove(id);
        self.set_ai_provider_in_chat(id, false);
    }

    /// True when a key is saved for this provider (as far as this window knows).
    #[must_use]
    pub fn ai_provider_has_key(&self, id: &str) -> bool {
        self.assistant
            .settings
            .provider(id)
            .and_then(|p| p.key_slot.as_deref())
            .is_some_and(|slot| self.assistant.secrets.has_secret(slot).unwrap_or(false))
    }

    /// Save an API key for one provider in the keychain.
    pub fn save_ai_provider_key(&mut self, id: &str, secret: SecretString) {
        if !self.show_ai_features || secret.is_blank() {
            return;
        }
        let Some(slot) = self
            .assistant
            .settings
            .provider(id)
            .and_then(|p| p.key_slot.clone())
        else {
            return;
        };
        if let Err(err) = self.assistant.secrets.set_secret(&slot, &secret) {
            self.assistant.last_error = Some(err.to_string());
            return;
        }
        self.assistant.loaded_slots.insert(slot.clone());
        self.assistant.key_drafts.remove(id);
        self.platform_requests
            .push(PlatformRequest::AssistantSecretSave { slot, secret });
        // A runner that asked for its key can now list its models: look again.
        let is_runner = self
            .assistant
            .settings
            .provider(id)
            .is_some_and(|p| matches!(p.kind, AiProviderKind::LocalRunner { .. }));
        if is_runner {
            self.detect_local_ai_tools();
        }
    }

    /// Delete one provider's API key from the keychain.
    pub fn delete_ai_provider_key(&mut self, id: &str) {
        if !self.show_ai_features {
            return;
        }
        let Some(slot) = self
            .assistant
            .settings
            .provider(id)
            .and_then(|p| p.key_slot.clone())
        else {
            return;
        };
        let _ = self.assistant.secrets.delete_secret(&slot);
        self.assistant.key_drafts.remove(id);
        self.platform_requests
            .push(PlatformRequest::AssistantSecretDelete { slot });
    }

    /// Ask the host once for every provider key, so Preferences can say which
    /// providers have one. Keys stay in the keychain and in memory only.
    pub(crate) fn ensure_provider_keys_requested(&mut self) {
        if !self.show_ai_features {
            return;
        }
        let slots: Vec<String> = self
            .assistant
            .settings
            .providers
            .iter()
            .filter_map(|p| p.key_slot.clone())
            .collect();
        for slot in slots {
            self.request_secret_slot(slot);
        }
    }

    /// Open Preferences on the AI page, over the open document or on Home.
    pub fn open_ai_preferences(&mut self) {
        self.set_prefs_category(PrefsCategory::Ai);
        if self.view == crate::app::types::AppView::Workspace {
            self.preferences_open = true;
        } else {
            self.home_section = crate::app::types::HomeSection::Preferences;
        }
    }
}
