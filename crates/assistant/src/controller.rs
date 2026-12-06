// SPDX-License-Identifier: GPL-3.0-or-later
//! Stateful [`AssistantSession`] orchestrating multi-round BYOA tool loops
//! safely over `ferroschem_engine::Session`.
//!
//! Safety guarantees enforced here:
//! 1. Read-only inspection commands execute immediately so the model can verify
//!    instances, nets, SPICE netlists, and visuals.
//! 2. Forbidden commands (`ai.config.set`, `ai.proposal.approve`,
//!    `ai.proposal.reject`, `doc.load`, `edit.undo`/`redo`/`history.goto`) are
//!    always rejected with an explicit tool error.
//! 3. All mutating tool calls emitted in a single assistant turn are coalesced
//!    into **one** atomic `edit.batch` tagged `"source": "ai"`. When
//!    `ai.review_before_apply` is enabled, the entire turn becomes one staged
//!    [`ferroschem_engine::StagedProposal`] with a unified diff; when disabled,
//!    it applies as one grouped undo step.

use ferroschem_engine::{Session, command_catalog};
use serde_json::{Value, json};

use crate::AssistantError;
use crate::config::AssistantConfig;
use crate::protocol::{
    ChatMessage, ToolCall, ToolResult, assistant_tools_from_catalog, build_provider_request,
    is_assistant_allowed_command, parse_provider_response, tool_name_to_command_id,
};
use crate::secrets::SecretStore;
use crate::transport::{ChatTransport, HttpRequest, HttpResponse};

/// Maximum JSON byte budget returned for a single tool result to the model
/// (keeps large PNG base64 buffers from blowing up context windows).
const MAX_TOOL_RESULT_BYTES: usize = 32 * 1024;

/// Summary returned when an assistant turn completes with a final reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnOutcome {
    pub reply_text: String,
    pub rounds: usize,
    pub tool_calls_executed: usize,
    pub staged_proposal_ids: Vec<u64>,
}

/// Sans-I/O step result returned by [`AssistantSession::handle_http_response`].
///
/// Desktop worker threads and `wasm32` `fetch` bridges can drive multi-round
/// tool loops non-blockingly without holding a lock on `Session` across I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepState {
    /// Tools were executed safely against `Session`; dispatch `request` next.
    NeedsHttpRequest {
        request: HttpRequest,
        round: usize,
        staged_proposal_ids: Vec<u64>,
    },
    /// The assistant finished the turn with a final reply.
    Complete(TurnOutcome),
}

#[derive(Debug, Clone, Default)]
struct ActiveTurn {
    round: usize,
    tool_calls_executed: usize,
    staged_proposal_ids: Vec<u64>,
}

/// UI-independent conversation controller for FerroSchem's built-in assistant.
#[derive(Debug, Clone)]
pub struct AssistantSession {
    pub config: AssistantConfig,
    messages: Vec<ChatMessage>,
    active_turn: Option<ActiveTurn>,
}

impl Default for AssistantSession {
    fn default() -> Self {
        Self::new(AssistantConfig::default())
    }
}

impl AssistantSession {
    #[must_use]
    pub fn new(config: AssistantConfig) -> Self {
        Self {
            config,
            messages: Vec::new(),
            active_turn: None,
        }
    }

    /// Borrow the conversation message history for rendering in a UI or CLI.
    #[must_use]
    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    /// Return `true` when an async/stepped turn is awaiting an [`HttpResponse`].
    #[must_use]
    pub const fn is_turn_in_flight(&self) -> bool {
        self.active_turn.is_some()
    }

    /// Cancel an in-flight turn (e.g. if transport failed or user clicked Stop).
    pub fn cancel_active_turn(&mut self) {
        self.active_turn = None;
    }

    /// Clear conversation history while keeping [`AssistantConfig`] intact.
    pub fn clear(&mut self) {
        self.messages.clear();
        self.active_turn = None;
    }

