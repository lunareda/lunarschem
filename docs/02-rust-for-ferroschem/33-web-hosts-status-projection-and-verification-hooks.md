# 33. Host Bundles (`WebHosts`), Status Projection, and `window.ferroschem` Hooks

In **M7 Phases 1–3**, `apps/ferroschem-web` accumulated three distinct async host controllers:
`WebAssistantHost`, `WebFileIoHost`, and `WebStorageHost`. Keeping them as separate parameters
caused wrapper proliferation (`handle_web_platform_requests_with_host`, `_with_hosts`,
`_with_all_hosts`), while the UI had no subtle indicator for `IndexedDB` auto-save or offline state
and `index.html` showed a blank screen while the WebAssembly bundle initialized.

In **M7 Phase 4**, we clean up those seams without breaking layer boundaries (`L0`–`L4`).

---

## 1. Bundle Collaborators in `WebHosts` Instead of Layering Test Wrappers

When an application module gains a second or third host dependency, adding compatibility shims
(`foo_with_a`, `foo_with_a_b`, `foo_with_all`) just to avoid updating older unit tests creates
dead API surface and hides real coupling.

Instead, `apps/ferroschem-web/src/commands/bridge.rs` groups all three web hosts into one struct:

```rust
#[derive(Default)]
pub struct WebHosts {
    pub assistant: WebAssistantHost,
    pub file: WebFileIoHost,
    pub storage: WebStorageHost,
}
```

Now there is exactly **one** platform-request dispatcher:

```rust
pub fn handle_web_platform_requests(ui: &mut FerroSchemUi, hosts: &mut WebHosts)
```

Every test in `assistant_web.rs`, `file_io.rs`, `storage.rs`, and `tests/bridge.rs` constructs a
`WebHosts` using struct update syntax (`WebHosts { file: custom_host, ..WebHosts::new() }`) and
calls `handle_web_platform_requests(&mut ui, &mut hosts)` directly.

---

## 2. Platform-Agnostic Status Projection (`PersistenceStatus`)

`L4 crates/ui-egui` stays strictly platform-agnostic: it must not import `web-sys` or know about
`IndexedDB` or `navigator.onLine`. Yet the user benefits from seeing whether browser edits are
`Saving...`, `Saved locally`, or running `Offline · Saved`.

We bridge that cleanly using **data projection**:

1. `crates/ui-egui/src/app/types.rs` defines a pure-data `PersistenceStatus` enum (`Loading`,
   `SavedLocal { offline }`, `Saving { offline }`, `Error { message, offline }`) with
   `short_label()`, `status_slug()`, and `detail_tooltip()`.
2. `FerroSchemUi` holds `pub persistence_status: Option<PersistenceStatus>`, defaulting to `None`.
   - On **Desktop**, `persistence_status` stays `None`, so desktop chrome renders nothing extra.
   - On **Web**, `apps/ferroschem-web/src/pwa.rs` computes `derive_persistence_status(&hosts.storage, is_browser_online())`
     each frame and updates `ui.persistence_status`.
3. `OnlineStatusGuard` attaches RAII `Drop`-cleaned `"online"` and `"offline"` window listeners on
   `wasm32` that call `ctx.request_repaint()`, so toggling browser offline mode flips the Top App
   Bar and Home sidebar badge immediately without waiting for mouse movement.

---

## 3. Bounded `window.ferroschem` Verification Hooks & Loading Splash

To support deterministic Tier 3 QA across the full Web IDE lifecycle:

- `WebStatusSnapshot` exposes `storage_bootstrap_complete`, `storage_pending_save`,
  `storage_recovered_corrupt`, `storage_error`, `persistence_status`, `cached_symbol_count`,
  `recent_count`, `before_unload_warn`, and `online`.
- `apply_bridge_command` adds `storage_flush`, `open_recent`, `export_spice`, `save_file`,
  `save_file_as`, and `ingest_files` (enforcing `MAX_OPEN_BATCH_FILES` and `MAX_WEB_FILE_BYTES`
  before constructing `WebPickedFile` batches). `import_waveforms { name, bytes_base64, append }`
  carries a binary waveform file (`.raw`, VCD or FST), which `ingest_files` cannot, to the active
  tab through the same `WebFileEvent::RawImported` the open dialog sends.
- `apps/ferroschem-web/index.html` shows a lightweight `#ferroschem_splash` indicator while
  `init()` and `start_ferroschem()` execute, removing it cleanly from the DOM on success or
  surfacing a clear WebGL2/WASM error message (and `window.ferroschemError`) on failure.
