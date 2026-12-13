# 30. WASM Browser File I/O, Progressive Enhancement, and Async Event Channels

In **M5**, we isolated file dialogs behind `PlatformRequest` (`OpenFileDialog`, `SaveFile`,
`SaveFileAsDialog`, `ExportSpiceDialog`) so `crates/ui-egui` never touches the OS filesystem. On
desktop (`apps/ferroschem-desktop`), fulfilling those requests is synchronous (`rfd::FileDialog` +
`std::fs`).

In the browser (`apps/ferroschem-web`), file APIs are **asynchronous**, **sandboxed**, and
**browser-dependent**:
- You cannot block the `eframe::App::update` loop waiting for a user to pick a file — blocking the
  main JS thread freezes the tab.
- Chromium-based browsers support the **File System Access API** (`showOpenFilePicker` /
  `showSaveFilePicker`), which lets `Ctrl/Cmd+S` save back into the exact local file in place.
- Firefox and Safari do not expose File System Access handles, so we must fall back cleanly to
  `<input type="file" multiple>` and `Blob` + `<a download>`.

This chapter walks through how **M7 Phase 1** solves all of that cleanly in
`apps/ferroschem-web/src/files/file_io.rs` and `apps/ferroschem-web/src/files/file_io_wasm.rs` (ADR 0008).

---

## 1. The Same Channel Pattern Used for Async HTTP

Just like `WebAssistantHost` bridges browser `fetch` replies back into `egui` without blocking a
frame (Chapter 29), `WebFileIoHost` uses a bounded `WebFileChannel`:

```rust
pub struct WebFileChannel {
    inner: Arc<Mutex<FileChannelInner>>,
}
```

When the user clicks **File → Open** or presses `Ctrl/Cmd+S`:
1. `ui-egui` pushes a `PlatformRequest` onto its outbox (zero browser imports).
2. `handle_web_platform_requests_with_hosts` drains the outbox and calls
   `file_host.dispatch_open_dialog()` / `dispatch_save_file(...)` / `dispatch_save_as(...)`.
3. On `wasm32`, `file_io_wasm::dispatch` launches a `wasm_bindgen_futures::spawn_local` task that
   awaits the browser Promise and pushes a `WebFileEvent` into `WebFileChannel` — calling
   `egui::Context::request_repaint()` so the UI wakes up immediately.
4. On the next frame, `WebApp::update` calls `self.file_host.pump_events(&mut self.ui)` to apply
   the result safely on the UI thread.

Because `WebFileIoHost::with_dispatcher(...)` lets us inject a synchronous test closure on native
targets, every open/save/export/drop/cancel/error transition is tested with regular `cargo test`
without needing a headless browser.

---

## 2. Progressive Enhancement with `#[wasm_bindgen(inline_js = "...")]`

In `web-sys`, `FileSystemFileHandle` and `showOpenFilePicker` sit behind unstable feature gates
(`RUSTFLAGS=--cfg=web_sys_unstable_apis`), which would break normal `cargo build` commands for
contributors.

Instead, `apps/ferroschem-web/src/files/file_io_wasm.rs` uses a small, self-contained ES module via
`#[wasm_bindgen(inline_js = "...")]`:

- **Opaque `u32` Handle IDs:** JS `FileSystemFileHandle` objects are not Rust `Send` values. The
  JS shim stores them in a private `Map<number, FileSystemFileHandle>` and hands Rust an opaque
  `handle_id: u32`. Rust stores `tab_handles: BTreeMap<u64, u32>` mapping each `WorkspaceTab` ID
  to its handle — and calls `prune_closed_tabs(&ui)` so closed tabs release their JS handles.
- **Automatic Fallback:** If `window.showOpenFilePicker` / `showSaveFilePicker` is missing (or
  throws `SecurityError` inside an iframe/non-secure origin), the shim transparently falls back to
  `<input type="file" multiple accept=".fsch,.fsym,.sch,.sym">` and `Blob` + `<a download>`.
- **Silent Cancellation:** `AbortError` resolves to `{ cancelled: true }` → `WebFileEvent::Cancelled`
  so cancelling a file dialog never pops up a red error toast.

---

## 3. Why `Save As` Pre-Exports Both Formats

On desktop, `rfd::FileDialog::save_file()` blocks until the user chooses a path (e.g., `amp.sch`
or `amp.fsch`), and then desktop calls `ui.export_tab_text(tab_id, infer_export_format(&path))`.

In the browser, `window.showSaveFilePicker` must start right away during the user's click/key
gesture, before we know whether the user will type `.fsch` or `.sch`. So `dispatch_save_as`
exports **both** `"native"` and `"xschem"` texts up front (sub-millisecond in memory) and passes
both strings into the JS shim:

```rust
self.dispatch_action(WebFileAction::SaveAsDialog {
    tab_id,
    suggested_name,
    is_symbol,
    native_text,
    xschem_text,
});
```

When the picker resolves, the shim inspects `handle.name` (`.sch`/`.sym` vs `.fsch`/`.fsym`),
writes the matching format, records the handle ID, and reports `WebFileEvent::Saved { tab_id,
saved_name, handle_id }`. On the next frame, `ui.mark_tab_saved(...)` updates the tab title and
clears the dirty `*` marker.

---

## 4. Multi-File Companion Symbols & Hostile-Input Safety

Real xschem designs often live across a `.sch` schematic plus one or more local `.sym` symbols.
Because browsers do not allow arbitrary directory scanning after opening a single file,
`WebFileIoHost` supports **multi-file open and multi-file drag-and-drop**:

1. **Validate before mutating:** Every incoming file is checked against `MAX_OPEN_BATCH_FILES` (64),
   `MAX_WEB_FILE_BYTES` (16 MiB — checked *before* `file.arrayBuffer()` in JS as well as in Rust),
   and strict UTF-8 decoding. If any file in the batch is invalid, existing tabs remain untouched.
2. **Cache & register symbols:** Companion `.sym`/`.fsym` files are cached in
   `symbol_cache: BTreeMap<String, String>` (capped at 256) and registered into every newly opened
   schematic tab's `Session` via `ui.register_symbol_text(...)`.
3. **Smart standalone `.sym` behavior:**
   - Dropping a `.sym`/`.fsym` onto an open schematic registers it directly into the active
     schematic's library and refreshes rendering/connectivity.
   - Explicitly opening a single `.sym`/`.fsym` via `File → Open` opens it in its own symbol tab
     (matching desktop) *and* caches it so later schematics can reference it.

Finally, `apps/ferroschem-web/index.html` attaches a `keydown` listener that calls
`event.preventDefault()` on `Ctrl/Cmd+S` and `Ctrl/Cmd+O` so the browser does not hijack editor
shortcuts with its native Save Webpage / Open File modals.