    /// Sans-I/O entry point: validate config, append the user prompt, and build
    /// the first [`HttpRequest`] for the host transport to dispatch.
    pub fn begin_user_turn(
        &mut self,
        prompt: impl Into<String>,
        secrets: &dyn SecretStore,
    ) -> Result<HttpRequest, AssistantError> {
        let prompt = prompt.into();
        if prompt.trim().is_empty() {
            return Err(AssistantError::InvalidConfig(
                "user prompt must not be empty".into(),
            ));
        }
        self.config.validate()?;

        let api_key = secrets.get_secret(&self.config.api_key_slot)?;
        let tools = assistant_tools_from_catalog();
        let mut next_messages = self.messages.clone();
        next_messages.push(ChatMessage::user(prompt));

        let request =
            build_provider_request(&self.config, api_key.as_ref(), &next_messages, &tools)?;
        self.messages = next_messages;
        self.active_turn = Some(ActiveTurn {
            round: 1,
            tool_calls_executed: 0,
            staged_proposal_ids: Vec::new(),
        });
        Ok(request)
    }

    /// Sans-I/O continuation: parse `response`, execute any requested tool calls
    /// safely against `session`, and either return the next [`HttpRequest`] or
    /// finish the turn with [`StepState::Complete`].
    pub fn handle_http_response(
        &mut self,
        response: &HttpResponse,
        session: &mut Session,
        secrets: &dyn SecretStore,
    ) -> Result<StepState, AssistantError> {
        let mut turn = self.active_turn.take().ok_or_else(|| {
            AssistantError::Protocol("received HTTP response with no active assistant turn".into())
        })?;
        let reply = parse_provider_response(self.config.provider, response)?;

        self.messages.push(ChatMessage::assistant(
            reply.text.clone(),
            reply.tool_calls.clone(),
        ));

        if reply.tool_calls.is_empty() {
            return Ok(StepState::Complete(TurnOutcome {
                reply_text: reply.text,
                rounds: turn.round,
                tool_calls_executed: turn.tool_calls_executed,
                staged_proposal_ids: turn.staged_proposal_ids,
            }));
        }

        turn.tool_calls_executed = turn
            .tool_calls_executed
            .saturating_add(reply.tool_calls.len());
        let (results, newly_staged) = execute_turn_tool_calls(session, &reply.tool_calls);
        turn.staged_proposal_ids
            .extend(newly_staged.iter().copied());
        self.messages.push(ChatMessage::tool_results(results));

        if turn.round >= self.config.max_tool_rounds {
            return Err(AssistantError::TurnLimitExceeded(
                self.config.max_tool_rounds,
            ));
        }

        turn.round = turn.round.saturating_add(1);
        let next_round = turn.round;
        let api_key = secrets.get_secret(&self.config.api_key_slot)?;
        let tools = assistant_tools_from_catalog();
        let request =
            build_provider_request(&self.config, api_key.as_ref(), &self.messages, &tools)?;
        self.active_turn = Some(turn);

        Ok(StepState::NeedsHttpRequest {
            request,
            round: next_round,
            staged_proposal_ids: newly_staged,
        })
    }

    /// Synchronous convenience wrapper driving [`Self::begin_user_turn`] and
    /// [`Self::handle_http_response`] over a blocking [`ChatTransport`].
    pub fn send_user_message(
        &mut self,
        prompt: impl Into<String>,
        session: &mut Session,
        transport: &mut dyn ChatTransport,
        secrets: &dyn SecretStore,
    ) -> Result<TurnOutcome, AssistantError> {
        let mut next_request = self.begin_user_turn(prompt, secrets)?;
        loop {
            let response = match transport.send(next_request) {
                Ok(resp) => resp,
                Err(err) => {
                    self.cancel_active_turn();
                    return Err(err);
                }
            };
            match self.handle_http_response(&response, session, secrets)? {
                StepState::Complete(outcome) => return Ok(outcome),
                StepState::NeedsHttpRequest { request, .. } => {
                    next_request = request;
                }
            }
        }
    }
}

