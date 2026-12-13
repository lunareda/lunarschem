# 31. `IndexedDB` Offline Storage, Leak-Free WASM Closures, and Debounced Auto-Save

In **M7 Phase 1** (Chapter 30), we gave `apps/ferroschem-web` real browser file open/save/export
without blocking the `egui` render loop. But refreshing a browser tab still wiped the user's open
tabs, companion `.sym` files, `Recent` history, and UI preferences.

In **M7 Phase 2**, we add offline browser persistence using `IndexedDB` — **without** adding heavy
storage crates, **without** blocking `eframe::App::update`, and **without** ever persisting
assistant API keys (ADR 0007 / ADR 0008).

---

## 1. Splitting Schema, Controller, and `wasm32` `IndexedDB`

Just like `file_io.rs` / `file_io_wasm.rs`, persistence in `apps/ferroschem-web` is split along
clean responsibility boundaries:

- `src/storage_schema.rs`: Versioned JSON records (`PersistedPreferences`, `PersistedWorkspace`,
  `PersistedSymbols`, `PersistedSavedDoc`), `WebStorageEvent`, `WebStorageChannel`, the
  `WebStorageBackend` trait, and `MemoryStorageBackend` for native unit tests.
- `src/storage.rs`: `WebStorageHost`, which owns startup restore, simulated-clock debounced
  auto-save, corrupt-record recovery, bounded LRU eviction (`MAX_SAVED_DOCS = 32`), and clickable
  `Recent` loading.
- `src/storage_wasm.rs`: Pure-Rust `web-sys` `IndexedDB` implementation (`IndexedDbBackend`,
  database `"ferroschem_ide"` v1, object store `"kv"`), compiled only on `target_arch = "wasm32"`.

Because `WebStorageHost` talks strictly through `Box<dyn WebStorageBackend>`, regular `cargo test`
verifies multi-tab reload round-trips, debouncing, corrupt JSON recovery, and secret exclusion
deterministically in milliseconds.

---

## 2. Leak-Free Pure-Rust `web-sys` `IndexedDB` Promises

Browser `IndexedDB` methods (`open`, `get`, `put`, `delete`) are callback-based `IDBRequest` objects
rather than native `Promise`s. A naive `wasm-bindgen` wrapper often calls `Closure::forget()`, which
permanently leaks WASM memory on every transaction.

Instead, `apps/ferroschem-web/src/persist/storage_wasm.rs` scopes `Closure::once` handlers inside an `async`
function around `JsFuture::from(promise).await`:

```rust
req.set_onsuccess(Some(on_success.as_ref().unchecked_ref()));
req.set_onerror(Some(on_error.as_ref().unchecked_ref()));

let result = JsFuture::from(promise).await;
req.set_onsuccess(None);
req.set_onerror(None);
drop(on_success);
drop(on_error);
```

Because Rust owns both closures as stack variables across `.await`, clearing the DOM listeners and
dropping them right after the `Promise` settles guarantees **zero leaked closures** and **zero
`unsafe` code**.

---

## 3. Simulated-Clock Debounced Auto-Save & `request_repaint_after`

Writing every open schematic tab to `IndexedDB` on every pointer-drag frame would waste I/O. On the
other hand, using `std::thread::sleep` or real wall-clock timers makes tests slow and flaky.

`WebStorageHost::tick` instead takes an explicit `now_secs: f64` timestamp (`ctx.input(|i| i.time)`
in `eframe`, or synthetic timestamps `1.0`, `1.5`, `2.30` in unit tests):

1. It builds an exact `WorkspaceChangeKey` (preferences, per-tab `(id, revision, title, source_path,
   dirty)`, active tab index, recent list, and `file_host.symbol_cache_version()`).
2. Whenever `current != last_observed_key`, it resets `pending_save_since = Some(now_secs)`.
3. Once `now_secs - since >= AUTO_SAVE_DEBOUNCE_SECS` (`0.75` s), `flush_now` writes only the
   records that actually changed (`prefs_v1`, `symbols_v1`, `workspace_v1`, and `doc:<id>`).
4. While a save is still waiting, `tick` returns `Some(remaining_secs)` and `WebApp::update` calls
   `ctx.request_repaint_after(Duration::from_secs_f64(wait_secs))` — guaranteeing the auto-save
   fires even if the user stops moving the mouse after their last edit.

---

## 4. Startup Race Safety, Dirty Restoration, and Corrupt-Record Recovery

Three real-world browser edge cases are handled explicitly:

- **Startup race safety:** `FerroSchemUi::new()` renders immediately while `IndexedDB` opens
  asynchronously. When `BootstrapLoaded` arrives, `WebStorageHost` only replaces the initial
  default tab if the user hasn't already opened a tab or edited the schematic (`tab_count == 1 &&
  !is_active_dirty() && revision == initial_revision`).
- **Preserving dirty `*` across reload:** In `crates/ui-egui/src/app/tabs.rs`,
  `replace_workspace_tabs` sets `saved_entry = None` for restored dirty tabs (since a fresh
  `doc.load` starts at history cursor `0`). That keeps the dirty `*` indicator accurate until the
  user explicitly saves.
- **Corrupt-record recovery:** Every stored record carries `schema_version: 1` and is checked
  against `MAX_STORAGE_RECORD_BYTES`. Malformed JSON, unknown schema versions, or unparseable
  schematics never panic: corrupt keys are deleted via `backend.delete_key(...)`, invalid tabs are
  skipped while preserving valid sibling tabs, and unknown preference slugs fall back to defaults.

---

## 5. Clickable `Recent` Items via `PlatformRequest::OpenRecent`

In `crates/ui-egui`, `recent_docs` was upgraded from static `Vec<String>` bullet labels to
`Vec<RecentDocEntry>` (`{ id, name }`) rendered as clickable buttons on the Home → Start page.
Clicking an entry pushes `PlatformRequest::OpenRecent { id }`:

- **Desktop (`apps/ferroschem-desktop`):** Opens the saved path directly from disk (autoloading
  sibling `.sym` files) or falls back to a matching built-in curated sample.
- **Web (`apps/ferroschem-web`):** Switches immediately if the document is already open in a tab;
  otherwise loads `doc:<id>` from `IndexedDB` (hydrating built-in + cached companion symbols) or
  falls back to a matching built-in curated sample.

---

## 6. Secret Boundary Enforcement (ADR 0007)

`PersistedPreferences` only captures non-sensitive UI state (`theme`, `palette`, `show_grid`,
`show_pins`, `navigation_preset`, `scroll_zooms`, `show_ai_features`). Assistant API keys remain
strictly in `WebAssistantHost`'s ephemeral `MemorySecretStore`, verified by
`storage_never_persists_assistant_api_keys` in `apps/ferroschem-web/src/persist/storage.rs`.
