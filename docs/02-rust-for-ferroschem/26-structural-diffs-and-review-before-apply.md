# 26. Structural Diffs, Dry-Run Validation, and Review-Before-Apply

In Milestone M6 Phase 1 ([ADR 0007](../../plan/adr/0007-assistant-panel-and-review-before-apply.md)), we built FerroSchem's **Review-Before-Apply** safety rail directly inside `L2 ferroschem-engine` (`crates/engine/src/diff.rs` and `crates/engine/src/review.rs`).

Because this safety rail lives inside the command engine rather than in any single UI widget, **every** caller—the built-in Assistant Panel, external MCP agents, and CLI scripts—obeys the exact same staging, diffing, approval, and single-step undo guarantees.

---

## 1. The Mental Model: Dry-Run Staging + Atomic Approval

When an AI agent proposes a multi-step schematic change (for example: placing `R1`, placing `C1`, and routing three wires), we never want a half-baked or invalid batch to land silently on the user's canvas.

Instead, FerroSchem runs a **two-stage commit**:

1. **Stage (`ai.proposal.stage` or `edit.batch` with `"source": "ai"`):**
   - Validates every command step (rejecting forbidden meta/recursive commands like `ai.config.set`, `edit.undo`, or `doc.load`).
   - **Dry-runs** the batch against the live `Session` inside `in_batch = true` mode, captures the resulting `after_doc`, and **unconditionally restores** the session (`document`, `selection`, `grid`, `revision`, `document_revision`) so the schematic is 100% untouched.
   - Computes a deterministic `DocumentDiff` between `before_doc` and `after_doc`.
   - Enqueues a `StagedProposal` into `Session::proposals` (a `VecDeque` capped at `MAX_STAGED_PROPOSALS = 32`).
2. **Approve (`ai.proposal.approve`) or Reject (`ai.proposal.reject`):**
   - **Reject** drops the proposal without touching `document` or `History`.
   - **Approve** verifies sheet & staleness invariants, then executes all steps atomically via the shared `execute_batch_steps` helper—recording **one grouped undo entry** (`is_group: true`, `command_id: "ai.proposal.approve"`).

---

## 2. Two-Pass Structural Diffing (`crates/engine/src/diff.rs`)

Schematics store wires and instances in `Vec<Wire>` and `Vec<Instance>`. If an agent deletes instance `#0` (`R1`), then instance `#1` (`R2`) shifts down to index `0`. A naive index-by-index diff would report `R1` modified into `R2` and `R2` deleted—confusing noise!

In `crates/engine/src/diff.rs`, `diff_instances`, `diff_wires`, and `diff_pins` avoid that noise with a **two-pass pairing algorithm**:

1. **Pass 1 — Exact matches first:** Pair every identical item (`*a_inst == b_inst`) one-to-one and mark both indices used. Untouched components vanish from the diff even if their vector indices shifted.
2. **Pass 2 — Identity-based modification matching:**
   - **Instances:** Match remaining items that share a non-empty reference designator (`name=`, e.g. `"R2"`), reporting `moved`, `rotated`, `flipped`, and sorted `prop_changes`.
   - **Wires:** Match remaining wires with identical endpoints `(a, b)` or `(b, a)` whose properties (such as `lab=`) changed. (T-junction wire splits naturally show the old segment removed and the split segments + new branch added.)
   - **Pins:** Match remaining symbol pins by `pin.name`, reporting position, direction, and property changes.
3. **Leftovers:** Unmatched `before` items become `removed_*`; unmatched `after` items become `added_*`.

### Panic-Free Indexing & Deterministic Property Diffs

To uphold FerroSchem's **Never Crash** rule, `diff.rs` never uses raw `slice[i]` indexing in production code—it uses small bounds-checked helpers (`is_used` / `mark_used` backed by `.get()` and `.get_mut()`).

For `diff_properties(&before, &after)`, we collect `(k, v)` pairs from `Properties::iter()` into `BTreeMap<&str, &str>` rather than `HashMap`. Because `BTreeMap` is ordered by key, the emitted `Vec<PropChange>` is 100% deterministic across runs and platforms (including `wasm32`).

---

## 3. Two Revisions: `revision()` vs. `document_revision()`

A subtle bug pops up if you use a single revision counter for both UI cache invalidation and proposal staleness:

- Staging Proposal #1 needs to notify the UI (`Session::revision()` must increment so the Assistant Panel refreshes).
- Yet staging Proposal #1 did **not** change `Session::document`! If staleness checked `Session::revision()`, staging Proposal #2 would immediately mark Proposal #1 as stale.

We solve this cleanly in `crates/engine/src/lib.rs` with two monotonic `u64` counters:

- **`revision()`** — bumps on *any* observable session change (edits, selection, library, AI config, staging/rejecting proposals). UI views subscribe to this.
- **`document_revision()`** — bumps *only* when `self.document` or the active hierarchy changes (`record_history`, `restore_from_history`, `doc.load`, `hier.descend`, `hier.ascend`).

Each `StagedProposal` snapshots `base_document_revision` and `base_hier_path`:
- Staging or rejecting sibling proposals leaves `document_revision` untouched, so other pending proposals remain **fresh**.
- Editing the schematic (or approving Proposal #1) advances `document_revision`, marking remaining proposals `stale: true`.
- `ai.proposal.approve` refuses stale proposals unless the user explicitly confirms `force: true`, and **always** refuses cross-sheet approval (`proposal.base_hier_path != self.hier_path()`) so edits staged on the root sheet can never accidentally apply inside a subcircuit.

---

## 4. Shared Batch Engine & Automatic AI Routing

In `crates/engine/src/edit.rs` and `crates/engine/src/review.rs`, both `edit.batch` and `ai.proposal.approve` share two helpers:
- `parse_batch_steps(params, allow_library)` — validates step counts (`MAX_BATCH_COMMANDS`), JSON shape, and forbidden commands.
- `Session::execute_batch_steps(label, history_command_id, &steps)` — executes atomically with full rollback on mid-batch error and one grouped undo record on success.

When `edit.batch` is called with `"source": "ai"` (or `"assistant"` / `"agent"`):
- If `ai_review_before_apply` is `true` (default), it routes straight into `stage_proposal_from_steps(...)` and returns `{ "staged": true, "proposal": ... }`.
- If `ai_review_before_apply` is `false`, it applies immediately as one grouped undo step.

And because `ai.config.{get,set}` and `ai.proposal.{stage,list,approve,reject}` are registered in `command_catalog()`, `crates/mcp` automatically projects all six commands as MCP tools (`ai_proposal_stage`, `ai_proposal_list`, `ai_proposal_approve`, `ai_proposal_reject`, `ai_config_get`, `ai_config_set`) with zero duplicated glue code.
