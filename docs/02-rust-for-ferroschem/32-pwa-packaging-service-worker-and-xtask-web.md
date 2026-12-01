# 32. PWA Packaging, Service Worker Cache-Busting, `beforeunload` Guards & `cargo xtask web`

In **M7 Phases 1–2**, `apps/ferroschem-web` gained real browser file open/save/export and `IndexedDB`
offline workspace persistence. Still, the web app could not be installed as a standalone desktop/mobile
Progressive Web App (PWA), failed to boot if the user refreshed while offline, had no tab-close guard
for unsaved work, and required manual shell commands to rebuild `dist/`.

In **M7 Phase 3**, we close all four gaps cleanly without introducing Node.js, npm, or external image
pipelines.

---

## 1. Installable PWA Manifest & Portable Relative Paths

A browser treats a site as an installable PWA when it serves:

1. A valid `manifest.webmanifest` linked from `index.html` (`<link rel="manifest" href="./manifest.webmanifest" />`).
2. High-resolution icons (`192×192`, `512×512`, and a `maskable` icon for adaptive OS masks).
3. An active Service Worker controlling the app scope (`./sw.js`).

Notice that `apps/ferroschem-web/manifest.webmanifest` uses strictly relative `./` URLs (`"id": "./"`,
`"start_url": "./"`, `"scope": "./"`, `"./icons/..."`). Why? Because FerroSchem may be hosted both at a
root subdomain (`https://schem.ferroeda.org/`) and under a repository subpath (such as GitHub Pages).
Relative `./` paths resolve cleanly in both layouts.

For maskable launcher icons (`icon-maskable-512.png` and `apple-touch-icon-180.png`), operating systems
crop icons to circles, squircles, or rounded rectangles. Keeping the emblem inside an **80% safe zone**
(`inner_scale = 0.80`) on a full-bleed `#161a22` Ferro Dark canvas guarantees the schematic wire pads
never get clipped.

---

## 2. Service Worker Caching Without Stale Builds or Broken AI Calls

A Service Worker (`apps/ferroschem-web/sw.js`) sits as a programmable proxy between the browser and the
network. Two classic bugs bite WASM PWAs if caching is written carelessly:

1. **Stale WASM/HTML after a new deploy:** If `CACHE_NAME` is static or `caches.match(req)` searches all
   old caches globally, browsers keep loading yesterday's `.wasm` binary.
2. **Breaking cross-origin API calls:** If the Service Worker intercepts `POST` requests or third-party
   BYOA assistant endpoints (`https://api.openai.com/...`, `https://api.anthropic.com/...`), chat turns
   can fail or stall.

Our `sw.js` solves both cleanly:

- **Strict bypass first:** Any request that is not `GET`, not `http:`/`https:`, or not `url.origin ===
  self.location.origin` returns immediately before `event.respondWith(...)` is ever called.
- **Network-first for HTML navigation:** Requests for `./` or `index.html` try the network first (so
  deploys show up right away) and fall back to the versioned cache when offline.
- **Cache-first scoped to `caches.open(CACHE_NAME)` for WASM/JS/icons:** Opening the single versioned
  cache object prevents older cache buckets from shadowing a newly stamped build, while `activate`
  deletes every older `ferroschem-web-*` bucket and `clients.claim()` takes control immediately.

---

## 3. RAII `beforeunload` Dirty Guard (`Arc<AtomicBool>` + `Drop`)

Even with `1.5 s` debounced `IndexedDB` auto-save, closing a tab can still lose work in two situations:

- A tab has edits not yet saved back to a `.fsch`/`.sch` file (`tab.dirty == true`), including a
  background tab!
- Preferences or edits were just made and `WebStorageHost::has_pending_save()` is waiting for the
  debounce timer to flush.

In `apps/ferroschem-web/src/pwa.rs`, pure functions `has_any_dirty_tab` and
`should_warn_before_unload` live outside `#[cfg(target_arch = "wasm32")]` so `cargo test` exercises
every edge case natively. On `wasm32`, `BeforeUnloadGuard` shares an `Arc<AtomicBool>` with a
`web_sys::BeforeUnloadEvent` listener:

- Every frame in `WebApp::update` calls `self.before_unload.sync(should_warn_before_unload(...))`.
- The listener never locks `FerroSchemUi` or `Mutex` inside the synchronous browser unload callback —
  it simply does an `AtomicBool::load(Ordering::Relaxed)`.
- `WasmBeforeUnloadListener::drop` calls `window.remove_event_listener_with_callback(...)` before
  dropping the `Closure`, avoiding leaked closures.

---

## 4. Pure-Rust Icon Generation & Content-Hashed `cargo xtask web`

Because `tiny-skia` (with PNG encoding) is already in the workspace `Cargo.lock`, `xtask` generates all
four deterministic PWA PNGs directly in Rust (`xtask/src/icons.rs`) with zero external CLI tools such as
ImageMagick or `resvg`.

`xtask/src/web.rs` implements `cargo xtask web [--release] [--stage-only] [--out-dir <path>]`:

1. Unless `--stage-only` is passed, it compiles `ferroschem-web` for `wasm32-unknown-unknown`, runs
   `wasm-bindgen`, and runs `wasm-opt -Os` when `--release` is set and `wasm-opt` is available on `PATH`.
2. It copies `index.html` and `manifest.webmanifest`, stages `icon.svg` and the four generated PNGs into
   `<out_dir>/icons/`, and computes a deterministic 64-bit FNV-1a content hash (`16` lowercase hex chars)
   over every staged file except `sw.js` itself.
3. Finally, it replaces `__FERROSCHEM_CACHE_VERSION__` in `sw.js` with that content hash. Any change to
   Rust/WASM, HTML, manifest, or icons automatically rotates `CACHE_NAME` on the next build.
