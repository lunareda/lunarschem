// SPDX-License-Identifier: GPL-3.0-or-later
//! Provider-agnostic conversation types, engine tool projection, and wire
//! protocol adapters for OpenAI-compatible (`/v1/chat/completions`) and
//! Anthropic (`/v1/messages`) endpoints.

use ferroschem_engine::command_catalog;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AssistantError;
use crate::config::{AssistantConfig, ProviderKind};
use crate::secrets::SecretString;
use crate::transport::{HttpHeader, HttpRequest, HttpResponse};

/// Anthropic API version header sent to `/v1/messages`.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
/// Maximum error snippet length surfaced from a failed HTTP response.
const MAX_ERROR_BODY_CHARS: usize = 512;

/// Conversation participant role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    Tool,
}

/// A tool invocation requested by the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// The structured result of executing one [`ToolCall`] against `ferroschem-engine`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    pub tool_call_id: String,
    pub name: String,
    pub is_error: bool,
    pub content: Value,
}

/// One entry in an [`crate::AssistantSession`] conversation history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_results: Vec<ToolResult>,
}

impl ChatMessage {
    #[must_use]
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            text: text.into(),
            tool_calls: Vec::new(),
            tool_results: Vec::new(),
        }
    }

    #[must_use]
    pub fn assistant(text: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: Role::Assistant,
            text: text.into(),
            tool_calls,
            tool_results: Vec::new(),
        }
    }

    #[must_use]
    pub fn tool_results(results: Vec<ToolResult>) -> Self {
        Self {
            role: Role::Tool,
            text: String::new(),
            tool_calls: Vec::new(),
            tool_results: results,
        }
    }
}

/// Parsed response from one model completion call.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelReply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
}

/// Provider-neutral tool schema projected from `ferroschem_engine::command_catalog()`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolDefinition {
    pub name: String,
    pub command_id: &'static str,
    pub description: String,
    pub mutates_document: bool,
    pub parameters: Value,
}

/// Map a dotted engine command id (`sch.wire.add`) to a provider-safe tool name (`sch_wire_add`).
#[must_use]
pub fn command_id_to_tool_name(command_id: &str) -> String {
    command_id.replace('.', "_")
}

/// Return `false` for engine commands that an AI model must never invoke on its own
/// (such as disabling review-before-apply, self-approving staged edits, or overwriting
/// the open document via `doc.load`).
#[must_use]
pub fn is_assistant_allowed_command(command_id: &str) -> bool {
    !matches!(
        command_id,
        "ai.config.set"
            | "ai.proposal.approve"
            | "ai.proposal.reject"
            | "doc.load"
            | "doc.new"
            | "edit.undo"
            | "edit.redo"
            | "edit.history.goto"
            | "sim.veriloga.compile"
            | "sim.xspice.compile"
            | "layout.load"
    ) && !command_id.starts_with("verify.")
}

/// Resolve an underscore tool name (`sch_wire_add`) or dotted id (`sch.wire.add`)
/// back to the canonical static engine command id.
#[must_use]
pub fn tool_name_to_command_id(tool_name: &str) -> Option<&'static str> {
    command_catalog().into_iter().find_map(|meta| {
        if meta.id == tool_name || command_id_to_tool_name(meta.id) == tool_name {
            Some(meta.id)
        } else {
            None
        }
    })
}

/// Project all assistant-permitted commands from `command_catalog()` into tool definitions.
#[must_use]
pub fn assistant_tools_from_catalog() -> Vec<ToolDefinition> {
    command_catalog()
        .into_iter()
        .filter(|meta| is_assistant_allowed_command(meta.id))
        .map(|meta| {
            let safety_note = if meta.mutates_document {
                " [mutating: grouped & staged when review-before-apply is on]"
            } else {
                ""
            };
            ToolDefinition {
                name: command_id_to_tool_name(meta.id),
                command_id: meta.id,
                description: format!("[{}] {}{safety_note}", meta.id, meta.label),
                mutates_document: meta.mutates_document,
                parameters: meta.params_schema,
            }
        })
        .collect()
}

/// Build an outgoing [`HttpRequest`] for the configured [`ProviderKind`].
pub fn build_provider_request(
    config: &AssistantConfig,
    api_key: Option<&SecretString>,
    messages: &[ChatMessage],
    tools: &[ToolDefinition],
) -> Result<HttpRequest, AssistantError> {
    config.validate()?;
    match config.provider {
        ProviderKind::OpenAiCompatible => build_openai_request(config, api_key, messages, tools),
        ProviderKind::Anthropic => build_anthropic_request(config, api_key, messages, tools),
    }
}

