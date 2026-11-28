# 19. Schematic Editing, Wire Routing, and Atomic Batches

In M4 Phase 2, FerroSchem gains its full schematic editing command set (`sch.wire.*`, `sch.instance.*`, `sch.prop.*`, `edit.*`, `doc.export`, `doc.grid.set`) inside [`crates/engine`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/lib.rs). Every mutation routes through `Session::execute`, validates inputs before mutating, and commits an undoable snapshot.

---

## 1. EDA Concepts in Schematic Editing

### A. Orthogonal (Manhattan) Wire Routing & T-Junction Splitting
In [`crates/engine/src/edit_wire.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/edit_wire.rs):
- **`direct` vs. `manhattan_h` / `manhattan_v`:** Dragging diagonally between `(x1, y1)` and `(x2, y2)` emits either one segment (if already horizontal/vertical) or an L-shaped pair through the elbow `(x2, y1)` (`manhattan_h`) or `(x1, y2)` (`manhattan_v`).
- **Automatic T-junction splitting (`split: true`):** When a new wire endpoint lands strictly in the interior of an existing wire (a T-junction), `split_existing_wires_at` splits the existing trunk into two segments while preserving its `lab=` and other properties. Conversely, `split_segment_at_existing_endpoints` splits a new wire if it crosses an existing wire endpoint. That keeps every branch individually selectable and movable later.

### B. Symbol Template Seeding & Auto-Designators
In [`crates/engine/src/edit_instance.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/edit_instance.rs):
- When `sch.instance.place` places a symbol from `Session::library` (e.g. `devices/res.sym`), `build_instance_props` parses its `K { template="name=R1 value=1k m=1" }` attribute using [`parse_template_props`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/core/src/props.rs#L81) to seed default parameters.
- If the caller didn't override `"name"`, `next_auto_designator` scans existing instances in the sheet and increments the numeric suffix (`R1` → `R2` → `R3`).

### C. World-Axis D4 Mirroring
In xschem's coordinate convention (`flip` mirrors local `x` *before* `rot` clockwise rotation), flipping an already-rotated instance in world space is **not** just toggling `inst.flip`:
- Mirroring across the vertical world axis (`axis: "x"`, $(x, y) \mapsto (-x, y)$) sets `rot' = (4 - rot) mod 4` and `flip' = !flip`.
- Mirroring across the horizontal world axis (`axis: "y"`, $(x, y) \mapsto (x, -y)$) sets `rot' = (6 - rot) mod 4` and `flip' = !flip`.
`edit_instance::tests::moves_rotates_flips_and_deletes_instances_accurately` exhaustively checks all 8 `D4` `(rot, flip)` states against [`transform_symbol_point`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/core/src/geometry.rs#L80).

---

## 2. Rust Patterns in This Slice

### A. Validate-Before-Mutate & Descending-Index `Vec::remove`
Every move/delete command (`sch.wire.move`, `sch.instance.move`, `edit.move`) resolves all target indices and computes all new finite/snapped `Point`s into a temporary `Vec` *before* writing to `Schematic`. If the 5th coordinate is `NaN`, the 1st–4th items stay untouched.

When deleting multiple indices from a `Vec` (`wires` or `instances`), we iterate `targets.iter().rev()` (highest index to lowest). Deleting from the back never shifts any lower index that still needs to be removed.

### B. Atomic Grouped Batches (`edit.batch`) with `in_batch` Guard
AI agents and composite UI actions execute multi-step edits via [`cmd_edit_batch`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/edit.rs):
1. Snapshot `(document, document_name, selection, grid_spacing, snap_to_grid, revision)`.
2. Set `self.in_batch = true` so individual sub-commands skip pushing intermediate `History` entries via `commit_edit`.
3. Run each step **without early `?` returns**—instead capture any error in `step_err`, always reset `self.in_batch = false`, and restore the pre-batch snapshot on failure.
4. On success, record **one** grouped `HistoryEntry` (`is_group: true`, `step_count: N`) so `edit.undo` reverts the entire batch in one step.

This exact `edit.batch` primitive is what M6's `ai.review_before_apply` will stage and preview as a diff before applying.
