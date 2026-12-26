// SPDX-License-Identifier: GPL-3.0-or-later
//! Client side of the Agent Client Protocol (ACP), without I/O.
//!
//! An AI coding assistant that speaks ACP runs as a child process and
//! exchanges JSON-RPC 2.0 messages with LunarSchem, one per line, over its
//! standard input and output. [`AcpClient`] builds the lines to send and turns
//! the lines that come back into [`AcpEvent`]s for the panel. The host owns the
//! process; this type never touches it, so the protocol can be tested with
//! plain strings and the crate still builds for `wasm32`.
//!
//! LunarSchem offers the assistant no file or terminal access of its own (all
//! `clientCapabilities` are `false`). The assistant reaches the schematic only
//! through the LunarSchem MCP server named in `session/new`, which runs in
//! assistant mode, so every document change waits in review-before-apply.
//!
//! The assistant brings its own models; the ones it offers, and switching
//! between them, are read and built in [`models`]. Questions it asks the user
//! as a small form (`elicitation/create`) are read and answered in [`forms`].

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

mod forms;
mod models;

pub use forms::{
    FormField, FormFieldKind, FormOption, FormReply, FormValue, MAX_FORM_FIELDS, MAX_FORM_OPTIONS,
    MAX_FORM_TEXT_CHARS,
};
pub use models::{AgentModel, MAX_MODELS};

/// Protocol version LunarSchem speaks.
pub const ACP_PROTOCOL_VERSION: u64 = 1;
/// Longest piece of agent text kept from one message.
const MAX_TEXT_CHARS: usize = 64 * 1024;
/// Longest title, status, id or option name kept.
const MAX_LABEL_CHARS: usize = 200;
/// Most choices kept from one permission request.
const MAX_CHOICES: usize = 8;
const METHOD_NOT_FOUND: i64 = -32601;

/// One MCP server the assistant should start for this session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentMcpServer {
    pub name: String,
    /// Absolute path of the program.
    pub command: String,
    pub args: Vec<String>,
}

/// One answer the assistant offers for a permission request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionChoice {
    pub option_id: String,
    pub name: String,
    /// True for "allow once"; false for "reject once".
    pub allows: bool,
}

/// Something the panel should show or know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpEvent {
    /// The session is open and prompts can be sent.
    SessionReady,
    AgentText(String),
    AgentThought(String),
    ToolCall {
        id: String,
        title: String,
        status: String,
    },
    ToolCallStatus {
        id: String,
        status: String,
    },
    Plan(Vec<String>),
    /// The assistant asks before using one of its own tools. Only "once"
    /// choices are passed on; "always" choices are left out on purpose.
    PermissionRequested {
        request_key: String,
        title: String,
        choices: Vec<PermissionChoice>,
    },
    /// The assistant asks the user a question as a small form. Answered with
    /// [`AcpClient::answer_form`]; a stopped turn cancels it.
    FormRequested {
        request_key: String,
        message: String,
        fields: Vec<FormField>,
    },
    TurnEnded {
        stop_reason: String,
    },
    /// The models the assistant offers and the one it uses, when the session
    /// opens, after a switch and whenever the assistant changes them.
    ModelsOffered {
        current: Option<String>,
        models: Vec<AgentModel>,
    },
    /// A model switch was refused; the session and any turn go on.
    ModelSwitchFailed(String),
    Error(String),
    /// The process ended (added by the host, never by [`AcpClient`]).
    Stopped(String),
}

/// What one incoming line led to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AcpStep {
    pub events: Vec<AcpEvent>,
    /// Lines to write to the assistant's standard input, in order.
    pub send: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    Initialize,
    NewSession,
    Prompt,
    SetModel { model_id: String },
}

/// Protocol state for one assistant process.
#[derive(Debug)]
pub struct AcpClient {
    next_id: u64,
    pending: BTreeMap<u64, Pending>,
    session_id: Option<String>,
    cwd: String,
    mcp_servers: Vec<AgentMcpServer>,
    queued_prompt: Option<String>,
    turn_active: bool,
    /// Open permission requests: key -> (request id, choices offered).
    permissions: BTreeMap<String, (Value, Vec<PermissionChoice>)>,
    forms: forms::FormState,
    models: models::ModelState,
}

