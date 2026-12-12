# 21. Interactive Canvas Tools and UI Modularization

Milestone M4 concludes in Phase 4 by adding live interactive editing tools (`Select`, `Wire [W]`, `Place [I]`, and click-drag move) to [`crates/ui-egui`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/lib.rs) while splitting UI responsibilities cleanly into right-sized modules.

---

## 1. EDA Mental Model: Transient Tool Ghosts vs. Single-Commit `L2` Commands

While drawing a wire or dragging a component across the screen at 60 FPS, the UI should **never** push 60 intermediate mutations into `History`:
1. **`L3 ui-egui` owns transient preview state** (`WireDrawState`, `PlaceToolState`, `DragMoveState`, `marquee_anchor`) and paints instant feedback in [`canvas/paint.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas/paint.rs) (`paint_wire_preview`, `paint_place_ghost`, `paint_drag_move_ghost`, `paint_snap_cursor`).
2. **Mouse click / release emits one `L2` command** (`sch.wire.add`, `sch.instance.place`, or `edit.move`), creating exactly one undoable snapshot and bumping `Session::revision()` so nets and SPICE netlists update immediately.
3. **CAD `Esc` hierarchy:** one press does one thing, the first that applies: close a dialog, the component picker or the command palette → close the floating panel whose text field has focus (a docked or full-tab panel only loses focus) → cancel canvas work (wire start, shape, drag, paste, marquee) → return to `Select` → close the floating panel used most recently → leave a full tab (it stays open) → clear selection/net → return from Home. The rule is a pure function, `escape_action` in [`escape.rs`](../../crates/ui-egui/src/app/escape.rs), so a table test can check the order. egui drops text focus before the app sees `Esc`, which is why the focused field is remembered at the end of each frame.

---

## 2. Rust Patterns in This Slice

### A. Grouping Arguments into `CanvasToolInput<'a>`
When [`draw_canvas`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas/mod.rs) grew interactive tool inputs (`active_tool`, `snap_to_grid`, `grid_spacing`, `selection`, `marquee_anchor`, `wire_draw`, `place_tool`, `drag_move`), passing 15 separate parameters would violate clarity and trigger `clippy::too_many_arguments`. Bundling tool state into `CanvasToolInput<'a>` with explicit mutable borrows (`&'a mut`) keeps the call site readable and type-safe.

### B. Cohesive Module Splitting in `crates/ui-egui`
Extracting [`types.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app/types.rs), [`browser.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/library/browser.rs), and [`canvas/paint.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas/paint.rs) keeps every file in `crates/ui-egui/src/` well under `AGENTS.md`'s 700-line threshold while re-exporting public types cleanly from `app.rs` and `lib.rs`.
