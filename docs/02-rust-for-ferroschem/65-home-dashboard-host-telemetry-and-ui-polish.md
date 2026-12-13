# Chapter 65 — Home Dashboard, Host Telemetry Projection & Visual Polish

In this pass we overhauled FerroSchem's Start / Home experience, added honest Desktop and Web runtime telemetry without breaking our 5-layer or `wasm32` boundaries, and fixed several live-discovered workspace chrome polish details.

## 1. Concept & Mental Model: Pure-Data Host Projection (`L4`)

`crates/ui-egui` (`L4`) compiles to both native desktop and `wasm32-unknown-unknown`. It must never spawn OS processes (`std::process::Command`), touch `std::fs`, or query browser APIs directly.

To show live tool and connection status (`ngspice` vs `ngspice-wasm`/`sim-bridge`, OpenVAF, XSPICE C compiler, Lua/Tcl/Python, Control Channel, and `IndexedDB`/PWA sync) without fake hardcoded checks:

1. **`L4` defines pure-data DTOs** in [`crates/ui-egui/src/app/types.rs`](../../crates/ui-egui/src/app/types.rs): `HostRuntimeKind`, `ToolProbeStatus` (`Checking | Ready | Available | Unavailable | Disabled | Error`), and `HostEnvironmentStatus`.
2. **`L4` emits an intent** (`PlatformRequest::RefreshEnvironmentStatus` in [`crates/ui-egui/src/app/tabs.rs`](../../crates/ui-egui/src/app/tabs.rs)) when the user clicks **Refresh**.
3. **Host runners fulfill and project asynchronously:**
   - **Desktop** ([`apps/ferroschem-desktop/src/hosts/env_probe.rs`](../../apps/ferroschem-desktop/src/hosts/env_probe.rs)): `DesktopEnvProbeHost` uses an `AtomicBool` in-flight guard, `mpsc` channel, and `egui::Context::request_repaint()` wake callback to probe `NativeNgspiceBackend::probe_version`, `OpenVafCompiler::probe_version`, `XspiceCmConfig::compiler --version`, `python3 --version`, `tclsh` on `PATH` (via metadata + executable-bit check rather than spawning an interactive shell), `ControlServer` discovery status, and `prefs.json`.
   - **Web** ([`apps/ferroschem-web/src/pwa.rs`](../../apps/ferroschem-web/src/pwa.rs), [`bridge.rs`](../../apps/ferroschem-web/src/commands/bridge.rs), [`lib.rs`](../../apps/ferroschem-web/src/lib.rs)): `derive_web_environment_status` passively projects `WebSimBackendMode`, `WebBridgeHealth`, `WebSimHost::bridge_openvaf_version()`, `PersistenceStatus`, `navigator.onLine`, and `WebRuntimeProbe` (`navigator.serviceWorker.controller` + `caches.match` / `HEAD ./sim/ngspice_worker.js`). It never fires unsolicited `localhost` fetches in `InBrowserWasm` mode.
4. **BYOA AI boundary preserved:** `home/status.rs` inspects `ui_state.show_ai_features` first; when `false`, the card reports `Off` (*"Hidden (enable in Preferences -> Show AI features)"*) without touching secrets or endpoints.

## 2. Home Dashboard, 6-Item Rail & Cached `Scene2d` Thumbnails

To keep every module focused and under 650 lines, the Home UI is split across six cohesive modules:

- [`crates/ui-egui/src/home/mod.rs`](../../crates/ui-egui/src/home/mod.rs): 6-item charcoal navigation rail (`Start`, `Recents`, `Examples`, `Preferences`, `Keyboard shortcuts`, `About FerroSchem`) with subtle left-edge active indicator, unified 16×16 stroke icons, `< Back to Schematic/Symbol` + quiet `Esc` keycap, responsive `< 720 px` compact top bar, and a calm full-width vertical `Start` flow (`Quick Actions` -> `Recent` -> `Featured Examples` -> `Environment & Tools` -> `PDKs & Symbol Libraries`).
- [`crates/ui-egui/src/home/thumbs.rs`](../../crates/ui-egui/src/home/thumbs.rs): `HomeUiState` caches `(sample_id, palette_preset) -> Arc<Scene2d>` and recent document `Scene2d` previews lazily inside blueprint-grid frames, providing `clickable_card_with_emphasis` + `render_preview_card_grid` (clean Thumbnail -> Title -> muted Description+Metadata without noisy pills or redundant footer rows) reused across `Recents` and `Examples`.
- [`crates/ui-egui/src/home/status.rs`](../../crates/ui-egui/src/home/status.rs): Always-bottom 4/2/1-column `Environment & Tools` card grid with quiet status dot + unboxed status words and neutral hairline `muted_tag` badges, followed by a dedicated full-width `PDKs & Symbol Libraries` row with row-aligned library cards and line-by-line `PDK Environment Variables`.
- [`crates/ui-egui/src/home/pages.rs`](../../crates/ui-egui/src/home/pages.rs), [`home/prefs.rs`](../../crates/ui-egui/src/home/prefs.rs) & [`home/settings.rs`](../../crates/ui-egui/src/home/settings.rs): Searchable multi-column `Recents` & filterable `Examples`, categorized 2-pane `Preferences` (`LOOK` / `WORK` / `RUNTIME` + `Restore Defaults`), categorized & searchable `Keyboard Shortcuts`, and quiet `About FerroSchem` cards.

