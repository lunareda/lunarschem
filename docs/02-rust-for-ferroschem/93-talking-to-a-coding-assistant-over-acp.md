# Chapter 93: Talking to a Coding Assistant Over ACP

Chapter 92 found two kinds of AI tool on the user's computer: model runners, which answer chat
requests on a local port, and coding assistants, which are programs that plan, call tools and edit
files on their own. A runner is just another endpoint for FerroSchem's built-in assistant. A coding
assistant is different: it brings its own loop, so FerroSchem has to talk to it as a peer. This
chapter shows how the desktop app does that with the **Agent Client Protocol** (ACP), and how it
keeps the assistant's edits inside the same review-before-apply flow as every other AI edit.

You will learn:

- how a line-based JSON-RPC protocol is split into a pure client and a small process host;
- how one MCP server can run in a stricter "assistant" mode without a second implementation;
- why a policy shared by two crates on the same layer moves down a layer;
- what this design protects against, and what it does not.

## 1. The shape of the protocol

ACP is JSON-RPC 2.0 over the assistant's standard input and output, one JSON object per line. The
editor (the *client*) starts the program and drives it:

| Step | Direction | Message |
|------|-----------|---------|
| 1 | client → agent | `initialize` with the protocol version and what the client can do |
| 2 | client → agent | `session/new` with a working folder and the MCP servers to offer |
| 3 | client → agent | `session/prompt` with the user's text |
| 4 | agent → client | `session/update` notifications: answer text, tool calls, a plan |
| 5 | agent → client | `session/request_permission` before a risky step of its own |
| 6 | agent → client | the reply to step 3, with a `stopReason` |

The client can also send `session/cancel`, a notification with no reply. When it does, any
permission question still open must be answered `cancelled`, or the agent waits for ever.

Notice what the client does **not** offer in step 1. ACP lets an editor serve file reads, file
writes and terminals for the agent. FerroSchem advertises none of them, so the only FerroSchem tool
the agent receives is the MCP server in step 2. If the agent asks for a file or terminal method
anyway, the client answers with JSON-RPC error `-32601` (method not found).

## 2. A Sans-I/O client

`crates/assistant/src/acp.rs` holds `AcpClient`, which never touches a pipe or a thread. Every
method takes what arrived and returns what to send:

```rust
pub struct AcpStep {
    pub events: Vec<AcpEvent>,
    pub send: Vec<String>,
}

impl AcpClient {
    pub fn start(&mut self, client_version: &str) -> String;
    pub fn prompt(&mut self, text: &str) -> Result<Option<String>, String>;
    pub fn cancel(&mut self) -> Vec<String>;
    pub fn answer_permission(&mut self, key: &str, option_id: Option<&str>) -> Option<String>;
    pub fn handle_line(&mut self, line: &str) -> AcpStep;
}
```

This is the same Sans-I/O pattern as the chat session in chapter 27: the protocol is a value you
can test by feeding it strings. `crates/assistant/tests/acp.rs` plays a whole session (handshake,
a streamed answer, a tool call, a permission question, a cancel) without starting any program.

A few rules live in `handle_line` because a misbehaving agent should not be able to break the
window:

- A line that is not JSON is ignored, since some programs print a banner first.
- Text and labels are clipped and control characters are dropped before they reach the panel.
- Notifications and permission questions for another session id are ignored.
- Only the "allow once" and "reject once" choices are passed on. An "always" choice would let the
  agent skip the question next time, and the user never agreed to that.
- `prompt` before the session is open is queued and sent once `session/new` returns.

`AcpEvent` is what the panel sees: `SessionReady`, `AgentText`, `ToolCall`, `ToolCallStatus`,
`Plan`, `PermissionRequested`, `TurnEnded`, `Error`, and `Stopped`, which the host adds when the
process goes away.

## 3. The process host

`apps/ferroschem-desktop/src/hosts/agent_host.rs` owns the child process. `AgentProcess::launch`
starts the program with piped stdio and three threads:

- a **writer** that takes lines from a channel and writes them to the agent's input;
- a **reader** that reads bounded lines (`read_bounded_line`, 4 MiB) and sends them back, waking
  the UI with the same repaint hook the HTTP workers use;
- a **stderr tail** that keeps the last 2 KiB of error output, so a failed start can say why.

The UI thread calls `pump` once a frame: it hands each line to `AcpClient::handle_line`, writes the
replies, and returns the events. When the reader reports the end of the output, `pump` waits for the
process and emits `Stopped` with the error tail or exit status. `Drop` kills and waits, so closing
the session, turning AI features off or quitting never leaves a program running.

