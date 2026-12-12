# 20. UI Selection, Live History, Unified Stroke Icons, and Command Palette

In M4 Phase 3, [`crates/ui-egui`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/lib.rs) drops its temporary read-only `Selection` and `HistorySnapshot` duplicates and wires directly into `L2 ferroschem-engine` (`SelectionSet`, `History`, `cmd.list`, and `Session::revision()`).

---

## 1. EDA & UI Mental Model

1. **Single Source of Truth (`Session::revision()`):**
   Previously, `FerroSchemUi` kept its own `HistorySnapshot` vector and manually called `refresh_connectivity()` in two places. Now every engine edit, undo/redo, history scrub, or hierarchy jump increments `Session::revision()`. At the start of every frame (`FerroSchemUi::sync_from_revision`), `ui-egui` compares `self.cached_revision != Some(self.session.revision())` and automatically re-queries `net.list`, `net.inspect`, and any open `SPICE Netlist` preview.
2. **Directional CAD Marquee Box Selection:**
   Dragging **left → right** draws a solid blue box (`crossing: false`, enclosed-only selection); dragging **right → left** draws a dashed green box (`crossing: true`, touching selection). Both call `Session::execute("sel.box", ...)` so the UI, CLI, and MCP share identical selection geometry.
3. **Consistent 16×16 (`1.5px`) Vector Icon System:**
   [`crates/ui-egui/src/style/icons.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/style/icons.rs) renders both ISC-licensed Lucide UI glyphs (`Home`, `Undo`, `Redo`, `Search`, `Eye`, `Trash`, etc.) and custom FerroSchem EDA glyphs (`Select`, `Wire`, `Place`, `RotateCw`, `FlipH`, `FlipV`, `Pin`, `Net`, `Spice`, `Descend`, `Ascend`) through `egui::Painter` on a shared `16×16` grid—zero external font/image assets and crisp at any DPI or theme.

---

## 2. Rust Patterns in This Slice

### A. Focus-Preserving Draft Buffers in `Inspector`
In immediate-mode `egui`, editing a schematic property (`R1`'s `value`) cannot mutate `Session` on every keystroke—that would push an undo snapshot per character! Instead, [`crates/ui-egui/src/inspector/mod.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/inspector/mod.rs) binds each `TextEdit` to a `BTreeMap<String, String>` draft keyed by `(revision, selection)` (`sync_inspector_drafts`), and commits **one** `sch.prop.set` command only when `resp.lost_focus()` fires *and* the draft differs from the stored value. Because `TextEdit` never auto-focuses on canvas clicks, single-key shortcuts (`R`, `X`, `Y`, `S`, `F`, `G`) keep working seamlessly.

### B. Borrow-Splitting Around `ui_state`
When `inspector.rs` displays properties for a selected instance or wire, mutating `ui_state` inside the same match arm that borrows `&ui_state.session.document` would fail Rust's borrow checker. Cloning the small `(key, value)` pairs and deferred action (`commit_prop` / `remove_prop`) out of the read borrow keeps the code clean, panic-free, and easy to read.

### C. Self-Updating `Search commands [S]` Palette
[`crates/ui-egui/src/shell/command_palette.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell/command_palette.rs) deserializes `Session::execute("cmd.list", &Value::Null)` via `serde::Deserialize` into `PaletteEntry { id, label, category, enabled }`, so every new command added in `L2` automatically appears in the UI with live enablement.
