# 57. Power-User Editing, Orthogonal Rubberbanding, Cross-Sheet Highlighting, Find & Replace, and Analog-Aware ERC

> **Where this lives in the code:**
> - [`crates/netlist/src/erc.rs`](../../crates/netlist/src/erc.rs) — 11-rule analog-aware ERC engine + hierarchical subcircuit traversal
> - [`crates/engine/src/edit_clipboard.rs`](../../crates/engine/src/editing/edit_clipboard.rs) — canonical S-expression clipboard (`edit.copy`/`cut`/`paste`/`duplicate`)
> - [`crates/engine/src/edit_transform.rs`](../../crates/engine/src/editing/edit_transform.rs) — rigid multi-object D4 transforms (`edit.rotate`/`flip`) & rubberband `edit.move`
> - [`crates/engine/src/highlight.rs`](../../crates/engine/src/select/highlight.rs) & [`crates/engine/src/sheet.rs`](../../crates/engine/src/documents/sheet.rs) — multi-net color highlights (`net.highlight.*`), `hier.navigate`, & cross-sheet propagation
> - [`crates/engine/src/search.rs`](../../crates/engine/src/select/search.rs) & [`crates/engine/src/history.rs`](../../crates/engine/src/changes/history.rs) — `doc.find` / `doc.replace` + directional `library_deltas` cross-sheet undo
> - [`crates/engine/src/erc.rs`](../../crates/engine/src/verification/erc.rs) & [`apps/ferroschem-cli/src/erc.rs`](../../apps/ferroschem-cli/src/design/erc.rs) — `erc.run` & `ferroschem-cli erc`
> - [`crates/ui-egui/src/{canvas/clipboard,checks/find_replace,checks/erc}.rs`](../../crates/ui-egui/src/canvas/clipboard.rs) — Paste ghost, modal `Move [M]`, live rubberband preview, Find/Replace, & ERC Diagnostics UI

---

## 1. Orthogonal Rubberband Wires (`RubberbandMode`)

In schematic capture, moving a component whose pins touch existing wires can behave in three ways:
- **`Off`**: Only selected objects translate (default for headless `edit.move` calls so scripted edits stay deterministic).
- **`Straight`**: Attached unselected wire endpoints follow the moved pin/wire directly (classic `xschem` pull, which can introduce diagonal wires).
- **`Orthogonal`** (UI default): Keeps existing horizontal and vertical wires orthogonal!

The rule in [`plan_rubberband_updates`](../../crates/engine/src/editing/edit_transform.rs) is clean and deterministic:
1. Before mutating, collect all pre-move **anchor points** on the selection (resolved pin world positions from `transform_symbol_point` + selected wire endpoints).
2. Find every unselected wire whose `a` or `b` coincides with an anchor (`points_coincident` within `COORD_EPSILON`).
3. Map each attached endpoint through the exact same group D4 transform + translation (`p_new`).
4. For an orthogonal wire with one fixed end `fixed`:
   - If `p_new` stays collinear (`p_new.y == fixed.y` for H, `p_new.x == fixed.x` for V), simply stretch the wire endpoint.
   - If pulled off-axis, shorten/extend the original wire to the elbow (`(p_new.x, fixed.y)` for H, `(fixed.x, p_new.y)` for V) and append one clean orthogonal jog wire `(elbow, p_new)`.
5. Export `preview_rubberband_wires(...)` so `L4 ui-egui` paints **the exact same** rubberband geometry live during both mouse drag-move and modal `Move [M]`, and commits move + rotation/flip + rubberband in a single undo step.

---

## 2. Exact Rigid Multi-Object D4 Transforms (`Transform2d::compose`)

