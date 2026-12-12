# 12. Immediate-Mode UI (`egui`) and Headless UI Verification

FerroSchem's presentation layer lives in `crates/ui-egui` (`L3`). Unlike `L1 ferroschem-render` (pure geometry, `Scene2d`, offscreen SVG/PNG) or `L2 ferroschem-engine` (`Session::execute`), `L3` draws interactive widgets with `egui`. Yet `crates/ui-egui` deliberately **does not depend on `eframe`, `winit`, or `wgpu`**: it only depends on `egui`.

Why? Because keeping `crates/ui-egui` framework-hosted lets the **exact same UI code** run in three hosts without conditional compilation hacks:

1. **Headless `egui::Context::run` unit tests (Tier 2 verification)** — millisecond UI layout, widget registration, focus, and hit-test verification in `cargo test`.
2. **Desktop runner (`apps/ferroschem-desktop`, Phase 5)** — hosted by native `eframe`.
3. **WebAssembly runner (`apps/ferroschem-web`, Phase 5)** — hosted by WebGL2/WebGPU `eframe` on `wasm32-unknown-unknown`.

---

## 1. Mental Model: Immediate-Mode GUI (`egui`)

Traditional **retained-mode** toolkits build a mutable tree of widget objects (`Window -> Panel -> Button`), and application code mutates widget properties through callbacks and observers.

In **immediate-mode** `egui`, **your Rust struct (`FerroSchemUi`) owns the state**, and each frame a single function (`FerroSchemUi::ui(&mut self, ctx)`) redraws the entire UI from scratch:

```rust
// Inside crates/ui-egui/src/app/mod.rs (simplified)
if ui.button("Fit [F]").clicked() {
    ui_state.fit_to_view();
}
```

If an option is toggled off (`if ui_state.show_ai_features { ... }`), the widget simply isn't emitted on that frame — no stale DOM nodes, no forgotten event listeners, and no two-way state synchronization bugs.

