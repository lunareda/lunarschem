# Symbol Editor Commands, Shared Graphics & "Make Symbol from Schematic"

> **Where this lives:**
> - [`crates/engine/src/edit_gfx.rs`](../../crates/engine/src/editing/edit_gfx.rs) — Shared `gfx.*` primitive editing (`line`, `rect`, `arc`, `polygon`, `text`) on both `Symbol` and `Schematic`
> - [`crates/engine/src/edit_sym.rs`](../../crates/engine/src/editing/edit_sym.rs) — Symbol pin editing (`sym.pin.{add,update,move,delete,reorder}`)
> - [`crates/engine/src/make_symbol.rs`](../../crates/engine/src/editing/make_symbol.rs) — `generate_symbol_from_schematic` & `sym.generate_from_schematic`
> - [`crates/engine/src/selection.rs`](../../crates/engine/src/select/selection.rs), [`edit.rs`](../../crates/engine/src/editing/edit.rs), [`sheet.rs`](../../crates/engine/src/documents/sheet.rs), [`diff.rs`](../../crates/engine/src/changes/diff.rs) — Graphic selection, generalized `edit.{move,delete}`, `doc.new`, `doc.netlist_block.*`, and `DocumentDiff`
> - [`apps/ferroschem-cli/src/make_symbol.rs`](../../apps/ferroschem-cli/src/design/make_symbol.rs) — `ferroschem-cli make-symbol`

---

## 1. The EDA Mental Model: What Makes a Symbol?

A schematic sheet is a *circuit* (wires, instances, nets). A symbol (`.fsym` or `.sym`) is a *reusable interface* to a primitive or subcircuit:

1. **Body graphics (`Graphics`):** Cosmetic lines, rectangles, arcs/circles, polygons, and `@name` / `@symname` template text. Notice that `L0 core` gives `Symbol` and `Schematic` the exact same `Graphics` struct — so our editing commands (`gfx.*`) work identically on both!
2. **Ordered electrical pins (`Vec<Pin>`):** A symbol's pin order is *electrically significant* because SPICE `@pinlist` expands pins in `sym.pins` order (`0, 1, 2, ...`). Reordering pins (`sym.pin.reorder`) therefore changes the netlist port sequence without redrawing the symbol.
3. **Metadata & netlist blocks (`props`, `netlist_blocks`):** `type=subcircuit`, `format="@name @pinlist @symname"`, `template="name=x1"`, plus optional verbatim blocks (`spice`, `verilog`, `vhdl`).
4. **Make Symbol from Schematic:** Instead of drawing a box and copying 20 pin names by hand, `sym.generate_from_schematic` scans a schematic's interface ports (`ipin`, `opin`, `iopin`, `generic_pin`), sorts them by schematic `Y`, arranges them around a clean box (`classic` left/right or `power_tb` with `VDD`/`VCC` on top and `VSS`/`GND` on bottom), and preserves existing symbol properties when regenerating over an existing symbol.

---

## 2. Shared `gfx.*` Commands & Polymorphic Document Access

Because both `Document::Schematic` and `Document::Symbol` hold a `Graphics` field, two tiny accessor helpers in [`edit_gfx.rs`](../../crates/engine/src/editing/edit_gfx.rs) let all 15 `gfx.*` commands stay completely document-agnostic:

```rust
pub(crate) fn graphics_of(doc: &Document) -> &Graphics {
    match doc {
        Document::Schematic(sch) => &sch.graphics,
        Document::Symbol(sym) => &sym.graphics,
    }
}

pub(crate) fn graphics_of_mut(doc: &mut Document) -> &mut Graphics {
    match doc {
        Document::Schematic(sch) => &mut sch.graphics,
        Document::Symbol(sym) => &mut sym.graphics,
    }
}
```

