# 18. Command Registry, Canonical Selection, and Bounded History

Milestone M4 begins by turning [`crates/engine`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/lib.rs) from a flat command `match` into a self-describing, stateful command engine with canonical selection, bounded undo/redo, and per-sheet hierarchy isolation ([ADR 0005](../../plan/adr/0005-editing-commands-history-and-selection.md)).

---

## 1. EDA Mental Model: Why Selection & History Belong in `L2 engine`

In traditional desktop EDA tools, the GUI owns which wires/components are highlighted and maintains its own undo list. That breaks down the moment an AI assistant, CLI script, or MCP client runs beside the human user:
- If an AI agent deletes or moves components, the GUI's stale index-based selection could point at deleted wires or crash.
- If the bottom `History` scrubber lives in the GUI while `edit.undo` lives in the engine, the two timelines drift apart.

In FerroSchem:
1. **Canonical `SelectionSet` lives in `L2 engine`** ([`selection.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/selection.rs)): Every client (`ui-egui`, CLI, MCP, tests) queries and mutates the same `wires`, `instances`, and `pins` sets via `sel.*` commands.
2. **Bounded `History` unifies Undo/Redo and Timeline Scrubbing** ([`history.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/history.rs)): Each snapshot captures both the `Document` and its `SelectionSet`, so undoing a delete restores the deleted items *and* your selection.
3. **Per-sheet Hierarchy Isolation** ([`sheet.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/sheet.rs)): Descending into a subcircuit pushes the parent sheet's document, selection, and undo stack onto `HierarchyEntry`, and ascending writes the edited child schematic back into `Session::library`.

---

## 2. Rust Patterns in This Slice

### A. `BTreeSet<usize>` for Deterministic Selection
In [`crates/engine/src/selection.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/selection.rs), `SelectionSet` uses `BTreeSet<usize>` rather than `Vec<usize>` or `HashSet<usize>`:
- **Automatic deduplication:** Adding index `2` twice leaves `{2}`.
- **Deterministic sorted iteration:** JSON responses (`"wires": [0, 2, 5]`) and tests never depend on hash randomization.
- **Safe pruning with `.retain(...)`:** `SelectionSet::sanitize(&doc)` removes any out-of-bounds index or wrong-document-kind selection in one pass.

### B. Exact Slab Clipping for Crossing Box Selection (`sel.box`)
A diagonal wire from `(0, 100)` to `(100, 0)` has an axis-aligned bounding box spanning `(0, 0)..(100, 100)`. Checking only `rect.intersects(&wire_bbox)` would falsely select that diagonal wire when you drag a tiny marquee box near `(0, 0)..(20, 20)`.
`segment_intersects_box` uses parametric Liang–Barsky slab clipping (`t ∈ [0.0, 1.0]`) against the four box edges so `crossing: true` only hits segments that actually enter the marquee rectangle.

### C. `VecDeque<HistoryEntry>` with Entry & Object Caps
[`History`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/history.rs) stores snapshots in a `std::collections::VecDeque`:
- `VecDeque::pop_front()` evicts the oldest snapshot in $O(1)$ time whenever `entries.len() > MAX_HISTORY_ENTRIES` (`128`) or total retained objects exceed `MAX_HISTORY_OBJECTS` (`200_000`), always keeping at least the active snapshot (`entries.len() > 1`).
- Non-destructive `goto(index)` moves `cursor` without truncating future snapshots, while `push(...)` calls `entries.truncate(self.cursor + 1)` to discard an obsolete redo branch when a new edit occurs after undo.

### D. `std::mem::replace` for Per-Sheet Hierarchy Swapping
When `hier.descend` enters a subcircuit in [`crates/engine/src/sheet.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/sheet.rs), `Session` swaps four fields (`document`, `document_name`, `selection`, `history`) into the child's fresh state using `std::mem::replace` and stores the old values inside `HierarchyEntry`—zero extra heap clones of the parent's undo stack.

### E. Safe Grid Snap (`-0.0` Cleanup) & Modular Quarter-Turns (`rem_euclid`)
In [`crates/core/src/geometry.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/core/src/geometry.rs):
- `Point::snap_to_grid(step)` rejects non-finite coordinates or non-positive steps by returning `Option<Point>`, and converts `-0.0` (`(-1.0 / 20.0).round() * 20.0`) to `+0.0` so serialized `.sch`/`.fsch` files never emit `-0`.
- `Rotation::rotate_quarter_turns(delta)` uses `(turns as i32).wrapping_add(delta).rem_euclid(4)` rather than `%`, because Rust's `%` operator preserves negative signs (`(-1) % 4 == -1`), whereas `rem_euclid(4)` always yields `0..=3`.

### F. Self-Testing Command Registry Parity
[`crates/engine/src/registry.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/registry.rs) pairs `command_catalog()` (`cmd.list`) with `Session::is_enabled(id)`. Its unit test iterates every `CommandMeta` and executes `Session::execute(meta.id, &json!({}))` to assert that no catalog entry ever returns `EngineError::UnknownCommand`—catching registry/dispatch drift at compile-and-test time.