/// Parse an [`HttpResponse`] according to the configured [`ProviderKind`].
pub fn parse_provider_response(
    provider: ProviderKind,
    response: &HttpResponse,
) -> Result<ModelReply, AssistantError> {
    if !(200..300).contains(&response.status) {
        let snippet = truncate_chars(&response.body, MAX_ERROR_BODY_CHARS);
        return Err(AssistantError::Protocol(format!(
            "provider returned HTTP {}: {}",
            response.status, snippet
        )));
    }
    match provider {
        ProviderKind::OpenAiCompatible => parse_openai_response(&response.body),
        ProviderKind::Anthropic => parse_anthropic_response(&response.body),
    }
}

fn build_openai_request(
    config: &AssistantConfig,
    api_key: Option<&SecretString>,
    messages: &[ChatMessage],
    tools: &[ToolDefinition],
) -> Result<HttpRequest, AssistantError> {
    let mut headers = vec![HttpHeader::new("Content-Type", "application/json")];
    if let Some(secret) = api_key.filter(|s| !s.is_blank()) {
        headers.push(HttpHeader::new(
            "Authorization",
            format!("Bearer {}", secret.expose()),
        ));
    }

    let mut wire_messages: Vec<Value> = Vec::with_capacity(messages.len() + 1);
    if !config.system_prompt.trim().is_empty() {
        wire_messages.push(json!({
            "role": "system",
            "content": config.system_prompt,
        }));
    }

    for msg in messages {
        match msg.role {
            Role::User => {
                wire_messages.push(json!({
                    "role": "user",
                    "content": msg.text,
                }));
            }
            Role::Assistant => {
                let mut obj = serde_json::Map::new();
                obj.insert("role".to_owned(), Value::String("assistant".to_owned()));
                if msg.text.is_empty() && !msg.tool_calls.is_empty() {
                    obj.insert("content".to_owned(), Value::Null);
                } else {
                    obj.insert("content".to_owned(), Value::String(msg.text.clone()));
                }
                if !msg.tool_calls.is_empty() {
                    let calls: Result<Vec<Value>, AssistantError> = msg
                        .tool_calls
                        .iter()
                        .map(|tc| {
                            let args_str = serde_json::to_string(&tc.arguments).map_err(|e| {
                                AssistantError::Protocol(format!(
                                    "failed to serialize tool arguments: {e}"
                                ))
                            })?;
                            Ok(json!({
                                "id": tc.id,
                                "type": "function",
                                "function": {
                                    "name": tc.name,
                                    "arguments": args_str,
                                }
                            }))
                        })
                        .collect();
                    obj.insert("tool_calls".to_owned(), Value::Array(calls?));
                }
                wire_messages.push(Value::Object(obj));
            }
            Role::Tool => {
                for res in &msg.tool_results {
                    let content_str = serde_json::to_string(&res.content).map_err(|e| {
                        AssistantError::Protocol(format!("failed to serialize tool result: {e}"))
                    })?;
                    wire_messages.push(json!({
                        "role": "tool",
                        "tool_call_id": res.tool_call_id,
                        "content": content_str,
                    }));
                }
            }
        }
    }

    let wire_tools: Vec<Value> = tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                }
            })
        })
        .collect();

    let mut payload = json!({
        "model": config.model,
        "max_tokens": config.max_tokens,
        "messages": wire_messages,
    });
    if !wire_tools.is_empty()
        && let Some(map) = payload.as_object_mut()
    {
        map.insert("tools".to_owned(), Value::Array(wire_tools));
    }

    let body = serde_json::to_string(&payload).map_err(|e| {
        AssistantError::Protocol(format!("failed to encode OpenAI request JSON: {e}"))
    })?;

    Ok(HttpRequest {
        url: config.endpoint_url.trim().to_owned(),
        headers,
        body,
    })
}

fn parse_openai_response(body: &str) -> Result<ModelReply, AssistantError> {
    let root: Value = serde_json::from_str(body)
        .map_err(|e| AssistantError::Protocol(format!("invalid OpenAI JSON response: {e}")))?;
    let choice = root
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| AssistantError::Protocol("OpenAI response missing `choices[0]`".into()))?;
    let finish_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let message = choice
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(|| AssistantError::Protocol("OpenAI choice missing `message` object".into()))?;

    let text = match message.get("content") {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };

    let mut tool_calls = Vec::new();
    if let Some(raw_calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (idx, item) in raw_calls.iter().enumerate() {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .map_or_else(|| format!("call_{idx}"), str::to_owned);
            let func = item
                .get("function")
                .and_then(Value::as_object)
                .ok_or_else(|| {
                    AssistantError::Protocol(format!("tool_calls[{idx}] missing `function` object"))
                })?;
            let name = func
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AssistantError::Protocol(format!("tool_calls[{idx}] missing `function.name`"))
                })?
                .to_owned();
            let arguments = match func.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(Value::String(s)) if s.trim().is_empty() => json!({}),
                Some(Value::String(s)) => serde_json::from_str::<Value>(s).map_err(|e| {
                    AssistantError::Protocol(format!(
                        "tool_calls[{idx}] (`{name}`) has invalid JSON arguments: {e}"
                    ))
                })?,
                Some(other) => other.clone(),
            };
            tool_calls.push(ToolCall {
                id,
                name,
                arguments,
            });
        }
    }

    Ok(ModelReply {
        text,
        tool_calls,
        finish_reason,
    })
}

