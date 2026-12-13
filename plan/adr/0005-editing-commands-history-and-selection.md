# ADR 0005: Editing Commands, Bounded History, Canonical Selection, and UI Icons (M4)

Status: Accepted
Date: 2026-11-28

## Context

Milestone M4 introduces schematic editing, undo/redo, and selection across FerroSchem's layered
architecture (`L0 core` → `L2 engine` → `L3 ui-egui`). Before adding editing commands, we resolved
six foundational design choices covering history storage, wire routing semantics, subcircuit
hierarchy editing, M4 command scope, and the UI icon/command-palette system.

## Decisions

### 1. Bounded Document-Snapshot Stack in `L2 engine`
`L2 ferroschem-engine` owns a bounded `History` stack (`VecDeque<HistoryEntry>`) capped at
`MAX_HISTORY_ENTRIES = 128` and `MAX_HISTORY_OBJECTS = 200_000`.
- `edit.undo`, `edit.redo`, and non-destructive timeline scrubbing (`edit.history.goto`) operate on
  the single `History` stack in `L2`, replacing the read-only UI-local `HistorySnapshot` in
  `crates/ui-egui`.
- Executing a mutating edit while `cursor < len - 1` truncates the redo tail before pushing the new
  snapshot.
- Each snapshot captures `{ label, command_id, is_group, step_count, document, document_name,
  selection }` so undo/redo restores both circuit state and selection atomically.

### 2. Canonical `SelectionSet`, `revision: u64`, and `CommandMeta` Registry in `L2 engine`
- Selection lives in `L2 engine` as `SelectionSet { wires, instances, pins }` (`BTreeSet<usize>`),
  kept valid across deletions, undo/redo, and document loads. `L3 ui-egui` keeps only transient
  pointer/tool state (active tool, hover, marquee box, drag preview).
- `Session` exposes a monotonic `revision(&self) -> u64` incremented on any document, history,
  library, or hierarchy state change so `ui-egui` (and external adapters) refresh connectivity and
  netlists automatically.
- `crates/engine/src/registry.rs` defines `CommandMeta` (`id`, `label`, `category`,
  `mutates_document`, `params_schema`), `cmd.list`, and `Session::is_enabled(id)`.

### 3. Wire Editing Semantics (`sch.wire.add` in Phase 2)
- `sch.wire.add` supports `route: "direct" | "manhattan_h" | "manhattan_v"` so L-shaped wires commit
  as 1–2 orthogonal segments in one undo step.
- `sch.wire.add` defaults to `split: true`, automatically splitting any existing wire whose interior
  intersects a newly placed wire endpoint (preserving existing wire properties).

### 4. Per-Sheet Hierarchy Undo & Subcircuit Write-Back
- Descending into a subcircuit (`hier.descend`) saves the parent sheet's `document`,
  `document_name`, `selection`, and `history` onto `HierarchyEntry` and opens a fresh per-sheet
  `History` + `SelectionSet` for the child sheet.
- Ascending (`hier.ascend`) writes the edited child `Schematic` back into `Session::library` under
  its resolved key before restoring the parent's snapshot, selection, and undo stack.
- Saving: each subcircuit sheet is written to its own file, never into the parent's (ADR 0015).

### 5. M4 Scope: Schematic Editing First
- M4 focuses on Schematic editing (`sch.wire.*`, `sch.instance.*` with `template=` seeding and
  auto-designators, `sch.prop.*`, `sel.*`, `edit.*`, `doc.export`, `doc.grid.set`).
- Symbol editing commands (`sym.pin.*`, `sym.gfx.*`) are deferred to a follow-up slice.

### 6. Unified UI Stroke Icons & Command Palette (Phases 3–4)
- `crates/ui-egui` will use a unified 16×16 stroke-icon module (`1.5px` stroke grid) combining
  ISC-licensed Lucide vector paths (attributed in `ATTRIBUTION.md`) for general UI actions with
  custom in-house EDA glyphs (wire, place, rotate, flip, net, subcircuit).
- A `Search commands [S]` command palette will query `cmd.list` directly so every enabled engine
  command is discoverable via keyboard and UI.

## Consequences

- `crates/engine` remains `wasm32`-clean and filesystem-free while acting as the single source of
  truth for command schemas, selection, undo/redo, and timeline scrubbing.
- M5 MCP integration can expose `command_catalog()` / `cmd.list` directly without duplicating
  schemas.
- M6 `ai.review_before_apply` can stage `edit.batch` payloads directly on top of the grouped undo
  model (`is_group`, `step_count`).
