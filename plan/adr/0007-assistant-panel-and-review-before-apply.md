# ADR 0007: Built-in Assistant Panel, BYOA Connectors, and Review-Before-Apply (M6)

Status: Accepted
Date: 2026-11-29

## Context

Milestone M6 adds a built-in AI assistant and safe agent-edit review directly inside FerroSchem while upholding all project non-negotiables:

- **Bring your own agent (BYOA):** FerroSchem bundles no LLM model and no API key. Users connect endpoints they already own or run locally (chat-completions HTTP endpoints, messages-format HTTP endpoints, or local servers such as Ollama/vLLM).
- **Zero AI footprint when disabled:** A master **"Show AI features"** switch (`show_ai_features`, off by default) removes all AI UI and starts no background clients or keychain lookups.
- **AI edits are safe:** Agent edits arrive as a grouped batch (one undo step) and, when **Review before apply** (`ai.review_before_apply`) is enabled, are staged with a human-readable structural diff and wait for explicit approval before mutating the schematic.
- **Everything is a command & `wasm32`-clean:** Staging, diffing, approving, rejecting, and configuring review-before-apply live in `L2 ferroschem-engine` as standard JSON commands so the desktop UI, web UI, CLI, and MCP share one safety rail.

Before implementing M6, we lock down four architectural boundaries across Phases 1–4.

## Decisions

### 1. Review-Before-Apply Staging Queue & Structural Diff in `L2 ferroschem-engine` (Phase 1)
- `Session` owns:
  - `ai_review_before_apply: bool` (defaults to `true` for safety).
  - `proposals: VecDeque<StagedProposal>` (bounded at `MAX_STAGED_PROPOSALS = 32`, each batch capped at `MAX_BATCH_COMMANDS = 1_000`).
  - `document_revision: u64` (distinct from `Session::revision()`, incremented only when `self.document` or hierarchy changes so staging/rejecting a proposal notifies the UI via `revision()` without falsely marking sibling proposals stale).
- **Dry-run validation + deterministic `DocumentDiff`:**
  - `ai.proposal.stage` validates all batch steps (forbidding recursive/meta/library/AI-config commands), dry-runs them against the active session with unconditional state restoration, and computes a deterministic `DocumentDiff` (`crates/engine/src/diff.rs`): added/removed/modified wires, instances, pins, and document properties.
  - Matching unchanged items first and modified items by unique instance name / canonical wire endpoints / pin name prevents spurious churn when deletions shift indices.
- **Stale-base & sheet-mismatch protection:**
  - Every `StagedProposal` captures `base_document_revision` and `base_hier_path`.
  - `ai.proposal.approve` refuses to apply if the active hierarchy path changed (`hier_path != base_hier_path`), and refuses stale proposals (`document_revision != base_document_revision`) unless explicitly confirmed with `force: true`.
  - Approval executes atomically via the shared batch engine, commits **one grouped undo entry** (`is_group: true`, `command_id: "ai.proposal.approve"`), and removes the proposal from the queue.
- **Unified engine commands (all registered in `cmd.list` & projected to MCP):**
  - `ai.config.get`, `ai.config.set`
  - `ai.proposal.stage`, `ai.proposal.list`, `ai.proposal.approve`, `ai.proposal.reject`
  - `edit.batch` gains an optional `source` field: when `source` is `"ai"` / `"assistant"` / `"agent"` and `ai_review_before_apply` is `true`, `edit.batch` automatically stages a proposal instead of mutating immediately, returning `{ "staged": true, "proposal": ... }`.

### 2. UI-Independent `crates/assistant` at Layer `L3` & Swappable UI at `L4` (Phases 2–3)
- Registered in `xtask/src/main.rs` at layer `3` (headless protocol/agent adapters, sibling to `crates/mcp`), while swappable GUI frontends (`crates/ui-egui`) sit at layer `4`.
- Under the strict `dep_layer < layer` invariant, `L3` crates are forbidden from depending on any UI crate (`*layer < 4 && UI_DEPS`) and remain `wasm32`-clean, while `L4 ui-egui` can directly embed `AssistantSession` without duplicating DTOs or tool-loop orchestration across desktop and web apps.
- Defines provider-agnostic `AssistantConfig`, `ChatMessage`, `ToolCall`, `ChatTransport` trait, and JSON wire adapters for chat-completions (`/v1/chat/completions`) and Anthropic (`/v1/messages`) endpoints.
- Orchestrates the tool loop directly against `ferroschem_engine::command_catalog()` and `Session::execute`:
  - Read-only inspection tools (`doc.instances`, `net.list`, `net.inspect`, `netlist.spice`, `view.render`) run immediately so the assistant can verify connectivity, netlists, and visuals.
  - Mutating edits route through `edit.batch` with `"source": "ai"` (or `ai.proposal.stage`), guaranteeing one grouped undo step and honoring `ai.review_before_apply`.

### 3. Platform-Abstracted Secret Storage (Phases 2–3)
- `crates/assistant` defines a small `SecretStore` trait (`get_secret`, `set_secret`, `delete_secret`) with an ephemeral in-memory implementation for tests and `wasm32`.
- Native desktop (`apps/ferroschem-desktop`) supplies the OS keychain implementation (using a GPL-3.0-compatible crate such as `keyring`, MIT/Apache-2.0).
- API keys are never written to schematics (`.fsch`/`.sch`), project files, `cmd.list` output, or debug logs.

### 4. Master `show_ai_features` Switch & Built-in Assistant Panel in `L4 ferroschem-ui-egui` (Phases 3–4)
- `FerroSchemUi::show_ai_features` defaults to `false`. When `false`, no AI toolbar buttons, panels, proposal diff banners, transports, or keychain queries are rendered or initialized.
- When `true`, the Top App Bar `AI` toggle opens a collapsible Assistant Panel displaying:
  - Chat conversation history and prompt composer.
  - BYOA endpoint URL, provider format, model name, API key management (delegated via `PlatformRequest`), and `Review before apply` toggle (`ai.config.set`).
  - Inline **Pending Proposals** diff cards showing added/removed/modified instances, wires, and properties with one-click `Approve` (`ai.proposal.approve`) and `Reject` (`ai.proposal.reject`) buttons.

## Consequences

- External MCP agents, CLI scripts, and the built-in assistant all obey the exact same review-before-apply queue and single-step undo grouping in `L2 engine`.
- `L0`–`L2` and `crates/assistant`'s protocol core remain 100% `wasm32`-clean and unit-testable with mock transports and zero live network calls.
- Users who prefer a pure schematic editor can leave `Show AI features` off and pay zero UI or runtime cost.

## M6 Teaching Phase Breakdown
- **Phase 1:** ADR 0007 + `crates/engine/src/{diff.rs, review.rs}` staging queue, structural diff, `ai.*` commands, and `edit.batch` AI-source routing.
- **Phase 2:** `crates/assistant` (`L3`, `wasm32`-clean) with `ChatTransport`, `SecretStore`, JSON adapters for the two provider wire formats, and tool-calling controller.
- **Phase 3:** `crates/ui-egui` Assistant Panel, inline Proposal Diff review cards, `Review before apply` toggle, and Tier 2 headless UI tests.
- **Phase 4:** Desktop HTTP transport + OS keychain wiring in `apps/ferroschem-desktop`, web transport bridge in `apps/ferroschem-web`, and full end-to-end verification.
