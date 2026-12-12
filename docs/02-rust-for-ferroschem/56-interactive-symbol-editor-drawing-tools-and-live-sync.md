# 56. Interactive Symbol Editor, Drawing Tools & Live Cross-Tab Sync

Now that `L2 engine` owns shared `gfx.*` primitives, `sym.pin.*` commands, and `sym.generate_from_schematic`, `L4 ferroschem-ui-egui` can provide a complete interactive **Symbol Editor** without duplicating any geometry or persistence logic inside UI callbacks.

In this chapter we examine how four Rust patterns fit together across [`crates/ui-egui`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/lib.rs) and [`apps/ferroschem-web`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/bridge.rs):
1. Pure UI draft/commit separation (`SymbolDrawState` -> `SymbolDrawCommits` -> `Session::execute`).
2. Centering `(0, 0)` symbol origin crosshairs on empty sheets.
3. Focus-safe typed Symbol & Graphic Inspectors (`SymbolInspectorDrafts`).
4. Live cross-tab library synchronization (`sync_active_symbol_to_other_tabs`) without adding a `ferroschem-format` dependency to `ui-egui`.

---

## 1. Transient Drawing State vs. Atomic Command Commits

Multi-click CAD tools (`Line`, `Rect`, `Arc`, `Polygon`, `Text`, `Pin`) have two very different lifecycles:
- **In-progress preview (ephemeral, UI-only):** As the user moves the pointer after clicking corner 1 of a rectangle or adding vertices to a polygon, nothing should touch `Session::history()` yet. That transient state lives in [`SymbolDrawState`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/types.rs).
- **Finished primitive (canonical, undoable):** When the final click (`DrawLine`, `DrawRect`, `DrawArc`, `DrawPin`, `DrawText`) or `Enter` / double-click / `Finish` button (`DrawPolygon`) fires, [`handle_symbol_draw_input`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/canvas/draw.rs) writes an option into a per-frame outbox (`SymbolDrawCommits`), and [`FerroSchemUi::commit_draw_commits`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/actions.rs) dispatches one `sym.pin.add` or `gfx.*.add` command through `Session::execute`.

Why this split? Because `canvas_draw` only borrows `&Symbol`, `Camera2d`, and `&mut SymbolDrawState` — it never borrows `Session` mutably inside pointer handling, eliminating borrow-checker conflicts and guaranteeing every created pin or graphic lands in the unified `History` timeline.

> **Centering empty sheets around `(0, 0)`:** When opening a brand-new symbol via `+ New Blank Symbol` (`open_new_symbol_tab`), the document has zero primitives (`scene.bounds == None`). Rather than skipping auto-fit and leaving `(0, 0)` at top-left screen coordinates behind the chrome, [`app.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/mod.rs) falls back to `BoundingBox::from_points((-160, -120), (160, 120))` so the gold `(0, 0)` origin crosshair always sits squarely inside `unoccluded_rect`.

---

## 2. Hit-Testing & Ghost Previews Across Symbols and Schematics

[`HitTarget`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/canvas/snap.rs) adds `Line(usize)`, `Rect(usize)`, `Arc(usize)`, `Polygon(usize)`, and `Text(usize)` alongside `Wire`, `Instance`, and `Pin`:
- `hit_test_graphics` checks segment distance for lines and polygon edges, border/interior distance for rectangles, swept circular arc bounds using `angle_in_arc(angle, start, sweep)`, and bounding-box hit for texts.
- [`canvas/overlay.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/canvas/overlay.rs) renders selection highlights, hover highlights, and drag-move ghost outlines uniformly for both `Document::Symbol` and `Document::Schematic`, while `commit_move_selection` delegates to the shared `L2` `edit.move` command.

Every `match hit` across `ui-egui` (including [`canvas/probe.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/canvas/probe.rs) and [`actions.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/actions.rs)) explicitly lists the five new variants so adding another primitive type triggers a compile-time exhaustiveness check instead of silent fallback behavior.

---

## 3. Focus-Safe Symbol Metadata, Ordered Pins & Typed Graphics

In immediate-mode `egui`, binding a `TextEdit` directly to live model fields fights user typing (e.g., partial numbers like `"-"` or `"-1."` fail `.parse::<f64>()` mid-edit). [`inspector/symbol.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/inspector/symbol.rs) uses [`SymbolInspectorDrafts`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/inspector/symbol.rs#L38) synchronized by [`sync_symbol_inspector_drafts`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/inspector/symbol.rs#L95) only when `Session::revision()` or selection changes:

| Inspector Context | Controls & Commands Dispatched |
| :--- | :--- |
| **Symbol Overview** (no selection) | `type` preset `ComboBox` + custom input, `format`, `verilog_format`, `vhdl_format`, `template` (`sch.prop.{set,remove}` on `{"kind": "document"}`), ordered Pins list with click-to-select + `↑`/`↓` (`sym.pin.reorder`) + delete, `Netlist Blocks` (`doc.netlist_block.{set,remove}`), and generic `props`. |
| **Selected Pin** (`sel.pins.len() == 1`) | Pin `name`, `dir` (`in`/`out`/`inout`), `pos`, `size`, reorder `↑`/`↓` (`sym.pin.update` / `sym.pin.reorder`), and pin `props`. |
| **Selected Graphic** (`line`/`rect`/`arc`/`polygon`/`text`) | `LayerRole` picker + typed endpoints/center/radius/start/sweep/text/scale/rotation (`gfx.*.update`), plus graphic `props`. |

Meanwhile, [`browser.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/library/browser.rs) lists both clickable **Pins** and clickable **Shapes** in Symbol mode so overlapped primitives are easy to pick cleanly.

---

## 4. Make Symbol, `Edit Symbol` & Live Cross-Tab Sync

[`tabs.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/tabs.rs) connects three multi-tab workflows around a single `edited_symbols: BTreeMap<String, Symbol>` cache on [`FerroSchemUi`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/mod.rs):

1. **`make_symbol_from_active_schematic(pin_layout)`** — Executes `sym.generate_from_schematic` (`"classic"` or `"power_tb"`, `preserve_existing_props: true`, `register: true`), opens the returned `symbol_name` and serialized text in a new editable Symbol tab, switches to the `Edit` ribbon, and broadcasts the symbol to open tabs.
2. **`open_selected_instance_symbol()` / `open_symbol_for_editing(symbol_ref)`** — Focuses an already-open Symbol tab if `document_name` (or its basename) matches; otherwise resolves the symbol from `edited_symbols`, `SessionResolver`, or `embedded_symbol` fallback and serializes it into a new tab via a temporary `Session` + `doc.export` (keeping `L4 ui-egui` decoupled from `ferroschem-format`).
3. **`sync_active_symbol_to_other_tabs()`** — Called automatically from `sync_from_revision()` whenever an active Symbol tab changes. It stores the updated `Symbol` under both its normalized reference and basename in `edited_symbols`, injects it into `Session.library` across every `TabSlot::Inactive` tab, and clears `tab.cached_revision = None` so switching back to a parent schematic immediately re-renders the updated symbol graphics and pin labels.
