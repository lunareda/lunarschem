# 19. Schematic Editing, Wire Routing, and Atomic Batches

In M4 Phase 2, FerroSchem gains its full schematic editing command set (`sch.wire.*`, `sch.instance.*`, `sch.prop.*`, `edit.*`, `doc.export`, `doc.grid.set`) inside [`crates/engine`](../../crates/engine/src/lib.rs). Every mutation routes through `Session::execute`, validates inputs before mutating, and commits an undoable snapshot.

---

## 1. EDA Concepts in Schematic Editing

### A. Orthogonal (Manhattan) Wire Routing & T-Junction Splitting
In [`crates/engine/src/edit_wire.rs`](../../crates/engine/src/editing/edit_wire.rs):
- **`direct` vs. `manhattan_h` / `manhattan_v`:** Dragging diagonally between `(x1, y1)` and `(x2, y2)` emits either one segment (if already horizontal/vertical) or an L-shaped pair through the elbow `(x2, y1)` (`manhattan_h`) or `(x1, y2)` (`manhattan_v`).
- **Automatic T-junction splitting (`split: true`):** When a new wire endpoint lands strictly in the interior of an existing wire (a T-junction), `split_existing_wires_at` splits the existing trunk into two segments while preserving its `lab=` and other properties. Conversely, `split_segment_at_existing_endpoints` splits a new wire if it crosses an existing wire endpoint. That keeps every branch individually selectable and movable later.

- **What a wire may join:** [`wire_route.rs`](../../crates/engine/src/editing/wire_route.rs) holds one router for the canvas's wire tool, for `sch.wire.add` and for the wires that stretch when a part is moved, with three rules.
  1. *A path the router picks joins only its two ends.* `route: "auto"`, the default when an end is a pin reference, tries the L, then the other corner, then searches for a way round. It never passes over another pin or joins another wire, and returns an error when there is no such path. The search is Dijkstra's algorithm over the lines that run beside each part: a state is a crossing plus the direction the wire came from, since a corner costs extra and may not sit on another wire.
  2. *A wire drawn straight through a part puts it in series.* It joins the pins on its way, and the stretch from one pin to the next is left out where the part is drawn between them, since it would short the part. Pins in a row down the side of a block have nothing drawn between them, so a wire can still tie them together. `split: false` keeps every segment as asked.
  3. *Crossing wires stay apart* unless one of them ends on the other, which is where the junction dot is drawn. The netlister has always worked this way (chapter 14).

- **Moving a part (`edit.move` with `rubberband`):** `plan_rubberband_updates` in [`edit_transform.rs`](../../crates/engine/src/editing/edit_transform.rs) plans each wire that ends on a moved part on the sheet as it will be after the move. `Obstacles::placed` takes closures that say where each part and wire goes, so the live preview needs no copy of the schematic. A wire that already joined something half way is taken from joint to joint, so nothing comes loose. When a wire has no clear way, the move is refused and the sheet stays as it was.

### B. Symbol Template Seeding & Auto-Designators
In [`crates/engine/src/edit_instance.rs`](../../crates/engine/src/editing/edit_instance.rs):
- When `sch.instance.place` places a symbol from `Session::library` (e.g. `devices/res.sym`), `build_instance_props` parses its `K { template="name=R1 value=1k m=1" }` attribute using [`parse_template_props`](../../crates/core/src/props.rs#L81) to seed default parameters.
- If the caller didn't override `"name"`, `next_auto_designator` scans existing instances in the sheet and increments the numeric suffix (`R1` → `R2` → `R3`).

### C. World-Axis D4 Mirroring
In xschem's coordinate convention (`flip` mirrors local `x` *before* `rot` clockwise rotation), flipping an already-rotated instance in world space is **not** just toggling `inst.flip`:
- Mirroring across the vertical world axis (`axis: "x"`, $(x, y) \mapsto (-x, y)$) sets `rot' = (4 - rot) mod 4` and `flip' = !flip`.
- Mirroring across the horizontal world axis (`axis: "y"`, $(x, y) \mapsto (x, -y)$) sets `rot' = (6 - rot) mod 4` and `flip' = !flip`.
`edit_instance::tests::moves_rotates_flips_and_deletes_instances_accurately` exhaustively checks all 8 `D4` `(rot, flip)` states against [`transform_symbol_point`](../../crates/core/src/geometry.rs#L80).

---

## 2. Rust Patterns in This Slice

### A. Validate-Before-Mutate & Descending-Index `Vec::remove`
Every move/delete command (`sch.wire.move`, `sch.instance.move`, `edit.move`) resolves all target indices and computes all new finite/snapped `Point`s into a temporary `Vec` *before* writing to `Schematic`. If the 5th coordinate is `NaN`, the 1st–4th items stay untouched.

When deleting multiple indices from a `Vec` (`wires` or `instances`), we iterate `targets.iter().rev()` (highest index to lowest). Deleting from the back never shifts any lower index that still needs to be removed.

### B. Atomic Grouped Batches (`edit.batch`) with `in_batch` Guard
AI agents and composite UI actions execute multi-step edits via [`cmd_edit_batch`](../../crates/engine/src/editing/edit.rs):
1. Snapshot `(document, document_name, selection, grid_spacing, snap_to_grid, revision)`.
2. Set `self.in_batch = true` so individual sub-commands skip pushing intermediate `History` entries via `commit_edit`.
3. Run each step **without early `?` returns**—instead capture any error in `step_err`, always reset `self.in_batch = false`, and restore the pre-batch snapshot on failure.
4. On success, record **one** grouped `HistoryEntry` (`is_group: true`, `step_count: N`) so `edit.undo` reverts the entire batch in one step.

This exact `edit.batch` primitive is what M6's `ai.review_before_apply` will stage and preview as a diff before applying.
