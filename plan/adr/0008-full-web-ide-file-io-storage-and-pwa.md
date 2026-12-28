# ADR 0008: Full Web IDE — Browser File I/O, IndexedDB Storage, and PWA Packaging (M7)

Status: Accepted
Date: 2026-11-29

## Context

`L0`–`L4` crates (`core`, `format`, `netlist`, `render`, `engine`, `mcp`, `assistant`, `ui-egui`)
have been kept `wasm32`-clean since M2, so `apps/ferroschem-web` already runs the full interactive
schematic editor, multi-document tabs, undo/redo history, connectivity/SPICE preview, and BYOA
assistant in the browser.

Milestone M7 promotes `apps/ferroschem-web` from an early preview runner into a complete,
installable **Full Web IDE** with:

1. Real browser file open, save, save-as, multi-file companion symbol loading, and SPICE export.
2. Offline persistence of workspaces, saved designs, companion symbols, and UI preferences across
   browser reloads — while keeping assistant API keys strictly ephemeral in tab RAM (ADR 0007).
3. Offline-capable PWA packaging (`manifest.webmanifest`, icons, Service Worker) and a reproducible
   `cargo xtask web` build command.
4. Full Tier 3 live browser verification via `window.ferroschem`.

## Decisions

### 1. Progressive-Enhancement Browser File I/O (`apps/ferroschem-web/src/file_io.rs`, Phase 1)
- **Host-testable channel architecture:** Mirroring `WebAssistantHost` (ADR 0007), `WebFileIoHost`
  owns a bounded `WebFileChannel` (`Arc<Mutex<...>>` + `egui::Context::request_repaint()`), a
  session-scoped `symbol_cache: BTreeMap<String, String>`, and a `tab_handles: BTreeMap<u64, u64>`
  table mapping `WorkspaceTab` IDs to opaque browser file handles. An injected test dispatcher lets
  native `cargo test` verify every open/save/export/drop/error/cancel path without a browser.
- **File System Access API with automatic universal fallback:**
  - On `wasm32`, a small `#[wasm_bindgen(inline_js = "...")]` ES shim avoids unstable `web-sys`
    flags (`web_sys_unstable_apis`) while feature-detecting `window.showOpenFilePicker` and
    `window.showSaveFilePicker`.
  - When available (browsers with the File System Access API), `Open` and `Save As` retain the
    `FileSystemFileHandle` in a JS `Map` referenced by `handle_id`, so subsequent `Save`
    (`Ctrl/Cmd+S`) writes directly back to the chosen file without re-prompting.
  - When unavailable (other browsers, or restricted origins), `Open` falls back to
    `<input type="file" multiple accept=".fsch,.fsym,.sch,.sym">` and `Export` falls back to
    `Blob` + `<a download>`. `Save` did too, until section 5.
  - `AbortError` cancellations resolve silently without surfacing an error toast.
- **Pre-exported Save-As & dual SPICE export:**
  - Because `SaveFileAsDialog` does not know the user's chosen extension (`.fsch` vs `.sch`) until
    the async picker resolves, the host exports both `"native"` and `"xschem"` texts up front so
    the JS shim writes the matching format immediately when the picker resolves.
  - `ExportSpiceDialog` both opens the live SPICE preview card in `ui-egui` and triggers a `.cir`
    save/download.
- **Multi-file open & drag-and-drop companion symbols:**
  - Enforces `MAX_WEB_FILE_BYTES = 16 MiB` and `MAX_OPEN_BATCH_FILES = 64` with strict UTF-8
    validation before mutating any tab.
  - When a batch includes schematics (`.sch`/`.fsch`) and companion symbols (`.sym`/`.fsym`),
    schematics open in new tabs and companion symbols are cached and registered into each opened
    schematic's session.
  - Dropping `.sym`/`.fsym` files onto an open schematic registers them directly into the active
    schematic's symbol library and refreshes rendering/connectivity.
- **Keyboard shortcut interception:** `index.html` calls `event.preventDefault()` on
  `Ctrl/Cmd+S` and `Ctrl/Cmd+O` so browser dialogs do not hijack editor shortcuts. Section 6 replaces it.

### 2. Offline Workspace Persistence via `IndexedDB` & Clickable Recents (Phase 2)
- `apps/ferroschem-web/src/storage.rs` places persistence behind a host-testable
  `WebStorageBackend` trait (in-memory fake for native tests; `web-sys` `IndexedDB` on `wasm32`,
  zero heavy storage crates).
- Stores versioned JSON records for open/saved designs, cached companion symbols, recent document
  metadata, and UI preferences (`theme`, `palette`, `show_grid`, `show_pins`,
  `navigation_preset`, `show_ai_features`) with debounced auto-save and corrupt-record recovery.
- **Secret Boundary (ADR 0007):** Assistant API keys are **never** written to `IndexedDB`,
  `localStorage`, or exported documents; they stay in ephemeral tab RAM only.