Every primitive command (`gfx.line.*`, `gfx.rect.*`, `gfx.arc.*`, `gfx.polygon.*`, `gfx.text.*`) validates finite coordinates, enforces upper bounds (`MAX_POLYGON_POINTS = 1_024`, `MAX_TEXT_LEN = 16_384`), optionally snaps to `Session.grid_spacing`, and calls `self.commit_edit(...)` so every edit is automatically undoable, batchable, and AI-stageable.

---

## 3. Keeping `SelectionSet` & `edit.move` DRY

To move any mix of wires, instances, pins, lines, rects, arcs, polygons, and texts in one atomic `edit.move` step without duplicating validate-before-mutate loops, [`edit.rs`](../../crates/engine/src/editing/edit.rs) factors two small generic helpers:

- `plan_pair_moves` — validates and snaps `(Point, Point)` items (`Wire`, `Line`, `Rect`) before mutating anything.
- `plan_single_moves` — validates and snaps single-`Point` items (`Instance`, `Pin`, `Arc`, `Text`).
- `apply_pair_moves` / `apply_single_moves` — writes all validated coordinates in one pass.

If any coordinate overflows or fails snapping, `edit.move` returns `Err(EngineError::InvalidParams(...))` before touching `self.document`.

---

## 4. Permutation-Validated `sym.pin.reorder` & Selection Remapping

Reordering pins must never lose pins, duplicate indices, or leave `self.selection.pins` pointing at the wrong pin! [`cmd_sym_pin_reorder`](../../crates/engine/src/editing/edit_sym.rs) accepts either `{ "from": i, "to": j }` or `{ "order": [...] }`:

1. Validate `order` is an exact permutation of `0..pins.len()` using a `seen: Vec<bool>` table.
2. Build an inverse map `old_to_new[old_idx] = new_idx`.
3. Reorder `sym.pins` via `std::mem::take` + indexed lookup (no `unwrap()`).
4. Remap `self.selection.pins` through `old_to_new` so selected pins follow their moved positions.

---

## 5. `make_symbol.rs`: Two-Mode Port Layout & Property Preservation

Adapted from `xschem`'s `make_sym.awk`, [`generate_symbol_from_schematic`](../../crates/engine/src/editing/make_symbol.rs):

- Resolves each instance's symbol `type` (`ipin`, `opin`, `iopin`, `generic`) with basename fallback, skipping empty or duplicate `lab=` names while returning structured `warnings` rather than failing.
- Keeps `generic_pin` on `LayerRole::Custom(3)` (`B 3` box) so SPICE `@pinlist` never mistakes RTL generic parameters for electrical pins.
- Supports `PinLayoutMode::Classic` (inputs/generics left, outputs/inouts right) and `PinLayoutMode::PowerTopBottom` (classifying `VDD`/`VCC` rails to the top edge and `VSS`/`GND` rails to the bottom edge with widened body width when needed).
- Preserves existing `props`, `comment`, and `netlist_blocks` by default (`preserve_existing_props: true`) while supplying clean vendor-neutral defaults (`type=subcircuit`, `format="@name @pinlist @symname"`, `template="name=x1"`) for brand-new symbols.

---

## 6. Verification Checklist

- [`crates/engine/tests/symbol_editor_integration.rs`](../../crates/engine/tests/symbol_editor_integration.rs) verifies `doc.new`, all 15 `gfx.*` commands, all 5 `sym.pin.*` commands, `doc.netlist_block.*`, `sel.box`, `edit.move`, `edit.delete`, `edit.undo`/`redo`, `.fsym`/`.sym` round-trips, SVG/PNG `view.render`, AI `DocumentDiff` staging, and `sym.generate_from_schematic` (`classic` + `power_tb` + hierarchical `netlist.spice`).
- [`apps/ferroschem-cli/tests/cli_exec_export.rs`](../../apps/ferroschem-cli/tests/cli_exec_export.rs) verifies `ferroschem-cli make-symbol` across `.sym`, `.fsym`, `--layout power-tb`, and property preservation over an existing file.