The test in `agent_host/tests.rs` starts a tiny shell script that speaks just enough ACP to answer a
prompt. It runs only on Unix, where `/bin/sh` is always there.

## 4. Giving the agent FerroSchem's tools

In step 2 the host offers exactly one MCP server:

```text
ferroschem-cli mcp --connect-session <discovery file> --assistant
```

`--connect-session` attaches to the window's control channel (chapter 24), so the agent works on
the schematic the user is looking at. `--assistant` is the new part. It calls
`McpServer::assistant_only`, which changes two things:

1. `tools/list` shows only commands an assistant may run, and `tools/call` refuses the rest with a
   message that says the command is kept for the user.
2. Every command that changes the document is wrapped in `edit.batch` with source `"ai"`. Chapter 26
   explained why that matters: with review before apply on, an `"ai"` batch is staged as a proposal
   instead of applied, and the user approves or rejects it in the panel.

So an assistant edit appears in the same Proposal Diff card as one from the built-in assistant.

### Moving the policy down a layer

The list of commands an assistant may run used to live in the assistant crate. The MCP server now
needs it too, but `ferroschem-mcp` and `ferroschem-assistant` are both on layer 3, and
`cargo xtask layers` forbids a dependency between crates on the same layer. The fix is to move the
function to the crate both already depend on: `ferroschem_engine::is_assistant_allowed_command`, in
`crates/engine/src/changes/review.rs`, beside the review rules it belongs with. The assistant crate
re-exports it, so its callers did not change. When two siblings need the same rule, look for the
parent they share.

## 5. The panel

`crates/ui-egui/src/assistant/agent.rs` keeps `AgentUiState`. After Detect, each assistant found
ready gets a **Start** button, but only when the host sets `agent.supported`; the desktop app does
that when the control channel is on, and the web build never does, because a page cannot start a
program. While a session is open:

- the composer sends to the assistant (`PlatformRequest::AssistantAgentPrompt`) and **Stop** sends
  `AssistantAgentCancel`;
- the conversation area shows the assistant's answer, its tool calls with their status, and its
  plan;
- a permission question shows **Allow once** and **Refuse**, and is answered exactly once;
- **End session** sends `AssistantAgentStop`.

The working folder is the folder of the open schematic, or the home folder when nothing is saved.

### The assistant's models

An assistant brings its own models, and the protocol says which. The current form puts a list of
session settings, `configOptions`, in the `session/new` answer; the one whose `category` is
`"model"` is a select whose choices are the models (plain entries or groups of them). It is changed
with `session/set_config_option`, and the assistant announces later changes with a
`config_option_update`. Some assistants still send an older form, a `models` object changed with
`session/set_model`. [`crates/assistant/src/acp/models.rs`](../../crates/assistant/src/acp/models.rs)
reads both into `AcpEvent::ModelsOffered` (at most 500 models, labels clipped) and remembers which
form the assistant used, so `AcpClient::set_model` builds the matching request. A model the
assistant did not offer is refused before anything is sent, and a refusal from the assistant becomes
`ModelSwitchFailed`, which leaves a running answer alone.

The panel's model picker lists the offered models while a coding assistant is the active provider.
The list and the model in use are saved in the provider entry, so they show after a restart. A pick
made while no session is open is kept there and sent with `AssistantAgentSetModel` right after
`AssistantAgentStart`; the client holds it until `session/new` succeeds and asks for it before any
waiting prompt. With a session open the picker follows the assistant: it changes only when the
assistant says it switched.

## 6. What this does not protect against

A coding assistant runs as the user, with the user's rights. The assistant mode stops it from
changing the schematic behind the user's back through FerroSchem's tools, and it never gets
FerroSchem's file or terminal methods. But the assistant has its own built-in tools, and it can read
and write files or run commands with them, asking through its own permission questions if it is set
up to ask. It could even read the control channel's discovery file. The panel says this plainly
beside the Start button. The assistant mode is a guard against mistakes, not a sandbox.

## Key ideas

- Write the protocol as a Sans-I/O value and keep the process host small.
- Offer the smallest set of client capabilities; answer anything else with "method not found".
- Pass on only one-time permission choices.
- Remember which form the other side spoke, and answer in the same form.
- One server, one switch: a stricter mode is a filter and a wrapper, not a copy.
- When two crates on one layer need the same rule, move it to the layer below.
- Say plainly what a guard covers and what it does not.