- `L4 crates/ui-egui` upgrades the Start/Home page `Recent` list to clickable items backed by a
  platform-agnostic `PlatformRequest::OpenRecent { id }` intent (usable by both Desktop and Web).

### 3. PWA Manifest, Service Worker & `cargo xtask web` (Phase 3)
- `apps/ferroschem-web` ships `manifest.webmanifest`, original FerroSchem SVG/PNG app icons, and a
  cache-versioned `sw.js` Service Worker that precaches the app shell and WASM bundle for offline
  reload while explicitly bypassing cross-origin BYOA assistant HTTP requests.
- `beforeunload` prompts when any workspace tab has unsaved edits (`dirty`).
- `cargo xtask web` builds `ferroschem-web` for `wasm32-unknown-unknown`, runs `wasm-bindgen`,
  and stages all static PWA assets into `apps/ferroschem-web/dist/` reproducibly.

### 4. Web IDE Polish & Tier 3 Browser Verification (Phase 4)
- Updates remaining early-viewer copy to reflect the full Web IDE.
- Extends `window.ferroschem` with storage/export verification hooks and validates the full
  edit → save/download → reload-from-IndexedDB → offline Service Worker → SPICE export loop in a
  live browser.

### 5. Save where a page can write no file (2026-12-28)
- Two of the big browsers have no `showSaveFilePicker`. `Save` downloaded a copy there: the browser asked for
  permission, every save left one more file, and nothing brought the tab back to one of them.
- There **Save keeps the design in the browser's storage** (`src/persist/designs.rs`): one record
  `design:<name>` with the top sheet and every subcircuit sheet and symbol of the design's own. The tab reads as
  saved once the write is confirmed. A failed write leaves it unsaved, with the reason and the way out.
  Auto-save never touches these records, so closing a tab without saving gives up what was not saved.
- A design of another tab or an earlier visit is replaced only after a question. `Recent` marks these designs,
  opens them, and deletes one after a question.
- **Download a Copy** in the File menu and the command palette hands out a file, or a zip when the design has
  sheets of its own. The first save says that the browser can clear its storage. Browsers that let a page write
  files keep writing the opened file, and have Download a Copy too.
- Layouts, Verilog and VHDL sources and other text still download on Save, and say so. Unsaved ones survive a reload.

### 6. Which shortcuts the page keeps from the browser (2026-12-28)
- The listener of section 1 never heard a key: `eframe` stops key events at the canvas, and keeps only O, P and S
  from the browser itself. So `Cmd+Z` could also reopen a closed browser tab. The page now listens in the capture
  phase, while the canvas or the app's text field has the focus, and asks `app_takes_key` in
  `crates/ui-egui/src/app/host_keys.rs`. A test reads the shortcuts out of the code, so a new one cannot be left out.
- The browser keeps copy, cut and paste, since only it can hand over the clipboard, zooming its page, reloading with F5 and
  its developer tools.
- Some browsers leave a full screen window on `Esc`. The page keeps the key while it would end or close something in the app, by
  the same rule that the app ends it with (`escape_has_work` in `app/escape.rs`), and leaves it to the browser otherwise, so nobody
  is caught in full screen. A key held down keeps going where its first press went. The page never asks for full screen itself:
  there the browser takes `Esc` first, and a page could only hold it with keyboard lock.
- `Cmd+N` and `Cmd+W` (`Ctrl` on Windows and Linux) never reach a page, nor does `Cmd+H` on a Mac. Menus and tooltips show what works
  instead: `Ctrl` in place of `Cmd` on a Mac, and nothing elsewhere, where the File menu has both. Run is `Ctrl/Cmd+Enter`, on the
  desktop beside F5.

## Consequences

- `L0`–`L4` remain strictly platform-agnostic and `wasm32`-clean; all browser DOM/IndexedDB/PWA
  details stay contained inside `apps/ferroschem-web`.
- Native `cargo test --workspace` covers file routing, symbol registration, size/UTF-8 safety, and
  storage state machines without requiring a headless browser, while Tier 3 browser checks verify
  real DOM, IndexedDB, and Service Worker behavior.

## M7 Teaching Phase Breakdown
- **Phase 1:** ADR 0008 + `apps/ferroschem-web/src/file_io.rs` (progressive File System Access API + `<input>`/`<a download>` fallback, multi-file symbol loading, SPICE download, `Ctrl/Cmd+S`/`O` interception).
- **Phase 2:** `apps/ferroschem-web/src/storage.rs` (`IndexedDB` offline persistence, debounced auto-save, preferences) + clickable `Recent` items in `crates/ui-egui`.
- **Phase 3:** `manifest.webmanifest`, FerroSchem icons, `sw.js` Service Worker, `beforeunload` dirty guard, and `cargo xtask web`.
- **Phase 4:** Web IDE polish, `window.ferroschem` storage/export hooks, and Tier 3 live browser verification.