fn build_anthropic_request(
    config: &AssistantConfig,
    api_key: Option<&SecretString>,
    messages: &[ChatMessage],
    tools: &[ToolDefinition],
) -> Result<HttpRequest, AssistantError> {
    let mut headers = vec![
        HttpHeader::new("Content-Type", "application/json"),
        HttpHeader::new("anthropic-version", ANTHROPIC_VERSION),
    ];
    if let Some(secret) = api_key.filter(|s| !s.is_blank()) {
        headers.push(HttpHeader::new("x-api-key", secret.expose()));
    }

    let mut wire_messages: Vec<Value> = Vec::with_capacity(messages.len());
    for msg in messages {
        match msg.role {
            Role::User => {
                wire_messages.push(json!({
                    "role": "user",
                    "content": msg.text,
                }));
            }
            Role::Assistant => {
                let mut blocks: Vec<Value> = Vec::new();
                if !msg.text.is_empty() {
                    blocks.push(json!({
                        "type": "text",
                        "text": msg.text,
                    }));
                }
                for tc in &msg.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments,
                    }));
                }
                wire_messages.push(json!({
                    "role": "assistant",
                    "content": blocks,
                }));
            }
            Role::Tool => {
                let blocks: Result<Vec<Value>, AssistantError> = msg
                    .tool_results
                    .iter()
                    .map(|res| {
                        let content_str = serde_json::to_string(&res.content).map_err(|e| {
                            AssistantError::Protocol(format!(
                                "failed to serialize tool result: {e}"
                            ))
                        })?;
                        Ok(json!({
                            "type": "tool_result",
                            "tool_use_id": res.tool_call_id,
                            "content": content_str,
                            "is_error": res.is_error,
                        }))
                    })
                    .collect();
                wire_messages.push(json!({
                    "role": "user",
                    "content": blocks?,
                }));
            }
        }
    }

    let wire_tools: Vec<Value> = tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.parameters,
            })
        })
        .collect();

    let mut payload = json!({
        "model": config.model,
        "max_tokens": config.max_tokens,
        "messages": wire_messages,
    });
    if let Some(map) = payload.as_object_mut() {
        if !config.system_prompt.trim().is_empty() {
            map.insert(
                "system".to_owned(),
                Value::String(config.system_prompt.clone()),
            );
        }
        if !wire_tools.is_empty() {
            map.insert("tools".to_owned(), Value::Array(wire_tools));
        }
    }

    let body = serde_json::to_string(&payload).map_err(|e| {
        AssistantError::Protocol(format!("failed to encode Anthropic request JSON: {e}"))
    })?;

    Ok(HttpRequest {
        url: config.endpoint_url.trim().to_owned(),
        headers,
        body,
    })
}