Rather than writing separate rotation/mirror formulas for points, arcs, text, and instances, [`edit_transform.rs`](../../crates/engine/src/editing/edit_transform.rs) reuses `L1 render`'s dihedral `D4` group (`Transform2d`):
- Every rotation (`R`) and flip (`X`/`Y`/`Shift+F`) composes into a single `Transform2d(0, rot, flip)` via `Transform2d::compose`.
- Single-instance selections default their pivot to `inst.pos` so `R`/`X`/`Y` rotates in-place; multi-object selections pivot around their bounding-box center.
- `d4_to_move_params` in [`canvas/clipboard.rs`](../../crates/ui-egui/src/canvas/clipboard.rs) converts any composed `(Rotation, flip)` state back into `(rot_turns, flip_x, flip_y)` so pressing `R`, `X`, or `Y` in any order during `DragMove` or modal `Move [M]` matches the final `edit.move` commit bit-for-bit.

---

## 3. Canonical Clipboard & Workspace-Shared Paste Ghost

- `edit.copy` and `edit.cut` serialize selected wires, instances, pins, and graphics into a canonical native `.fsch`/`.fsym` S-expression snippet (`MAX_CLIPBOARD_BYTES = 4 MiB`) and record its bounding-box center `anchor`.
- `FerroSchemUi::clipboard_snippet` lives directly on `FerroSchemUi` rather than inside `WorkspaceTab`, so Copy in Tab A → `Begin Paste` (`Ctrl/Cmd+V`) in Tab B works seamlessly, while `edit.paste` auto-renumbers instance designators (`next_auto_designator`) and deduplicates symbol pin names.
- `L4 ui-egui` parses clipboard snippets through `ferroschem_engine::parse_clipboard_snippet`, preserving the `L4 -> L2` layer boundary (`xtask layers` forbids `ui-egui -> format`).

---

## 4. Cross-Sheet Net Highlighting & Single-Undo Hierarchical Replace

- `Session::highlighted_nets` maps `net_name -> color_index (0..8)`.
- On `hier.descend` and `hier.ascend`, [`highlight.rs`](../../crates/engine/src/select/highlight.rs) propagates highlights through both `is_global` nets and instance-pin-to-child-port mapping (matching exact port names and expanded bus bits via `expand_label`).
- `doc.find` and `doc.replace` support `scope: "sheet" | "hierarchy"` with bounded `regex-lite` (`MAX_QUERY_LEN = 512`), case/whole-word/property-key filters, and AI staging protection (rejecting `scope: "hierarchy"` inside AI proposals).
- **Directional `HistoryEntry::library_deltas`:** To make hierarchical `doc.replace` undoable in a single step without cloning the entire symbol/subcircuit library on every edit, [`HistoryEntry`](../../crates/engine/src/changes/history.rs) stores `library_deltas: BTreeMap<String, (Schematic, Schematic)>` (`before`, `after`) only for modified subcircuits, and `restore_from_history` replays `(before)` when stepping backward or `(after)` when stepping forward across `edit.undo`, `edit.redo`, and `edit.history.goto`.

---

## 5. Analog-Aware 11-Rule ERC (`crates/netlist/src/erc.rs`)

Digital-only ERCs flood analog schematics with false positives whenever two passive terminals meet. [`crates/netlist/src/erc.rs`](../../crates/netlist/src/erc.rs) distinguishes:
- **`PinDirection::InOut`**: Treated as bidirectional analog terminals (passives, MOSFETs, BJTs) — never flagged as `MultipleOutputDrivers`, while still satisfying `UndrivenInput` when connected to a `PinDirection::In` terminal.
- **`PinDirection::Out` & `InputPort`**: Counted as explicit output drivers (`MultipleOutputDrivers` when `>= 2` on a net).
- **11 Rules**: `DuplicateDesignator`, `NetShort`, `UnresolvedSymbol`, `MultipleOutputDrivers`, `UndrivenInput`, `FloatingNet`, `UnconnectedPin`, `UnnamedPort`, `DuplicatePort`, `BusWidthMismatch`, and opt-in `OffGridEndpoint` (`check_grid`), honoring `erc_ignore=true` and `spice_ignore=true`.
- **`hier_path` & `hier.navigate`**: Every issue and Find match records `hier_path: Vec<String>`, letting the ERC Diagnostics and Find & Replace panels jump into nested subcircuits, select the offending object, and pan the camera onto it in one click.