Look at how clean that makes two non-negotiable FerroSchem rules:
- **AI Master Switch:** When `show_ai_features == false`, [`show_top_app_bar`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell/mod.rs#L29-L83) skips rendering the `"AI Assistant"` control altogether — zero AI UI widgets exist in memory or frame shapes.
- **Read-Only History Scrubber:** [`show_history_scrubber`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell/mod.rs#L87-L154) iterates over `self.history` and updates `self.history_cursor` without mutating or truncating history snapshots ([`FerroSchemUi::scrub_history`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app/mod.rs#L231-L240)).

---

## 2. Decoupling Chrome Themes (`UiTheme`) from Schematic Palettes (`LayerPalette`)

In CAD and EDA applications, a dark IDE chrome looks great *both* over a high-contrast dark IC canvas *and* over a white paper schematic sheet. FerroSchem separates those concerns completely:

- **UI Chrome Tokens ([`theme.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/style/theme.rs#L10-L214)):** `UiThemeId` (`FerroDark`, `FerroLight`, `Gruvbox`, `Solarized`) drives panel fills, card borders, text colors, accents, and `Frame` builders (`card_frame`, `pill_frame`, `bar_frame`). Calling `UiTheme::apply(ctx)` configures `egui::Visuals`.
- **Canvas Layer Palette (`ferroschem_render::LayerPalette`):** `PalettePreset` (`DarkIc`, `LightCad`, `Paper`) controls schematic wires, symbols, pins, annotations, and canvas background independently inside [`FerroSchemUi::current_scene`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app/mod.rs#L261-L276).

Changing `UiThemeId` never recolors schematic wires, and switching canvas palettes never alters app chrome!

---

## 3. Modern CAD-Style Floating Shell & Unoccluded Viewport

Per [ADR 0004](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/plan/adr/0004-render-layer-visual-verification-and-ui-design.md), FerroSchem avoids the dated rigid 3-pane dock layout:

1. **Full-Screen Start / Home Page ([`home.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/home/mod.rs#L12-L192)):** Left navigation rail (`Start`, `Preferences`, `Keyboard shortcuts`, `About FerroSchem`) + self-contained curated samples from [`samples.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/home/samples.rs#L7-L164) (`rc_lowpass.sch`, `divider.fsch`, `res.sym`) so both desktop and `wasm32` open useful designs with zero disk I/O.
2. **Docked Top & Bottom Bars (`shell.rs`):**
   - [`show_top_app_bar`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell/mod.rs#L29-L83) (`exact_height(32.0)`) — Home toggle, active document tab, optional AI toggle, UI theme switcher.
   - [`show_history_scrubber`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell/mod.rs#L87-L154) (`exact_height(32.0)`) — Read-only timeline playback (`|<`, `<`, `>`, `>|`, named markers).
3. **Full-Bleed `CentralPanel` Canvas ([`canvas.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas/mod.rs#L87-L169)):** Occupies the *entire* remaining rectangle between top bar and history bar, drawing `Scene2d` directly onto `ui.painter_at(canvas_rect)` with adaptive grids, D4-rotated stroke text, layer visibility filtering, pointer pan (`drag_delta`), cursor-anchored scroll zoom, and world-space [`hit_test_document`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas/mod.rs#L538-L579).
4. **Floating `Area::order(Order::Foreground)` Overlays:**
   - [`show_floating_ribbon`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell/mod.rs#L158-L236) (`View` / `Inspect` tabs).
   - The [`Browser`](../../crates/ui-egui/src/library/browser.rs) panel (canvas palette presets, **press-and-drag** layer visibility toggles across all 7 `LayerRole`s, instances, nets, ports and symbol pins).
   - The [`Inspector`](../../crates/ui-egui/src/inspector/mod.rs) panel (context properties and transforms). Both are side cards on the shared [panel host](../../crates/ui-egui/src/components/panel/host.rs): they can be moved, resized, docked or collapsed to an edge tab, but not closed ([ADR 0013](../../plan/adr/0013-side-panels-on-the-panel-host.md)).
   - [`show_bottom_nav_pill`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell/mod.rs#L531-L597) (`Fit [F]`, `Grid [G]`, live world-space cursor coordinates).

Because `Browser`, `Inspector`, `Ribbon`, and the `Nav Pill` float as `egui::Area` layers *above* the `CentralPanel`:
- Collapsing `Browser` or `Inspector` **never shifts or resizes `canvas_rect`**.
- Instead, [`compute_unoccluded_viewport`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas/mod.rs#L38-L67) subtracts active floating overlays so `Fit [F]` (`fit_to_view`) centers the circuit cleanly inside the visible unoccluded window!

Notice one subtle Rust detail caught during compilation: `Pin` in `ferroschem-core` already has an inherent `pub fn bounds(&self) -> (Point, Point)`, while `ferroschem-render` provides `HasBounds::bounds(&self) -> Option<BoundingBox>`. Rust resolves inherent methods before trait methods, so calling `pin.bounds()` returned `(Point, Point)` rather than `Option<BoundingBox>`. Calling `HasBounds::bounds(pin)` via UFCS (Universal Function Call Syntax) disambiguates cleanly in [`canvas.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas/mod.rs#L514-L575).

---

## 4. Tier 2 Headless Verification via `egui::Context::run`

Opening a native macOS window on every test run is slow and brittle in CI. Because `crates/ui-egui` owns zero GPU/window state, our test suite drives `egui::Context::run(RawInput, |ctx| app.ui(ctx))` directly in memory ([`app.rs` tests](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app/mod.rs#L448-L674)):

- `RawInput` supplies synthetic screen size (`1280×800`), pointer moves, and primary mouse press/release events.
- `FullOutput` lets tests assert `!output.shapes.is_empty()` and check keyboard focus (`ctx.memory(|m| m.focused()) == None`).
- [`ShellLayoutSnapshot`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app/types.rs#L279-L299) records deterministic widget control IDs (`"top.home"`, `"nav.fit"`, `"history.first"`, `"canvas.viewport"`, etc.) plus exact panel and control rectangles (`control_rects`, `spice_preview_rect`) so regressions like collapsing-panel canvas jitter, overlapping floating cards, or accidental AI control leaks fail immediately in `cargo test`.

---

## 5. Two Subtle `egui` Pitfalls Caught in Live QA

Live browser testing exposed two classic immediate-mode `egui` traps worth remembering:

1. **Press-and-drag vs. `resp.clicked()` double-toggle (`browser.rs`):** A normal click spans two frames — mouse-down on Frame *N* (`primary_pressed() == true`) and mouse-up on Frame *N+1* (`resp.clicked() == true`). Toggling on *both* `pointer_down` and `resp.clicked()` toggles the layer off on press and immediately toggles it right back on release! Instead, start the sweep only on `primary_pressed()` + `ui.rect_contains_pointer(resp.rect)`, record `had_pointer_drag` before clearing `drag_target` on release, and only fire `resp.clicked()` as a keyboard-accessibility fallback when `!had_pointer_drag`. Using `ui.rect_contains_pointer` (instead of `resp.hovered()`) also ensures dragging from row A into row B still hits row B even while row A owns `egui`'s active pointer press.
2. **Wrapping nested cards (`home.rs`):** `ui.horizontal_wrapped(...)` wraps inline widgets (`Label`, `Button`, `SelectableLabel`), *not* nested `Frame::show` + `ui.vertical` card containers. Computing the column count explicitly from `ui.available_width()` and chunking cards with `.chunks(cols)` inside a `ScrollArea::vertical()` keeps the Home gallery responsive from 638 px narrow panes up to wide desktop monitors. Both behaviors are now pinned by multi-frame Tier 2 regression tests in [`crates/ui-egui/tests/ui_regressions.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/tests/ui_regressions.rs).