## 3. Workspace Chrome & Theme Polish

Live Chrome DevTools inspection across `1440×900` (`Ferro Dark` / `Ferro Light`) and `640×740` uncovered and verified fixes for:
- **Composed Studio Palette & Visual Hierarchy** ([`crates/ui-egui/src/style/theme.rs`](../../crates/ui-egui/src/style/theme.rs), [`home.rs`](../../crates/ui-egui/src/home/mod.rs), [`home/status.rs`](../../crates/ui-egui/src/home/status.rs)): Replaced glaring sky-cyan accents and candy-colored pills with a calm studio cobalt-slate accent (`rail_frame()`, matte cards, `text_primary` action headings, neutral `muted_tag` hairlines, and quiet dot+text status indicators).
- **Top App Bar Theme Label Ordering** ([`crates/ui-egui/src/shell/mod.rs`](../../crates/ui-egui/src/shell/mod.rs)): Merged the detached `ui_state.theme_id.label()` text and `IconId::Palette` button inside `Layout::right_to_left` into a single `icon_label_button` (`top.theme`) when not compact.
- **Consistent Hover Cursors** ([`crates/ui-egui/src/style/theme.rs`](../../crates/ui-egui/src/style/theme.rs), [`icons.rs`](../../crates/ui-egui/src/style/icons.rs), [`home.rs`](../../crates/ui-egui/src/home/mod.rs), [`home/thumbs.rs`](../../crates/ui-egui/src/home/thumbs.rs)): Set `visuals.interact_cursor = Some(CursorIcon::PointingHand)` globally in `UiTheme::apply` and attached `.on_hover_cursor(CursorIcon::PointingHand)` to custom `Sense::click()` controls (`icon_button`, `icon_label_button`, `icon_toggle_button`, left-rail items, and `clickable_card`).
- **Light-Mode Status Dot Contrast** ([`crates/ui-egui/src/shell/mod.rs`](../../crates/ui-egui/src/shell/mod.rs) & [`home/status.rs`](../../crates/ui-egui/src/home/status.rs)): Switched `SavedLocal` / `Ready` indicator greens from harsh `#4ade80` to calm `#3fb950` (dark) and high-contrast `#15803d` when `!theme.is_dark`.
- **Browser Instance Clarity** ([`crates/ui-egui/src/library/browser.rs`](../../crates/ui-egui/src/library/browser.rs)): Added muted monospace symbol basenames next to instance names (`l1 lab_pin`, `R1 res`) and an empty-state hint.

## 4. Verification

- **Unit & Integration:** `env_probe::tests::desktop_env_probe_runs_async_and_updates_ui` (`apps/ferroschem-desktop`) and `pwa::tests::derive_web_environment_status_projects_wasm_bridge_and_offline_states` (`apps/ferroschem-web`).
- **Tier 2 Headless UI:** [`crates/ui-egui/tests/home_polish.rs`](../../crates/ui-egui/tests/home_polish.rs) verifying the 6-item rail, responsive flex `Start` layout (`Recent` -> `Featured Examples` -> bottom `Environment & Tools` -> `PDKs & Symbol Libraries`), line-by-line `PDK Environment Variables`, 2-pane `Preferences` category switching + `Restore Defaults`, `CursorIcon::PointingHand` hover feedback, `RefreshEnvironmentStatus`, `640×740` narrow top nav bar, multi-column `Recents` & `Examples` `PreviewCard` grids, and `top.theme` pill width.
- **Tier 3 Live Browser QA:** Verified in Chrome DevTools (`cargo xtask web --release`) across `Start`, `Recents`, `Examples`, `Preferences`, `Keyboard shortcuts`, `About FerroSchem`, `Workspace`, `1440×900` (`Ferro Dark` & `Ferro Light`), and `640×740`.