/// Execute all tool calls from one assistant turn safely:
/// - Forbidden/unknown tools produce structured `is_error: true` results.
/// - Read-only commands execute immediately via `Session::execute`.
/// - Mutating commands are coalesced into one `edit.batch` with `"source": "ai"`
///   so they honor `ai.review_before_apply` and group into a single undo step.
fn execute_turn_tool_calls(
    session: &mut Session,
    calls: &[ToolCall],
) -> (Vec<ToolResult>, Vec<u64>) {
    let catalog = command_catalog();
    let mut results: Vec<Option<ToolResult>> = vec![None; calls.len()];
    let mut staged_ids: Vec<u64> = Vec::new();

    // Pending mutating calls to coalesce into one atomic AI batch: (slot_idx, cmd_id, call).
    let mut mutating_group: Vec<(usize, &'static str, &ToolCall)> = Vec::new();

    for (idx, call) in calls.iter().enumerate() {
        let Some(cmd_id) = tool_name_to_command_id(&call.name) else {
            set_slot(
                &mut results,
                idx,
                error_result(call, format!("unknown tool `{}`", call.name)),
            );
            continue;
        };
        if !is_assistant_allowed_command(cmd_id) {
            set_slot(
                &mut results,
                idx,
                error_result(
                    call,
                    format!(
                        "command `{cmd_id}` is restricted and cannot be executed by the assistant"
                    ),
                ),
            );
            continue;
        }

        let mutates = catalog
            .iter()
            .find(|m| m.id == cmd_id)
            .is_some_and(|m| m.mutates_document);

        if mutates {
            mutating_group.push((idx, cmd_id, call));
        } else {
            let res = match session.execute(cmd_id, &call.arguments) {
                Ok(val) => {
                    if cmd_id == "ai.proposal.stage"
                        && let Some(id) = val.pointer("/proposal/id").and_then(Value::as_u64)
                    {
                        staged_ids.push(id);
                    }
                    ok_result(call, sanitize_tool_output(val))
                }
                Err(err) => error_result(call, err.to_string()),
            };
            set_slot(&mut results, idx, res);
        }
    }

    if !mutating_group.is_empty() {
        run_coalesced_mutating_group(session, &mutating_group, &mut results, &mut staged_ids);
    }

    let final_results = results
        .into_iter()
        .enumerate()
        .map(|(idx, slot)| {
            slot.unwrap_or_else(|| {
                let fallback_id = calls
                    .get(idx)
                    .map_or_else(|| format!("call_{idx}"), |c| c.id.clone());
                let fallback_name = calls
                    .get(idx)
                    .map_or_else(|| "unknown".to_owned(), |c| c.name.clone());
                ToolResult {
                    tool_call_id: fallback_id,
                    name: fallback_name,
                    is_error: true,
                    content: json!({ "error": "missing tool result" }),
                }
            })
        })
        .collect();

    (final_results, staged_ids)
}

fn run_coalesced_mutating_group(
    session: &mut Session,
    group: &[(usize, &'static str, &ToolCall)],
    results: &mut [Option<ToolResult>],
    staged_ids: &mut Vec<u64>,
) {
    // Special case: execute `script.eval` directly with source="ai" (it manages its own
    // rollback, undo grouping, and review-before-apply staging without wrapping in edit.batch).
    let mut non_script_group: Vec<(usize, &'static str, &ToolCall)> = Vec::new();
    for &(slot_idx, cmd_id, call) in group {
        if cmd_id == "script.eval" {
            let mut params = if call.arguments.is_object() {
                call.arguments.clone()
            } else {
                json!({})
            };
            if let Some(obj) = params.as_object_mut() {
                obj.insert("source".to_owned(), Value::String("ai".to_owned()));
            }
            let res = match session.execute("script.eval", &params) {
                Ok(val) => {
                    if let Some(id) = val.pointer("/proposal/id").and_then(Value::as_u64) {
                        staged_ids.push(id);
                    }
                    ok_result(call, sanitize_tool_output(val))
                }
                Err(err) => error_result(call, err.to_string()),
            };
            set_slot(results, slot_idx, res);
        } else {
            non_script_group.push((slot_idx, cmd_id, call));
        }
    }
    if non_script_group.is_empty() {
        return;
    }

    // Special case: a single explicit `edit.batch` call keeps its label/summary and gets source="ai".
    if let [(slot_idx, "edit.batch", call)] = non_script_group.as_slice() {
        let mut params = call.arguments.clone();
        if let Some(obj) = params.as_object_mut() {
            obj.insert("source".to_owned(), Value::String("ai".to_owned()));
        }
        let res = match session.execute("edit.batch", &params) {
            Ok(val) => {
                if let Some(id) = val.pointer("/proposal/id").and_then(Value::as_u64) {
                    staged_ids.push(id);
                }
                ok_result(call, sanitize_tool_output(val))
            }
            Err(err) => error_result(call, err.to_string()),
        };
        set_slot(results, *slot_idx, res);
        return;
    }

    // Coalesce individual mutating calls (and flatten any nested `edit.batch`) into one AI batch.
    let mut batch_commands: Vec<Value> = Vec::with_capacity(non_script_group.len());
    let mut label = if non_script_group.len() == 1 {
        non_script_group
            .first()
            .map_or_else(|| "AI edit".to_owned(), |(_, id, _)| format!("AI: {id}"))
    } else {
        format!("AI edit ({} steps)", non_script_group.len())
    };
    let mut summary: Option<String> = None;

    for (_, cmd_id, call) in &non_script_group {
        if *cmd_id == "edit.batch" {
            if let Some(lbl) = call.arguments.get("label").and_then(Value::as_str) {
                label = lbl.to_owned();
            }
            if let Some(sum) = call.arguments.get("summary").and_then(Value::as_str) {
                summary = Some(sum.to_owned());
            }
            if let Some(sub_cmds) = call.arguments.get("commands").and_then(Value::as_array) {
                batch_commands.extend(sub_cmds.iter().cloned());
            }
        } else {
            batch_commands.push(json!({
                "id": cmd_id,
                "params": call.arguments,
            }));
        }
    }

    let mut batch_params = json!({
        "label": label,
        "source": "ai",
        "commands": batch_commands,
    });
    if let (Some(sum), Some(obj)) = (summary, batch_params.as_object_mut()) {
        obj.insert("summary".to_owned(), Value::String(sum));
    }

    match session.execute("edit.batch", &batch_params) {
        Ok(val) => {
            if let Some(id) = val.pointer("/proposal/id").and_then(Value::as_u64) {
                staged_ids.push(id);
            }
            let sanitized = sanitize_tool_output(val);
            for (slot_idx, _, call) in &non_script_group {
                set_slot(results, *slot_idx, ok_result(call, sanitized.clone()));
            }
        }
        Err(err) => {
            let msg = err.to_string();
            for (slot_idx, _, call) in &non_script_group {
                set_slot(results, *slot_idx, error_result(call, msg.clone()));
            }
        }
    }
}

fn set_slot(slots: &mut [Option<ToolResult>], idx: usize, value: ToolResult) {
    if let Some(slot) = slots.get_mut(idx) {
        *slot = Some(value);
    }
}

fn ok_result(call: &ToolCall, content: Value) -> ToolResult {
    ToolResult {
        tool_call_id: call.id.clone(),
        name: call.name.clone(),
        is_error: false,
        content,
    }
}

fn error_result(call: &ToolCall, message: String) -> ToolResult {
    ToolResult {
        tool_call_id: call.id.clone(),
        name: call.name.clone(),
        is_error: true,
        content: json!({ "error": message }),
    }
}

fn sanitize_tool_output(mut val: Value) -> Value {
    // Strip large binary base64 blobs from `view.render` PNGs before stuffing into LLM text turns.
    if let Some(obj) = val.as_object_mut()
        && let Some(b64) = obj.get("png_base64").and_then(Value::as_str)
    {
        let len = b64.len();
        obj.insert(
            "png_base64".to_owned(),
            Value::String(format!("<omitted {len} base64 bytes>")),
        );
    }
    if serde_json::to_string(&val).is_ok_and(|s| s.len() > MAX_TOOL_RESULT_BYTES) {
        return json!({
            "truncated": true,
            "note": "tool output exceeded 32 KiB text limit",
        });
    }
    val
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use crate::config::ProviderKind;
    use crate::secrets::{MemorySecretStore, SecretString};
    use crate::transport::{HttpRequest, HttpResponse};

    use super::*;

    struct MockTransport {
        responses: VecDeque<HttpResponse>,
        captured: Vec<HttpRequest>,
    }

    impl MockTransport {
        fn new(responses: Vec<HttpResponse>) -> Self {
            Self {
                responses: responses.into(),
                captured: Vec::new(),
            }
        }
    }

    impl ChatTransport for MockTransport {
        fn send(&mut self, request: HttpRequest) -> Result<HttpResponse, AssistantError> {
            self.captured.push(request);
            self.responses
                .pop_front()
                .ok_or_else(|| AssistantError::Transport("mock transport exhausted".into()))
        }
    }

    fn register_res_symbol(s: &mut Session) -> Result<(), ferroschem_engine::EngineError> {
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/res.sym",
                "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value\" template=\"name=R1 value=1k\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
            }),
        )?;
        Ok(())
    }

    #[test]
    fn openai_tool_loop_coalesces_mutating_calls_into_one_staged_proposal()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut engine = Session::new();
        register_res_symbol(&mut engine)?;

        let mut secrets = MemorySecretStore::new();
        secrets.set_secret(
            crate::DEFAULT_API_KEY_SLOT,
            &SecretString::new("sk-live-secret"),
        )?;

        let cfg = AssistantConfig {
            provider: ProviderKind::OpenAiCompatible,
            endpoint_url: "https://api.example.com/v1/chat/completions".to_owned(),
            model: "test-model".to_owned(),
            ..AssistantConfig::default()
        };
        let mut assistant = AssistantSession::new(cfg);

        // Round 1: model inspects instances; Round 2: emits 2 mutating calls in one turn; Round 3: replies.
        let mut transport = MockTransport::new(vec![
            HttpResponse {
                status: 200,
                body: json!({
                    "choices": [{
                        "finish_reason": "tool_calls",
                        "message": {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": "call_read",
                                "type": "function",
                                "function": { "name": "doc_instances", "arguments": "{}" }
                            }]
                        }
                    }]
                })
                .to_string(),
            },
            HttpResponse {
                status: 200,
                body: json!({
                    "choices": [{
                        "finish_reason": "tool_calls",
                        "message": {
                            "role": "assistant",
                            "content": "Placing R1 and wiring VIN.",
                            "tool_calls": [
                                {
                                    "id": "call_place",
                                    "type": "function",
                                    "function": {
                                        "name": "sch_instance_place",
                                        "arguments": "{\"symbol\":\"devices/res.sym\",\"pos\":[80,0],\"props\":{\"value\":\"10k\"}}"
                                    }
                                },
                                {
                                    "id": "call_wire",
                                    "type": "function",
                                    "function": {
                                        "name": "sch_wire_add",
                                        "arguments": "{\"a\":[0,0],\"b\":[80,0],\"lab\":\"VIN\"}"
                                    }
                                }
                            ]
                        }
                    }]
                })
                .to_string(),
            },
            HttpResponse {
                status: 200,
                body: json!({
                    "choices": [{
                        "finish_reason": "stop",
                        "message": {
                            "role": "assistant",
                            "content": "I staged proposal #1 (+1 instance, +1 wire). Please review and approve."
                        }
                    }]
                })
                .to_string(),
            },
        ]);

        let outcome = assistant.send_user_message(
            "Add a 10k resistor connected to VIN",
            &mut engine,
            &mut transport,
            &secrets,
        )?;
        assert_eq!(outcome.rounds, 3);
        assert_eq!(outcome.tool_calls_executed, 3);
        assert_eq!(outcome.staged_proposal_ids, vec![1]);
        assert!(outcome.reply_text.contains("proposal #1"));

        // Review-before-apply is on by default: live schematic is untouched until approved!
        assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert_eq!(engine.proposals().len(), 1);
        assert_eq!(
            engine.proposals().front().map(|p| p.diff.summary()),
            Some("+1 instance, +1 wire".to_owned())
        );

        // User approves proposal #1 -> applies both steps as 1 grouped undo step.
        engine.execute("ai.proposal.approve", &json!({ "id": 1 }))?;
        assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(1));
        assert_eq!(
            engine.document.as_schematic().map(|d| d.instances.len()),
            Some(1)
        );
        engine.execute("edit.undo", &Value::Null)?;
        assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(0));

        // Verify secret never leaked into assistant messages or debug logs.
        let msgs_json = serde_json::to_string(assistant.messages())?;
        assert!(!msgs_json.contains("sk-live-secret"));
        assert!(!format!("{:?}", transport.captured).contains("sk-live-secret"));
        Ok(())
    }

    #[test]
    fn anthropic_tool_loop_applies_directly_when_review_off_and_blocks_forbidden_tools()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut engine = Session::new();
        engine.execute("ai.config.set", &json!({ "review_before_apply": false }))?;
        let secrets = MemorySecretStore::new();

        let cfg = AssistantConfig {
            provider: ProviderKind::Anthropic,
            endpoint_url: "https://api.anthropic.com/v1/messages".to_owned(),
            model: "claude-sonnet-4-20250514".to_owned(),
            ..AssistantConfig::default()
        };
        let mut assistant = AssistantSession::new(cfg);

        // Model tries a forbidden command alongside a legal wire edit.
        let mut transport = MockTransport::new(vec![
            HttpResponse {
                status: 200,
                body: json!({
                    "stop_reason": "tool_use",
                    "content": [
                        { "type": "tool_use", "id": "t_bad", "name": "ai_proposal_approve", "input": { "id": 1 } },
                        { "type": "tool_use", "id": "t_wire", "name": "sch_wire_add", "input": { "a": [0, 0], "b": [60, 0] } }
                    ]
                })
                .to_string(),
            },
            HttpResponse {
                status: 200,
                body: json!({
                    "stop_reason": "end_turn",
                    "content": [{ "type": "text", "text": "Wire added." }]
                })
                .to_string(),
            },
        ]);

        let outcome =
            assistant.send_user_message("Draw a wire", &mut engine, &mut transport, &secrets)?;
        assert_eq!(outcome.rounds, 2);
        assert!(outcome.staged_proposal_ids.is_empty());
        assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(1));

        // Verify forbidden tool returned an error result back to the model.
        let tool_msg = assistant
            .messages()
            .iter()
            .find(|m| m.role == crate::Role::Tool)
            .ok_or("expected tool result message")?;
        assert!(tool_msg.tool_results[0].is_error);
        assert!(!tool_msg.tool_results[1].is_error);
        Ok(())
    }

    #[test]
    fn enforces_max_tool_rounds_against_runaway_models() {
        let mut engine = Session::new();
        let secrets = MemorySecretStore::new();
        let cfg = AssistantConfig {
            model: "loop-model".to_owned(),
            max_tool_rounds: 2,
            ..AssistantConfig::default()
        };
        let mut assistant = AssistantSession::new(cfg);

        let loop_reply = HttpResponse {
            status: 200,
            body: json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_loop",
                            "type": "function",
                            "function": { "name": "doc_instances", "arguments": "{}" }
                        }]
                    }
                }]
            })
            .to_string(),
        };
        let mut transport = MockTransport::new(vec![loop_reply.clone(), loop_reply]);

        let err =
            assistant.send_user_message("Loop forever", &mut engine, &mut transport, &secrets);
        assert!(matches!(err, Err(AssistantError::TurnLimitExceeded(2))));
    }

    #[test]
    fn script_eval_tool_stages_directly_with_ai_source() -> Result<(), Box<dyn std::error::Error>> {
        let mut engine = Session::new();
        let secrets = MemorySecretStore::new();
        let mut assistant = AssistantSession::new(AssistantConfig {
            model: "test-model".to_owned(),
            ..AssistantConfig::default()
        });
        let mut transport = MockTransport::new(vec![
            HttpResponse {
                status: 200,
                body: json!({
                    "choices": [{
                        "finish_reason": "tool_calls",
                        "message": {
                            "role": "assistant",
                            "content": null,
                            "tool_calls": [{
                                "id": "call_lua",
                                "type": "function",
                                "function": {
                                    "name": "script_eval",
                                    "arguments": r#"{"code":"ferroschem.add_wire({0,0},{40,0},{lab='IN'})"}"#
                                }
                            }]
                        }
                    }]
                })
                .to_string(),
            },
            HttpResponse {
                status: 200,
                body: json!({
                    "choices": [{
                        "finish_reason": "stop",
                        "message": { "role": "assistant", "content": "Staged script edit." }
                    }]
                })
                .to_string(),
            },
        ]);

        let outcome = assistant.send_user_message(
            "Add wire via Lua",
            &mut engine,
            &mut transport,
            &secrets,
        )?;
        assert_eq!(outcome.staged_proposal_ids.len(), 1);
        assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(0));
        Ok(())
    }
}
