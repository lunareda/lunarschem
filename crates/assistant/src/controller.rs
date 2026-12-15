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
    ChatMessage, ToolCall, ToolResult, assistant_param_refusal, assistant_tools_from_catalog,
    build_provider_request, is_assistant_allowed_command, parse_provider_response,
    tool_name_to_command_id,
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
    /// The model asked for model downloads (`model.fetch.request`) that wait on
    /// the user's approval card or on the download itself. The turn is paused:
    /// call [`AssistantSession::resume_after_downloads`] until it returns a step.
    AwaitingDownloads { download_ids: Vec<u64> },
}

#[derive(Debug, Clone, Default)]
struct ActiveTurn {
    round: usize,
    tool_calls_executed: usize,
    staged_proposal_ids: Vec<u64>,
    /// Downloads this round waits on before the model hears back.
    waiting_downloads: Vec<u64>,
    /// Tool results held back while the downloads are pending.
    held_results: Vec<ToolResult>,
    held_staged: Vec<u64>,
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

    /// Replace the conversation with a saved one, so it can go on.
    ///
    /// A saved chat may hold a turn cut short (the app closed while a model
    /// was answering): tool calls with no results after them. A provider
    /// refuses a conversation with such calls, so they are left out.
    pub fn restore_messages(&mut self, messages: Vec<ChatMessage>) {
        let mut kept: Vec<ChatMessage> = Vec::with_capacity(messages.len());
        let mut iter = messages.into_iter().peekable();
        while let Some(mut message) = iter.next() {
            let answered = iter
                .peek()
                .is_some_and(|next| next.role == crate::protocol::Role::Tool);
            if message.role == crate::protocol::Role::Assistant
                && !message.tool_calls.is_empty()
                && !answered
            {
                message.tool_calls.clear();
                if message.text.trim().is_empty() {
                    continue;
                }
            }
            kept.push(message);
        }
        self.messages = kept;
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

        let sent = crate::context_fit::fit_history(&self.config, &next_messages, &tools);
        let request = build_provider_request(&self.config, api_key.as_ref(), sent, &tools)?;
        self.messages = next_messages;
        self.active_turn = Some(ActiveTurn {
            round: 1,
            ..ActiveTurn::default()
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

        let waiting = pending_download_ids(&results, session);
        if !waiting.is_empty() {
            turn.waiting_downloads.clone_from(&waiting);
            turn.held_results = results;
            turn.held_staged = newly_staged;
            self.active_turn = Some(turn);
            return Ok(StepState::AwaitingDownloads {
                download_ids: waiting,
            });
        }
        self.messages.push(ChatMessage::tool_results(results));
        self.continue_turn(turn, newly_staged, secrets)
    }

    /// True while the turn is paused on model downloads.
    #[must_use]
    pub fn is_awaiting_downloads(&self) -> bool {
        self.active_turn
            .as_ref()
            .is_some_and(|turn| !turn.waiting_downloads.is_empty())
    }

    /// Continue a turn paused by [`StepState::AwaitingDownloads`] once every
    /// download it waits on is settled (allowed and fetched, failed or refused).
    /// Returns `Ok(None)` while the user or the download is still pending.
    /// With `stop_waiting`, the model is told where each download stands now.
    ///
    /// The model sees each download's status from `model.fetch.status`:
    /// its name, size, kind, hash and check summary, never the file's text.
    ///
    /// # Errors
    /// Fails like [`Self::handle_http_response`] when the next request cannot be built.
    pub fn resume_after_downloads(
        &mut self,
        session: &mut Session,
        secrets: &dyn SecretStore,
        stop_waiting: bool,
    ) -> Result<Option<StepState>, AssistantError> {
        let Some(turn) = self.active_turn.as_ref() else {
            return Ok(None);
        };
        if turn.waiting_downloads.is_empty()
            || (!stop_waiting && session.model_downloads_pending(&turn.waiting_downloads))
        {
            return Ok(None);
        }
        let Some(mut turn) = self.active_turn.take() else {
            return Ok(None);
        };
        let mut results = std::mem::take(&mut turn.held_results);
        for result in &mut results {
            if let Some(id) = fetch_request_id(result)
                && let Ok(status) = session.execute("model.fetch.status", &json!({ "id": id }))
            {
                result.content = sanitize_tool_output(status);
            }
        }
        turn.waiting_downloads.clear();
        let staged = std::mem::take(&mut turn.held_staged);
        self.messages.push(ChatMessage::tool_results(results));
        self.continue_turn(turn, staged, secrets).map(Some)
    }

    fn continue_turn(
        &mut self,
        mut turn: ActiveTurn,
        newly_staged: Vec<u64>,
        secrets: &dyn SecretStore,
    ) -> Result<StepState, AssistantError> {
        if turn.round >= self.config.max_tool_rounds {
            return Err(AssistantError::TurnLimitExceeded(
                self.config.max_tool_rounds,
            ));
        }

        turn.round = turn.round.saturating_add(1);
        let next_round = turn.round;
        let api_key = secrets.get_secret(&self.config.api_key_slot)?;
        let tools = assistant_tools_from_catalog();
        let sent = crate::context_fit::fit_history(&self.config, &self.messages, &tools);
        let request = build_provider_request(&self.config, api_key.as_ref(), sent, &tools)?;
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
                // A blocking caller cannot wait for the approval card, so the
                // model is told the downloads still wait on the user.
                StepState::AwaitingDownloads { .. } => {
                    match self.resume_after_downloads(session, secrets, true)? {
                        Some(StepState::NeedsHttpRequest { request, .. }) => next_request = request,
                        Some(StepState::Complete(outcome)) => return Ok(outcome),
                        _ => {
                            self.cancel_active_turn();
                            return Err(AssistantError::Protocol(
                                "the turn could not continue after a download request".into(),
                            ));
                        }
                    }
                }
            }
        }
    }
}

/// The `model.fetch.request` results whose download still waits on the user or the host.
fn pending_download_ids(results: &[ToolResult], session: &Session) -> Vec<u64> {
    results
        .iter()
        .filter_map(fetch_request_id)
        .filter(|id| session.model_downloads_pending(&[*id]))
        .collect()
}

/// The download id of a successful `model.fetch.request` result.
fn fetch_request_id(result: &ToolResult) -> Option<u64> {
    (!result.is_error && tool_name_to_command_id(&result.name) == Some("model.fetch.request"))
        .then(|| result.content.get("id").and_then(Value::as_u64))
        .flatten()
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
        if let Some(why) = assistant_param_refusal(cmd_id, &call.arguments) {
            set_slot(&mut results, idx, error_result(call, why));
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
