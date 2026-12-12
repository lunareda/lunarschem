# 43. Web Simulation Worker, `MEMFS` Library Models, and `sim-bridge` Local Power Mode

Desktop FerroSchem spawns native `ngspice` via [`DesktopSimHost`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-desktop/src/sim_host.rs). In **M8 Phase 5B**, the Web IDE gets the exact same non-blocking `Run [F5]` → FerroWave loop using three browser-safe backends managed by [`WebSimHost`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/sim_web.rs).

---

## 1. EDA / Browser Architecture: Three Web Backends & Lazy Worker Isolation

1. **In-Browser (`ngspice-wasm` Web Worker):**
   - [`apps/ferroschem-web/sim/ngspice_worker.js`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/sim/ngspice_worker.js) is **only spawned when the user runs a simulation** (`lazy loading`), so initial editor startup stays fast even before `ngspice.wasm` (~4.7 MiB) is instantiated.
   - Each run invokes `createNgspice()` (`MODULARIZE=1`) inside a fresh Worker, writes `/work/deck.cir`, mounts any imported SPICE model files into `MEMFS`, executes `callMain(['-b', '-r', '/work/out.raw', '/work/deck.cir'])`, and transfers `/work/out.raw` (`Uint8Array`) back zero-copy.
   - Pressing **Stop** or hitting `timeout_ms` calls `worker.terminate()` immediately—hard-killing runaway transient runs without freezing the browser tab.
2. **Mounting Imported Web Library Models into `MEMFS`:**
   - [`WebLibraryHost::model_files_snapshot`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/library_web.rs) exports all `.lib`/`.mod`/`.inc` files from imported folder/PDK bundles.
   - Before running `ngspice`, the worker sanitizes every path (rejecting `..` traversal) and mounts it under `/work/<bundle>/<rel>`, `/work/<rel>`, and unambiguous `/work/<basename>` so `.include` directives in schematic `code_shown` blocks resolve cleanly offline.
3. **Local Power Mode (`ferroschem-cli sim-bridge`) & `.raw` Import Only:**
   - Users with local `ngspice` + XSPICE + full gigabyte PDKs can switch to **Local Bridge (`sim-bridge`)** in **Home → Preferences** or **Setup & Log**, test `/health`, and run simulations over loopback `fetch` + `AbortController`.
   - `sw.js` adds `./sim/ngspice_worker.js`, `./sim/ngspice.js`, and `./sim/ngspice.wasm` to `PRECACHE_URLS` inside its non-blocking background install step so offline PWA simulation works right after the first visit.

---

## 2. Rust Patterns: Optional Platform UI & Host-Testable Async Dispatch

- **`Option<WebSimConfig>` Keeps Desktop Clean:** [`FerroSchemUi::web_sim`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/mod.rs) defaults to `None` on Desktop so native users never see browser-only backend pickers, while `apps/ferroschem-web` calls `ui.enable_web_sim()` at startup to surface [`show_web_sim_backend_controls`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/sim/web.rs) in both Home → Preferences and Setup & Log.
- **ADR 0007 Secret Boundary (`bridge_token`):**
  - `WebSimConfig` implements a custom `fmt::Debug` printing `[REDACTED]` for non-empty `bridge_token`s.
  - `PersistedPreferences` saves `sim_backend_mode` and `sim_bridge_url` to `IndexedDB`, **never** `bridge_token`.
  - `WebStatusSnapshot` exports only `sim_bridge_has_token: bool`, never the raw bearer token.
- **Host-Testable `WebSimHost` + `#[cfg(target_arch = "wasm32")]` Bindings:** Separating [`sim_web.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/sim_web.rs) (URL validation, `MEMFS` model snapshotting, cancel tracking, dispatcher hook) from [`sim_web_wasm.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/sim_web_wasm.rs) (`Worker` + `fetch`) lets `cargo test` verify every edge case natively without a browser.
