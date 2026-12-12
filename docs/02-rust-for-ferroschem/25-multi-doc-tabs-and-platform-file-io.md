# 25. Multi-Document Tabs (`WorkspaceTab`) and Platform-Abstracted File I/O

In M5 Phase 4 ([ADR 0006](../../plan/adr/0006-cli-mcp-control-channel-and-platform-io.md)), FerroSchem gains multi-document tabs, a Top App Bar `File` menu (`New`, `Open`, `Save`, `Save As`, `Export SPICE`, `Close Tab`), and native OS file dialogs — **without** letting `rfd` or `std::fs` leak into `L3 ferroschem-ui-egui` or breaking `wasm32`.

---

## 1. Zero-Clone Multi-Doc Tabs: The Active-Slot Zipper (`TabSlot`)

Each open document needs its own independent `Session` (document, symbol library, canonical selection, undo history), `source_path`, `saved_cursor`, `Camera2d`, and connectivity/SPICE caches (`WorkspaceTab` in `crates/ui-egui/src/app/tabs.rs`).

Cloning a `Session` whenever the user clicks a tab would be slow, while threading `ui.active_tab_mut().session` through every single panel adds noisy boilerplate. Instead, `FerroSchemUi` uses an **Active-Slot Zipper**:

```rust
pub(crate) enum TabSlot {
    Active { id: u64 },
    Inactive(Box<WorkspaceTab>),
}
```

- Exactly one slot in `tabs: Vec<TabSlot>` is `TabSlot::Active { id }`. Its live fields (`session`, `camera`, `source_path`, `saved_cursor`, `connectivity`, etc.) sit directly on `FerroSchemUi`.
- Every other slot is `TabSlot::Inactive(Box<WorkspaceTab>)`.
- Switching tabs moves fields in and out in $O(1)$ using `std::mem::replace` — **zero clones, zero `unwrap()`**:

```rust
fn swap_active_tab(&mut self, incoming: WorkspaceTab) -> WorkspaceTab {
    WorkspaceTab {
        id: mem::replace(&mut self.active_tab_id, incoming.id),
        session: mem::replace(&mut self.session, incoming.session),
        source_path: mem::replace(&mut self.source_path, incoming.source_path),
        saved_cursor: mem::replace(&mut self.saved_cursor, incoming.saved_cursor),
        camera: mem::replace(&mut self.camera, incoming.camera),
        // ...
    }
}
```

### Safe Tab Lifecycle Invariants
- **Validate-before-mutate:** `open_document_in_new_tab` parses into a brand-new `Session` first; if parsing fails, existing tabs remain untouched.
- **Always ≥ 1 valid tab:** Closing the last remaining tab resets it cleanly to a fresh `Untitled.fsch` schematic rather than leaving `tabs` empty.
- **Dirty `*` tracking:** Each tab records `saved_cursor: usize`. `is_dirty()` checks `session.history().cursor() != saved_cursor`. Calling `mark_tab_saved(tab_id, path)` after a successful disk write resets `saved_cursor` and clears the `*`.

---

## 2. Platform-Agnostic File I/O: Intent Outbox (`PlatformRequest`)

`crates/ui-egui` must stay 100% `wasm32`-clean (`cargo xtask layers` forbids `rfd` below `apps/`), and Tier 2 headless `egui::Context::run` tests must never block on OS modal dialogs.

Instead of calling file dialogs inside UI callbacks, `FerroSchemUi` queues plain data intents in `crates/ui-egui/src/app/tabs.rs`:

```rust
pub enum PlatformRequest {
    OpenFileDialog,
    SaveFile { tab_id: u64, path: String, format: String, text: String },
    SaveFileAsDialog { tab_id: u64, suggested_name: String, is_symbol: bool },
    ExportSpiceDialog { suggested_name: String, spice: String },
}
```

Notice why `SaveFileAsDialog` carries `tab_id` + `suggested_name` instead of pre-serialized text:
- Inside the native "Save As…" dialog, the user may choose `.sch` (xschem ASCII) or `.fsch` (FerroSchem S-expression).
- Once the host receives the chosen path, it infers the format (`infer_export_format`) and calls `ui.export_tab_text(tab_id, format)` — which runs `Session::execute("doc.export", ...)`, keeping **"everything is a command"** intact.

---

## 3. Host Injection (`FileDialogProvider`) for Dialog-Free Desktop Tests

In `apps/ferroschem-desktop/src/platform_io.rs`, native `rfd` (MIT) sits behind a three-method trait:

```rust
pub(crate) trait FileDialogProvider {
    fn pick_open_file(&self) -> Option<PathBuf>;
    fn pick_save_file(&self, suggested_name: &str, is_symbol: bool) -> Option<PathBuf>;
    fn pick_export_spice(&self, suggested_name: &str) -> Option<PathBuf>;
}
```

- Production `DesktopApp::update` passes `&NativeFileDialogs` (backed by `rfd::FileDialog`) and enforces a 16 MiB `Read::take` ceiling (`read_bounded_utf8`) plus sibling-symbol autoloading when opening files from disk.
- Unit tests pass a `MockDialogs` struct pointing at temporary files, exercising the entire **Open → Autoload Symbols → Edit → Save As (`.fsch`) → Direct Save → Export SPICE (`.cir`)** loop deterministically with zero OS popups.
- Meanwhile, `apps/ferroschem-web` drains `PlatformRequest`s gracefully (`ExportSpiceDialog` opens the live SPICE preview card; disk Open/Save show a non-blocking notice pointing to drag-and-drop until M7 adds browser file/PWA APIs).
