# 27. BYOA Assistant Connectors, Sans-I/O State Machines, and Secret Redaction

In Milestone M6 Phase 2 ([ADR 0007](../../plan/adr/0007-assistant-panel-and-review-before-apply.md)), we created `crates/assistant` (`ferroschem-assistant`) at layer `L3`—a sibling to `crates/mcp` and `crates/ui-egui` with **zero UI dependencies**, **zero bundled models or keys**, and **full `wasm32-unknown-unknown` compatibility**.

---

## 1. Secret Hygiene: Newtypes & Custom `Debug` (`crates/assistant/src/secrets.rs`)

When an application handles API keys, accidental leakage usually happens in one of two ways:
1. Serializing a config struct to disk or JSON when it contains the raw API key.
2. Printing a struct with `format!("{state:?}")` or logging an HTTP request in an error message.

`crates/assistant` eliminates both at the type level:

- **`AssistantConfig` stores only `api_key_slot: String`** (a logical keychain key like `"ferroschem.assistant.api_key"`), never the secret value itself.
- **`SecretString(String)`** is a Rust **newtype** with a hand-written `fmt::Debug` that always prints `SecretString([REDACTED])`. Borrowing the real string requires an explicit `.expose()` call.
- **`HttpHeader`** (`crates/assistant/src/transport.rs`) also implements a custom `fmt::Debug` that automatically replaces the value of `Authorization`, `x-api-key`, and `api-key` headers with `[REDACTED]`.
- **`SecretStore` trait** decouples credential storage from OS keychains: tests and `wasm32` use `MemorySecretStore`, while `apps/ferroschem-desktop` plugs in the OS keychain in Phase 4.

---

## 2. Two Provider Wire Formats, One Canonical History (`protocol.rs`)

Users bring their own endpoint—either an **OpenAI-compatible** server (`/v1/chat/completions`, including local Ollama/vLLM/LM Studio) or **Anthropic** (`/v1/messages`).

Instead of scattering provider `if/else` checks across the UI or tool loop, `protocol.rs` keeps one canonical `Vec<ChatMessage>` with `Role::{User, Assistant, Tool}`:
- `build_provider_request` translates `ChatMessage` into either:
  - OpenAI's `messages` (expanding each `ToolResult` into a `{ "role": "tool", "tool_call_id": ... }` message) and `tools: [{ type: "function", function: ... }]`, or
  - Anthropic's `messages` (grouping one turn's `ToolResult`s into a single `{ "role": "user", "content": [{ "type": "tool_result", ... }] }` message) and `tools: [{ name, description, input_schema }]`.
- `parse_provider_response` normalizes both responses back into one `ModelReply { text, tool_calls, finish_reason }`.

### Tool Allow-Listing (Preventing Self-Approval)

`assistant_tools_from_catalog()` projects `ferroschem_engine::command_catalog()` dynamically, but `is_assistant_allowed_command()` explicitly filters out:
- `ai.config.set` (the model cannot disable review-before-apply),
- `ai.proposal.approve` / `ai.proposal.reject` (the model cannot approve its own staged edits),
- `doc.load`, `edit.undo`, `edit.redo`, `edit.history.goto` (document replacement and history navigation belong to the human).

Even if a model hallucinates a call to `ai_proposal_approve`, `controller.rs` rejects it with a structured `is_error: true` tool result.

---

## 3. Coalescing Mutating Tool Calls & the Sans-I/O Pattern (`controller.rs`)

### Turn-Level Coalescing

Suppose a model emits two mutating tool calls in one turn: `sch_instance_place(R1)` and `sch_wire_add(VIN)`. If each were staged separately, the user would see two fragmented proposals—and the second could even fail dry-run if it depended on the first!

`execute_turn_tool_calls` runs read-only inspection calls (`doc.instances`, `net.list`, `netlist.spice`, `view.render`) immediately, and **coalesces all mutating calls in the turn into one atomic `edit.batch` tagged `"source": "ai"`**:
- When `ai.review_before_apply` is `true`, the entire turn becomes **one** `StagedProposal` with a unified `DocumentDiff`.
- When `ai.review_before_apply` is `false`, the entire turn applies atomically as **one** grouped undo step.
- Every original `tool_call_id` still receives its corresponding `ToolResult` so OpenAI and Anthropic wire protocols stay valid.

### Sans-I/O Stepping (`begin_user_turn` + `handle_http_response`)

An `egui` UI runs at 60 FPS and must never block the UI thread on HTTP, and `wasm32` browser `fetch()` is inherently asynchronous. Instead of pulling an async runtime into `crates/assistant`, `AssistantSession` uses the **Sans-I/O pattern**:

```rust
let req = assistant.begin_user_turn(prompt, &secrets)?;
// Host dispatches `req` on a background thread (desktop) or JS fetch (wasm32)...
match assistant.handle_http_response(&resp, &mut session, &secrets)? {
    StepState::NeedsHttpRequest { request, .. } => { /* dispatch next round */ }
    StepState::Complete(outcome) => { /* display final reply */ }
}
```

And for headless callers or unit tests, `send_user_message` drives that exact same state machine synchronously over `ChatTransport`—with `max_tool_rounds` (capped at `MAX_TOOL_ROUNDS = 16`) protecting against runaway tool loops.
