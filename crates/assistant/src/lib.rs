// SPDX-License-Identifier: GPL-3.0-or-later
//! UI-independent BYOA assistant connectors, secret storage abstraction, and
//! safe tool-calling controller over `ferroschem-engine` (layer L3, ADR 0007).
//!
//! This crate bundles **no** model and **no** API key, contains zero UI
//! dependencies, and compiles cleanly to `wasm32-unknown-unknown`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod acp;
pub mod chats;
pub mod config;
mod context_fit;
pub mod controller;
pub mod limits;
pub mod local;
pub mod protocol;
pub mod providers;
pub mod secrets;
pub mod transport;

pub use config::{
    AssistantConfig, DEFAULT_API_KEY_SLOT, DEFAULT_MAX_TOKENS, DEFAULT_MAX_TOOL_ROUNDS,
    DEFAULT_SYSTEM_PROMPT, MAX_COMPLETION_TOKENS, MAX_TOOL_ROUNDS, ProviderKind,
};
pub use controller::{AssistantSession, StepState, TurnOutcome};
pub use limits::{LimitSource, ModelLimits};
pub use protocol::{
    ChatMessage, ModelReply, Role, ToolCall, ToolDefinition, ToolResult,
    assistant_tools_from_catalog, build_provider_request, command_id_to_tool_name,
    is_assistant_allowed_command, parse_provider_response, tool_name_to_command_id,
};
pub use providers::{AiProvider, AiProviderKind, AiSettings};
pub use secrets::{MemorySecretStore, SecretStore, SecretString};
pub use transport::{ChatTransport, HttpHeader, HttpRequest, HttpResponse};

/// Structured errors returned by the assistant subsystem.
#[derive(Debug, thiserror::Error)]
pub enum AssistantError {
    #[error("invalid assistant config: {0}")]
    InvalidConfig(String),
    #[error("secret store error: {0}")]
    SecretStore(String),
    #[error("transport error: {0}")]
    Transport(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("assistant exceeded maximum tool rounds ({0})")]
    TurnLimitExceeded(usize),
}
