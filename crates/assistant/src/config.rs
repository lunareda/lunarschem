// SPDX-License-Identifier: GPL-3.0-or-later
//! Bring-Your-Own-Agent (BYOA) configuration types and validation.
//!
//! [`AssistantConfig`] intentionally stores **no** API key—only a logical
//! keychain slot name (`api_key_slot`)—so it can be safely serialized into UI
//! preferences without ever leaking credentials.

use serde::{Deserialize, Serialize};

use crate::AssistantError;

/// Default logical secret slot in [`crate::SecretStore`].
pub const DEFAULT_API_KEY_SLOT: &str = "ferroschem.assistant.api_key";
/// Default completion token budget per model turn.
pub const DEFAULT_MAX_TOKENS: u32 = 2048;
/// Hard ceiling on requested completion tokens.
pub const MAX_COMPLETION_TOKENS: u32 = 32_768;
/// Default cap on tool-calling loop iterations per user turn.
pub const DEFAULT_MAX_TOOL_ROUNDS: usize = 8;
/// Hard ceiling on tool-calling loop iterations to prevent runaway calls.
pub const MAX_TOOL_ROUNDS: usize = 16;

/// Default system prompt grounding the model on FerroSchem's command & safety model.
pub const DEFAULT_SYSTEM_PROMPT: &str = "\
You are FerroSchem's schematic capture and circuit design assistant. \
Use read-only tools (doc_instances, net_list, net_inspect, netlist_spice, view_render) \
to inspect the active circuit before proposing edits. \
Prefer grouping multi-step schematic edits into one atomic edit_batch call. \
When review-before-apply is enabled, your edits are staged as a diff for the user to approve.";

/// Wire protocol spoken by the user's configured endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// OpenAI `/v1/chat/completions` compatible APIs (OpenAI, Ollama, vLLM, LM Studio, OpenRouter).
    #[default]
    OpenAiCompatible,
    /// Anthropic `/v1/messages` API.
    Anthropic,
}

impl ProviderKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "OpenAI-Compatible",
            Self::Anthropic => "Anthropic",
        }
    }

    #[must_use]
    pub const fn default_endpoint(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "http://127.0.0.1:11434/v1/chat/completions",
            Self::Anthropic => "https://api.anthropic.com/v1/messages",
        }
    }
}

/// User-supplied connection settings for a BYOA endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantConfig {
    pub provider: ProviderKind,
    pub endpoint_url: String,
    pub model: String,
    pub api_key_slot: String,
    pub max_tokens: u32,
    pub max_tool_rounds: usize,
    pub system_prompt: String,
}

impl Default for AssistantConfig {
    fn default() -> Self {
        Self {
            provider: ProviderKind::OpenAiCompatible,
            endpoint_url: ProviderKind::OpenAiCompatible.default_endpoint().to_owned(),
            model: String::new(),
            api_key_slot: DEFAULT_API_KEY_SLOT.to_owned(),
            max_tokens: DEFAULT_MAX_TOKENS,
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
            system_prompt: DEFAULT_SYSTEM_PROMPT.to_owned(),
        }
    }
}

impl AssistantConfig {
    /// Validate that endpoint, model, and loop bounds are safe before making a request.
    pub fn validate(&self) -> Result<(), AssistantError> {
        let url = self.endpoint_url.trim();
        if url.is_empty() {
            return Err(AssistantError::InvalidConfig(
                "endpoint_url must not be empty".into(),
            ));
        }
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(AssistantError::InvalidConfig(
                "endpoint_url must start with http:// or https://".into(),
            ));
        }
        if url.chars().any(char::is_control) || url.contains(' ') {
            return Err(AssistantError::InvalidConfig(
                "endpoint_url must not contain spaces or control characters".into(),
            ));
        }
        if self.model.trim().is_empty() {
            return Err(AssistantError::InvalidConfig(
                "model name must not be empty".into(),
            ));
        }
        if self.max_tokens == 0 || self.max_tokens > MAX_COMPLETION_TOKENS {
            return Err(AssistantError::InvalidConfig(format!(
                "max_tokens must be between 1 and {MAX_COMPLETION_TOKENS}"
            )));
        }
        if self.max_tool_rounds == 0 || self.max_tool_rounds > MAX_TOOL_ROUNDS {
            return Err(AssistantError::InvalidConfig(format!(
                "max_tool_rounds must be between 1 and {MAX_TOOL_ROUNDS}"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_endpoint_model_and_bounds() {
        let mut cfg = AssistantConfig::default();
        // Default has empty model until the user picks one (no bundled model!).
        assert!(matches!(
            cfg.validate(),
            Err(AssistantError::InvalidConfig(_))
        ));

        cfg.model = "qwen2.5-coder:7b".to_owned();
        assert!(cfg.validate().is_ok());

        cfg.endpoint_url = "file:///etc/passwd".to_owned();
        assert!(matches!(
            cfg.validate(),
            Err(AssistantError::InvalidConfig(_))
        ));

        cfg.endpoint_url = "https://api.example.com/v1/chat/completions".to_owned();
        cfg.max_tool_rounds = MAX_TOOL_ROUNDS + 1;
        assert!(matches!(
            cfg.validate(),
            Err(AssistantError::InvalidConfig(_))
        ));

        cfg.max_tool_rounds = 4;
        cfg.max_tokens = 0;
        assert!(matches!(
            cfg.validate(),
            Err(AssistantError::InvalidConfig(_))
        ));
    }
}
