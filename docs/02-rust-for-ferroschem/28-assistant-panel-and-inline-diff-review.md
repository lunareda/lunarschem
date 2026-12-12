# 28. Five-Layer Clean Architecture (`L0`–`L4`), Built-in Assistant Panel, and Inline Proposal Diff Review

In M6 Phase 3, we connect `L3 ferroschem-assistant` and `L2 ferroschem-engine`'s review-before-apply staging queue into a floating **AI Assistant Panel** inside `crates/ui-egui` — while keeping the UI 100% `wasm32`-clean, strictly gated behind `show_ai_features`, and thoroughly tested headlessly.

---

## 1. Clean 5-Layer Stack (`L0`–`L4`) Without Special Cases

Previously, `mcp`, `assistant`, and `ui-egui` all sat at `L3`, which meant:
1. `xtask/src/main.rs` needed a crate-name exception (`*dir != "ui-egui"`) to ban GUI crates from `mcp` and `assistant`.
2. Under the strict `dep_layer < layer` invariant, `ui-egui` could not directly embed `AssistantSession` without duplicating DTOs and tool-loop glue across both `apps/ferroschem-desktop` and `apps/ferroschem-web`.

Moving swappable GUI frontends (`ui-egui`) to **`L4`** separates **L3 Headless Protocol & Agent Adapters** (`mcp`, `assistant`) from **L4 Swappable UI Frontends** (`ui-egui`). In [`xtask/src/main.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/xtask/src/main.rs):

```rust
const LAYERS: &[(&str, u8)] = &[
    ("core", 0),
    ("format", 1),
    ("netlist", 1),
    ("render", 1),
    ("engine", 2),
    ("mcp", 3),
    ("assistant", 3),
    ("ui-egui", 4),
];
// ...
if *layer < 4 && UI_DEPS.contains(&name) {
    eprintln!("layer violation: {dir} depends on UI crate {name}");
    bad = true;
}
```

The rule stays strictly `dep_layer < layer`, and the special-case crate name check disappears completely.

---

## 2. Zero Footprint When `show_ai_features == false`

`FerroSchemUi::show_ai_features` defaults to `false`:
- The Assistant is one of the panels of the shared panel host (`PanelId::Assistant`). With `show_ai_features == false`, `change_panels` closes it however it was asked for, so there are no widgets, no registered controls and no secret lookups, and the command palette neither lists nor runs `ai.*` commands.
- Calling `set_show_ai_features(false)` closes the panel, clears any transient `api_key_draft`, and cancels any in-flight HTTP request (`stop_assistant_turn()`), so late responses are ignored by `request_id` mismatch.

---

## 3. Platform-Agnostic I/O via `PlatformRequest`

Just like native file dialogs stay out of `ui-egui`, assistant networking and OS keychain storage stay behind four new [`PlatformRequest`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app/tabs.rs) variants:
- `AssistantHttp { request_id, request }` — host dispatches the POST request on a background thread (desktop) or browser `fetch` (web) and feeds back `handle_assistant_http_response(request_id, result)`.
- `AssistantSecretLoad { slot }` — emitted at most once when the user opens the panel while `show_ai_features == true`.
- `AssistantSecretSave { slot, secret }` / `AssistantSecretDelete { slot }` — because `SecretString` redacts its `Debug` output, even logging the `PlatformRequest` queue prints `SecretString([REDACTED])`.

---

## 4. Non-Overlapping Floating Layout & Inline Proposal Diff Cards

In [`crates/ui-egui/src/assistant/panel.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/assistant/panel.rs) and [`crates/ui-egui/src/assistant/proposal_diff.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/assistant/proposal_diff.rs):
- **Placed by the panel host:** the panel floats against the right of the free space between the side panels by default, and can be moved, resized, collapsed, docked or made a full tab like any other. While it floats in its default place it also narrows the area `Fit [F]` frames.
- **Everything above the composer scrolls together:** Setup, status, Pending Proposals and the chat share one `ScrollArea`, proposals ahead of the chat, so Approve and Reject can be reached at any panel height. It sticks to the bottom only while there is nothing but chat. The composer stays in view, and a long prompt scrolls inside it.
- **Stale & sheet-mismatch feedback:** Each proposal card compares `base_document_revision` and `base_hier_path` against `Session::document_revision()` / `Session::hier_path()`, showing a red stale badge (`Force Apply` for revision drift; disabled on sheet mismatch) alongside itemized `+` / `-` / `~` instance, wire, pin, and property diffs.

---

## 5. Tier 2 Headless End-to-End Verification

[`crates/ui-egui/tests/assistant_panel.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/tests/assistant_panel.rs) verifies the full loop in ~10ms with zero network calls:
1. Prompt → `PlatformRequest::AssistantHttp` → mock OpenAI multi-tool call (`sch_instance_place` + `sch_wire_add`) → single coalesced `StagedProposal` with live schematic untouched.
2. Headless `egui` frame verifies non-overlapping layout + rendered diff card (`ai.proposal.card.1`, `ai.proposal.approve.1`, `ai.proposal.reject.1`).
3. Simulated pointer click on `Approve` mutates the schematic atomically, and a single `undo()` reverts both the resistor and wire together.
