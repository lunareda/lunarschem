# 13. Cross-Platform `eframe` Runners (`desktop` + `wasm32`) and Tier 3 Live Verification

With `crates/ui-egui` (`L3`) kept free of windowing and GPU dependencies, turning the UI into both a **native macOS/Linux/Windows desktop app** and a **live browser WebAssembly app** takes two thin adapters under `apps/` with zero duplicated rendering, palette, or schematic logic.

---

## 1. Thin Runner Architecture (`apps/ferroschem-desktop` vs. `apps/ferroschem-web`)

Both apps implement `eframe::App::update` and hand control immediately to `FerroSchemUi::ui(ctx)`:

- **Desktop Runner ([`apps/ferroschem-desktop/src/main.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/src/main.rs#L174-L291)):**
  - Parses CLI arguments ([`parse_cli_args`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/src/main.rs#L32-L73)) for an optional input `.sch`/`.sym`/`.fsch`/`.fsym`, repeatable `--lib <dir>` search directories, and `--home`.
  - Loads files and auto-discovers referenced sibling/library symbols ([`load_file_into_ui`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/src/main.rs#L145-L172)) through `Session::execute("doc.referenced_symbols", ...)` and `register_symbol_text(...)`, plus native drag-and-drop.
  - Launches `eframe::run_native("FerroSchem", ...)` and displays any file I/O errors as a dismissible floating toast instead of panicking.
- **Early Read-Only Web Runner ([`apps/ferroschem-web/src/lib.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/lib.rs#L15-L135)):**
  - Uses `[target.'cfg(target_arch = "wasm32")'.dependencies]` in [`Cargo.toml`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/Cargo.toml#L19-L23) so `eframe`, `wasm-bindgen`, `wasm-bindgen-futures`, and `web-sys` only link on `wasm32-unknown-unknown`, keeping native `cargo test --workspace` fast and headless.
  - Exposes `start_ferroschem`, `ferroschem_state_json`, and `ferroschem_dispatch` via `#[wasm_bindgen]`, cleanly passing our workspace `#![forbid(unsafe_code)]` lint.

---

## 2. Host-Agnostic Bridge & Natively Testable `SharedBridge`

If browser control logic lived directly inside `#[cfg(target_arch = "wasm32")]`, native `cargo test` wouldn't compile or test it. Instead, [`apps/ferroschem-web/src/bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs#L1-L358) extracts:

- `WebStatusSnapshot` ([`snapshot_ui`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs#L67-L101)) — exports active view, document name, UI theme slug, canvas palette preset, camera `zoom`/`offset_x`/`offset_y`, `canvas_rect`, `unoccluded_rect`, and sorted `registered_controls` as JSON.
- [`apply_bridge_command`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs#L132-L253) — translates `window.ferroschem.dispatch(cmd, params)` calls (`load_sample`, `load_document`, `set_theme`, `set_palette`, `set_panels`, `fit`, `zoom`, `toggle_grid`, `execute`) onto `FerroSchemUi`.
- `SharedBridge` ([`bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs#L264-L303)) — wraps an `Arc<Mutex<BridgeChannel>>` holding queued JS commands, the latest snapshot, and the `egui::Context` handle so `enqueue` triggers `ctx.request_repaint()` automatically.

Both desktop file loading and the `SharedBridge` queue are unit-tested natively under `cargo test --workspace`.

---

## 3. Tier 3 Live Verification in Real Chrome (`chrome-devtools-mcp`)

Building `apps/ferroschem-web` with `wasm-bindgen --target web` (`dist/` ignored by git) lets us boot the real WebGL2/glow canvas inside headless/live Chromium and inspect actual pixels alongside DOM/state telemetry:

- Real browser verification immediately caught **two layout timing bugs** that passed headless 1-frame `1280×800` unit tests:
  1. On first WebRunner mount, `<canvas>` temporarily reports its initial CSS size before resizing to `100vw × 100vh`, causing `pending_fit` to lock in `zoom = 71%` instead of `239%`. Tracking `refit_on_viewport_change` + `fitted_canvas_size` in [`FerroSchemUi`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app/mod.rs#L103-L420) automatically re-fits when canvas dimensions settle (and yields immediately as soon as the user pans or zooms).
  2. Inside `ui.horizontal_wrapped`, `egui` inherited horizontal child direction inside each Start/Home gallery card; wrapping card contents in `ui.vertical(|ui| ...)` in [`home.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/home/mod.rs#L78-L96) snapped all sample cards into aligned vertical columns.

Together with Tier 1 offscreen SVG/PNG rendering (`crates/render`) and Tier 2 headless `egui::Context::run` layout tests (`crates/ui-egui`), all three verification tiers from [ADR 0004](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/plan/adr/0004-render-layer-visual-verification-and-ui-design.md) are now active in M2.