impl AcpClient {
    /// A client for a session in folder `cwd` (absolute) with `mcp_servers`.
    #[must_use]
    pub fn new(cwd: impl Into<String>, mcp_servers: Vec<AgentMcpServer>) -> Self {
        Self {
            next_id: 1,
            pending: BTreeMap::new(),
            session_id: None,
            cwd: cwd.into(),
            mcp_servers,
            queued_prompt: None,
            turn_active: false,
            permissions: BTreeMap::new(),
            forms: forms::FormState::default(),
            models: models::ModelState::default(),
        }
    }

    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.session_id.is_some()
    }

    #[must_use]
    pub const fn is_turn_active(&self) -> bool {
        self.turn_active || self.queued_prompt.is_some()
    }

    /// The first line to send: `initialize`.
    pub fn start(&mut self, client_version: &str) -> String {
        self.request(
            Pending::Initialize,
            "initialize",
            json!({
                "protocolVersion": ACP_PROTOCOL_VERSION,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false,
                    "elicitation": { "form": {} },
                },
                "clientInfo": {
                    "name": "lunarschem",
                    "title": "LunarSchem",
                    "version": client_version,
                },
            }),
        )
    }

    /// Send `text` as the next prompt. Before the session is open the prompt
    /// waits and goes out once it is (`Ok(None)`).
    pub fn prompt(&mut self, text: &str) -> Result<Option<String>, String> {
        if self.is_turn_active() {
            return Err("the assistant is still answering".to_owned());
        }
        let text = text.trim();
        if text.is_empty() {
            return Err("prompt must not be empty".to_owned());
        }
        if self.session_id.is_none() {
            self.queued_prompt = Some(text.to_owned());
            return Ok(None);
        }
        Ok(Some(self.prompt_line(text)))
    }

    /// Ask the assistant to use `model_id`, one of the models it offered.
    /// Before the session is open the pick is remembered and tried as soon as
    /// it opens, before a waiting prompt, if the assistant offers that model
    /// (`Ok(None)`); picking the model in use also sends nothing. The answer
    /// arrives as [`AcpEvent::ModelsOffered`] or [`AcpEvent::ModelSwitchFailed`].
    pub fn set_model(&mut self, model_id: &str) -> Result<Option<String>, String> {
        let model_id = model_id.trim();
        if model_id.is_empty() {
            return Err("model must not be empty".to_owned());
        }
        let Some(session_id) = self.session_id.clone() else {
            self.models.pending_pick = Some(clip(model_id, MAX_LABEL_CHARS));
            return Ok(None);
        };
        if self.models.current.as_deref() == Some(model_id) {
            return Ok(None);
        }
        let (method, params) = self.models.switch_request(&session_id, model_id)?;
        let kind = Pending::SetModel {
            model_id: model_id.to_owned(),
        };
        Ok(Some(self.request(kind, method, params)))
    }

    /// Stop the current turn: a `session/cancel` notification, and a
    /// "cancelled" answer to every open permission request and form, as the
    /// protocol asks.
    pub fn cancel(&mut self) -> Vec<String> {
        self.queued_prompt = None;
        let mut out: Vec<String> = std::mem::take(&mut self.permissions)
            .into_values()
            .map(|(id, _)| response(&id, json!({ "outcome": { "outcome": "cancelled" } })))
            .collect();
        out.extend(self.forms.cancel_all());
        if let (true, Some(session_id)) = (self.turn_active, &self.session_id) {
            out.push(line(&json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": { "sessionId": session_id },
            })));
        }
        out
    }

    /// Answer the permission request `request_key` with the offered choice
    /// `option_id`, or with "cancelled" when `option_id` is `None`. Returns
    /// `None` for a request that is not open or a choice it did not offer.
    pub fn answer_permission(
        &mut self,
        request_key: &str,
        option_id: Option<&str>,
    ) -> Option<String> {
        let (id, choices) = self.permissions.get(request_key)?;
        let outcome = match option_id {
            Some(chosen) => {
                choices.iter().find(|c| c.option_id == chosen)?;
                json!({ "outcome": "selected", "optionId": chosen })
            }
            None => json!({ "outcome": "cancelled" }),
        };
        let reply = response(id, json!({ "outcome": outcome }));
        self.permissions.remove(request_key);
        Some(reply)
    }

    /// Answer the form `request_key`. Returns `None` for a form that is not
    /// open or an answer that does not fit its fields.
    pub fn answer_form(&mut self, request_key: &str, reply: &FormReply) -> Option<String> {
        self.forms.answer(request_key, reply)
    }

    /// Handle one line from the assistant's standard output. Lines that are
    /// not JSON objects are ignored (some assistants log there).
    pub fn handle_line(&mut self, text: &str) -> AcpStep {
        let mut step = AcpStep::default();
        let Ok(Value::Object(msg)) = serde_json::from_str::<Value>(text.trim()) else {
            return step;
        };
        let method = msg.get("method").and_then(Value::as_str);
        match (method, msg.get("id")) {
            (None, Some(id)) => self.handle_response(id, &msg, &mut step),
            (Some(method), Some(id)) => self.handle_agent_request(method, id, &msg, &mut step),
            (Some("session/update"), None) => self.handle_update(&msg, &mut step),
            _ => {}
        }
        step
    }

    fn handle_response(&mut self, id: &Value, msg: &Map<String, Value>, step: &mut AcpStep) {
        let Some(kind) = id.as_u64().and_then(|n| self.pending.remove(&n)) else {
            return;
        };
        if let Some(err) = msg.get("error") {
            let text = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the assistant reported an error");
            let text = clip(text, MAX_TEXT_CHARS);
            match kind {
                Pending::Prompt => self.turn_active = false,
                // The session never opened, so a waiting prompt cannot go out.
                Pending::Initialize | Pending::NewSession => self.queued_prompt = None,
                Pending::SetModel { .. } => {
                    step.events.push(AcpEvent::ModelSwitchFailed(text));
                    return;
                }
            }
            step.events.push(AcpEvent::Error(text));
            return;
        }
        let result = msg.get("result").unwrap_or(&Value::Null);
        match kind {
            Pending::Initialize => {
                let version = result.get("protocolVersion").and_then(Value::as_u64);
                if version != Some(ACP_PROTOCOL_VERSION) {
                    step.events.push(AcpEvent::Error(format!(
                        "the assistant speaks protocol version {}, LunarSchem speaks {ACP_PROTOCOL_VERSION}",
                        version.map_or_else(|| "?".to_owned(), |v| v.to_string())
                    )));
                    return;
                }
                let params = self.new_session_params();
                step.send
                    .push(self.request(Pending::NewSession, "session/new", params));
            }
            Pending::NewSession => {
                let Some(id) = result.get("sessionId").and_then(Value::as_str) else {
                    step.events.push(AcpEvent::Error(
                        "the assistant opened no session".to_owned(),
                    ));
                    return;
                };
                self.session_id = Some(clip(id, MAX_LABEL_CHARS));
                step.events.push(AcpEvent::SessionReady);
                if self.models.read_session_result(result) {
                    step.events.push(self.models.event());
                }
                // A model picked while the session opened goes first; one the
                // assistant does not offer is dropped (the event above shows
                // what it uses instead).
                if let Some(pick) = self.models.pending_pick.take()
                    && let Ok(Some(line)) = self.set_model(&pick)
                {
                    step.send.push(line);
                }
                if let Some(text) = self.queued_prompt.take() {
                    step.send.push(self.prompt_line(&text));
                }
            }
            Pending::Prompt => {
                self.turn_active = false;
                let reason = result
                    .get("stopReason")
                    .and_then(Value::as_str)
                    .unwrap_or("end_turn");
                step.events.push(AcpEvent::TurnEnded {
                    stop_reason: clip(reason, MAX_LABEL_CHARS),
                });
            }
            Pending::SetModel { model_id } => {
                self.models.switched(model_id, result);
                step.events.push(self.models.event());
            }
        }
    }

    fn handle_agent_request(
        &mut self,
        method: &str,
        id: &Value,
        msg: &Map<String, Value>,
        step: &mut AcpStep,
    ) {
        let params = msg.get("params").unwrap_or(&Value::Null);
        let form = params.get("mode").and_then(Value::as_str) == Some("form");
        match method {
            _ if !self.is_our_session(params) => {}
            "session/request_permission" => return self.ask_permission(id, params, step),
            "elicitation/create" if form => return self.forms.ask(id, params, step),
            _ => {}
        }
        // LunarSchem offers no files, terminals or other client methods.
        step.send.push(line(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": METHOD_NOT_FOUND, "message": format!("LunarSchem does not offer `{}`", clip(method, MAX_LABEL_CHARS)) },
        })));
    }

    fn ask_permission(&mut self, id: &Value, params: &Value, step: &mut AcpStep) {
        let title = params
            .pointer("/toolCall/title")
            .and_then(Value::as_str)
            .unwrap_or("use one of its tools");
        let choices: Vec<PermissionChoice> = params
            .get("options")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|opt| {
                let allows = match opt.get("kind").and_then(Value::as_str)? {
                    "allow_once" => true,
                    "reject_once" => false,
                    _ => return None,
                };
                Some(PermissionChoice {
                    option_id: clip(
                        opt.get("optionId").and_then(Value::as_str)?,
                        MAX_LABEL_CHARS,
                    ),
                    name: clip(
                        opt.get("name").and_then(Value::as_str).unwrap_or(""),
                        MAX_LABEL_CHARS,
                    ),
                    allows,
                })
            })
            .take(MAX_CHOICES)
            .collect();
        let request_key = clip(&id.to_string(), MAX_LABEL_CHARS);
        self.permissions
            .insert(request_key.clone(), (id.clone(), choices.clone()));
        step.events.push(AcpEvent::PermissionRequested {
            request_key,
            title: clip(title, MAX_LABEL_CHARS),
            choices,
        });
    }

    fn handle_update(&mut self, msg: &Map<String, Value>, step: &mut AcpStep) {
        let params = msg.get("params").unwrap_or(&Value::Null);
        if !self.is_our_session(params) {
            return;
        }
        let Some(update) = params.get("update") else {
            return;
        };
        let text_of = |u: &Value| {
            u.pointer("/content/text")
                .and_then(Value::as_str)
                .map(|t| clip(t, MAX_TEXT_CHARS))
        };
        let label = |u: &Value, key: &str| {
            u.get(key)
                .and_then(Value::as_str)
                .map(|t| clip(t, MAX_LABEL_CHARS))
        };
        let event = match update.get("sessionUpdate").and_then(Value::as_str) {
            Some("agent_message_chunk") => text_of(update).map(AcpEvent::AgentText),
            Some("agent_thought_chunk") => text_of(update).map(AcpEvent::AgentThought),
            Some("tool_call") => Some(AcpEvent::ToolCall {
                id: label(update, "toolCallId").unwrap_or_default(),
                title: label(update, "title").unwrap_or_default(),
                status: label(update, "status").unwrap_or_else(|| "pending".to_owned()),
            }),
            Some("tool_call_update") => {
                label(update, "status").map(|status| AcpEvent::ToolCallStatus {
                    id: label(update, "toolCallId").unwrap_or_default(),
                    status,
                })
            }
            Some("config_option_update") => update
                .get("configOptions")
                .filter(|options| self.models.read_config_options(options))
                .map(|_| self.models.event()),
            Some("plan") => update
                .get("entries")
                .and_then(Value::as_array)
                .map(|entries| {
                    AcpEvent::Plan(
                        entries
                            .iter()
                            .filter_map(|e| label(e, "content"))
                            .take(MAX_CHOICES * 4)
                            .collect(),
                    )
                }),
            _ => None,
        };
        step.events.extend(event);
    }

    fn is_our_session(&self, params: &Value) -> bool {
        self.session_id.as_deref().is_some()
            && params.get("sessionId").and_then(Value::as_str) == self.session_id.as_deref()
    }

    fn new_session_params(&self) -> Value {
        let servers: Vec<Value> = self
            .mcp_servers
            .iter()
            .map(|s| json!({ "name": s.name, "command": s.command, "args": s.args, "env": [] }))
            .collect();
        json!({ "cwd": self.cwd, "mcpServers": servers })
    }

    fn prompt_line(&mut self, text: &str) -> String {
        self.turn_active = true;
        let session_id = self.session_id.clone().unwrap_or_default();
        self.request(
            Pending::Prompt,
            "session/prompt",
            json!({ "sessionId": session_id, "prompt": [{ "type": "text", "text": text }] }),
        )
    }

    fn request(&mut self, kind: Pending, method: &str, params: Value) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.pending.insert(id, kind);
        line(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
    }
}

fn response(id: &Value, result: Value) -> String {
    line(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn line(value: &Value) -> String {
    value.to_string()
}

/// At most `max` characters of `text`, without control characters other than
/// newlines and tabs.
fn clip(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .take(max)
        .collect()
}