fn parse_anthropic_response(body: &str) -> Result<ModelReply, AssistantError> {
    let root: Value = serde_json::from_str(body)
        .map_err(|e| AssistantError::Protocol(format!("invalid Anthropic JSON response: {e}")))?;
    let content = root
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AssistantError::Protocol("Anthropic response missing `content` array".into())
        })?;
    let finish_reason = root
        .get("stop_reason")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let mut text_parts: Vec<&str> = Vec::new();
    let mut tool_calls = Vec::new();
    for (idx, block) in content.iter().enumerate() {
        let kind = block.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "text" => {
                if let Some(s) = block.get("text").and_then(Value::as_str) {
                    text_parts.push(s);
                }
            }
            "tool_use" => {
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .map_or_else(|| format!("toolu_{idx}"), str::to_owned);
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        AssistantError::Protocol(format!("content[{idx}] tool_use missing `name`"))
                    })?
                    .to_owned();
                let arguments = block.get("input").cloned().unwrap_or_else(|| json!({}));
                tool_calls.push(ToolCall {
                    id,
                    name,
                    arguments,
                });
            }
            _ => {}
        }
    }

    Ok(ModelReply {
        text: text_parts.join("\n"),
        tool_calls,
        finish_reason,
    })
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_projection_excludes_self_approval_and_config_bypass() {
        let tools = assistant_tools_from_catalog();
        assert!(!tools.is_empty());
        assert!(tools.iter().any(|t| t.command_id == "net.list"));
        assert!(tools.iter().any(|t| t.command_id == "edit.batch"));
        assert!(tools.iter().any(|t| t.command_id == "ai.proposal.stage"));
        assert!(tools.iter().any(|t| t.command_id == "ai.proposal.list"));

        // Safety-critical exclusions: the model must never self-approve or disable review.
        for forbidden in [
            "ai.config.set",
            "ai.proposal.approve",
            "ai.proposal.reject",
            "doc.load",
            "edit.undo",
            "sim.veriloga.compile",
            "sim.xspice.compile",
            "layout.load",
            "verify.drc.magic",
        ] {
            assert!(
                !tools.iter().any(|t| t.command_id == forbidden),
                "forbidden command `{forbidden}` leaked into assistant tool list"
            );
        }
    }

    #[test]
    fn openai_request_and_response_round_trip_tool_calls() -> Result<(), Box<dyn std::error::Error>>
    {
        let cfg = AssistantConfig {
            provider: ProviderKind::OpenAiCompatible,
            endpoint_url: "https://api.example.com/v1/chat/completions".to_owned(),
            model: "gpt-4o-mini".to_owned(),
            ..AssistantConfig::default()
        };
        let key = SecretString::new("sk-test-key");
        let msgs = vec![ChatMessage::user("Add a 10k resistor")];
        let tools = assistant_tools_from_catalog();
        let req = build_provider_request(&cfg, Some(&key), &msgs, &tools)?;

        assert!(
            req.headers
                .iter()
                .any(|h| h.name == "Authorization" && h.value == "Bearer sk-test-key")
        );
        let parsed_body: Value = serde_json::from_str(&req.body)?;
        assert_eq!(parsed_body["model"], json!("gpt-4o-mini"));
        assert_eq!(parsed_body["messages"][0]["role"], json!("system"));
        assert_eq!(parsed_body["messages"][1]["role"], json!("user"));

        let resp = HttpResponse {
            status: 200,
            body: json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_1",
                            "type": "function",
                            "function": {
                                "name": "sch_wire_add",
                                "arguments": "{\"a\":[0,0],\"b\":[40,0]}"
                            }
                        }]
                    }
                }]
            })
            .to_string(),
        };
        let reply = parse_provider_response(ProviderKind::OpenAiCompatible, &resp)?;
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].id, "call_1");
        assert_eq!(reply.tool_calls[0].name, "sch_wire_add");
        assert_eq!(reply.tool_calls[0].arguments["b"], json!([40, 0]));
        Ok(())
    }

    #[test]
    fn anthropic_request_and_response_handle_tool_use_and_http_errors()
    -> Result<(), Box<dyn std::error::Error>> {
        let cfg = AssistantConfig {
            provider: ProviderKind::Anthropic,
            endpoint_url: "https://api.anthropic.com/v1/messages".to_owned(),
            model: "claude-sonnet-4-20250514".to_owned(),
            ..AssistantConfig::default()
        };
        let key = SecretString::new("ant-test-key");
        let msgs = vec![
            ChatMessage::user("List nets"),
            ChatMessage::assistant(
                "Checking nets.",
                vec![ToolCall {
                    id: "toolu_1".to_owned(),
                    name: "net_list".to_owned(),
                    arguments: json!({}),
                }],
            ),
            ChatMessage::tool_results(vec![ToolResult {
                tool_call_id: "toolu_1".to_owned(),
                name: "net_list".to_owned(),
                is_error: false,
                content: json!({ "nets": [] }),
            }]),
        ];
        let req = build_provider_request(&cfg, Some(&key), &msgs, &[])?;
        assert!(
            req.headers
                .iter()
                .any(|h| h.name == "x-api-key" && h.value == "ant-test-key")
        );
        let parsed: Value = serde_json::from_str(&req.body)?;
        assert_eq!(
            parsed["messages"][1]["content"][1]["type"],
            json!("tool_use")
        );
        assert_eq!(
            parsed["messages"][2]["content"][0]["type"],
            json!("tool_result")
        );

        let ok_resp = HttpResponse {
            status: 200,
            body: json!({
                "stop_reason": "tool_use",
                "content": [
                    { "type": "text", "text": "Inspecting schematic." },
                    { "type": "tool_use", "id": "toolu_2", "name": "doc_instances", "input": {} }
                ]
            })
            .to_string(),
        };
        let reply = parse_provider_response(ProviderKind::Anthropic, &ok_resp)?;
        assert_eq!(reply.text, "Inspecting schematic.");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].name, "doc_instances");

        let err_resp = HttpResponse {
            status: 401,
            body: "{\"error\":\"invalid_api_key\"}".to_owned(),
        };
        assert!(matches!(
            parse_provider_response(ProviderKind::Anthropic, &err_resp),
            Err(AssistantError::Protocol(_))
        ));
        Ok(())
    }
}
