# ADR 0004: L1 Render Layer, Three-Tier Visual Verification, and Modern CAD-Style EDA UI Design

Status: Accepted
Date: 2026-11-15

## Context

As FerroSchem moves into **M2 (Read-Only Schematic & Symbol Viewer)**, agents and automated checks
need a fast, reliable **visual verification loop** rather than building rendering and UI chrome
blindly. Relying exclusively on live OS window capture (`ui.screenshot` / macOS screen capture)
is brittle in sandboxed or headless environments and slow for inner-loop iteration.

At the same time, FerroSchem's UI does not need to imitate legacy schematic capture interfaces.
Applying the ergonomics of modern 3D CAD and design-studio software gives schematic capture a
non-conventional, modern, user-friendly look and feel tailored to analog/mixed-signal EDA
workflows. We will establish this clean baseline now and refine it iteratively across milestones.

## Decisions

### 1. Promote `render` (`crates/render`, crate `ferroschem-render`) to `L1` now

`render` moves out of "planned later crates" and becomes a first-class **`L1` crate** alongside
`format` and `netlist`:

- **Dependencies:** Depends only on `L0 core` (plus lightweight pure-Rust math/raster crates). Zero
  dependencies on `egui`, `eframe`, `wgpu`, `winit`, `rfd`, or OS windowing; compiles cleanly to
  `wasm32-unknown-unknown`.
- **Responsibilities:**
  - `Camera2d` (world ↔ screen coordinate transforms, cursor-anchored zoom, fit-to-bounds inside an
    arbitrary unoccluded viewport rect) and `BoundingBox`.
  - `LayerPalette` mapping semantic `core::LayerRole` entries to configurable colors/strokes
    (decoupled from UI chrome themes).
  - Symbol resolution (`orient` / rotation / flip transforms, embedded/library lookup, `@prop`
    attribute template substitution) producing a UI-agnostic `Scene2d` display list.
  - Pure-Rust offscreen export to **SVG** (exact vector geometry & diffable output) and **PNG** via
    `tiny-skia` (BSD-3-Clause) + `png` (MIT OR Apache-2.0) — both GPL-3.0-or-later compatible and
    `wasm32`-clean.
- **`L3 ui-egui` consumption:** The interactive `egui`/`wgpu` viewport renders directly from
  `Scene2d` and `Camera2d`, eliminating drift between headless renders and the live screen while
  keeping the UI crate swappable.

### 2. Three-tier visual verification loop inside M2

Agents and CI verify visual output at three complementary levels, completed across M2:

1. **Tier 1 — Offscreen `Scene2d` renders (M2 Phases 2–3):**
   Engine read command `view.render` and CLI `ferroschem-cli render` write `.png` (`tiny-skia` +
   `png`) and `.svg` files directly from `crates/render`. Agents inspect `.png` outputs with
   `read_file` and compare schematic/symbol geometry against xschem in under a second inside the
   sandbox without needing a GPU window.
2. **Tier 2 — Headless `egui::Context` & widget-registry tests (M2 Phase 4):**
   Native unit/integration tests drive `crates/ui-egui` via `egui::Context::run` without opening a
   native window, asserting layout rects, `FullOutput.shapes`, registered interactive control IDs,
   hover/selection state, and focus-preservation guarantees.
3. **Tier 3 — Early `apps/ferroschem-web` (`wasm32`) browser verification (M2 Phase 5):**
   Pull a minimal read-only `apps/ferroschem-web` (`eframe` web runner + minimal `window.ferroschem`
   control bridge) forward into M2 Phase 5 alongside `apps/ferroschem-desktop`. Agents and humans
   can launch the web build and inspect live canvas rendering, HiDPI crispness, contrast, and real
   pointer/wheel pan-zoom behavior via a browser automation MCP server without macOS window-occlusion issues.
   (Full in-browser editing and offline storage/PWA features remain scoped to M7.)

### 3. Modern 3D CAD / studio-style EDA UI blueprint (iterative baseline)

`crates/ui-egui` is written from scratch with FerroSchem's own original visual identity, following
the spatial workflow of modern 3D CAD and design-studio applications rather than legacy EDA menus,
and refined iteratively across M2–M8:

- **Decoupled Multi-Theme System:** Original token-driven UI chrome themes (*Ferro Dark* default,
  *Ferro Light*, *Gruvbox*, *Solarized*, custom user themes) independent from schematic canvas
  palettes (*Dark IC*, *Light CAD*, *Paper*).
- **Start / Home Page:**
  - Clean navigation sidebar (`< Back to Schematic [Esc]`, `Start`, `New`, `Open`, `Preferences`,
    `Keyboard shortcuts`, `About FerroSchem`).
  - Main content area with `New` quick-action tiles (New Schematic, New Symbol, Open `.sch`/`.fsch`),
    `Recent` files list with auto-rendered circuit thumbnails, and `Samples` gallery populated from
    curated `xschem_library` designs with rendered previews.
- **Full-Bleed Schematic / Symbol Workspace Shell:**
  - **Top App Bar:** Home (`🏠`), `File`, Save, Undo/Redo, multi-document tabs (`Untitled.sch ×`,
    `+`), AI assistant toggle, and Theme/Settings gear.
  - **Floating Ribbon:** Left workspace switcher (`Schematic` / `Symbol`, later `Simulate`) + tabbed
    command ribbon (`View`, `Inspect`, later `Place`, `Route`, `Configure`) + `Search commands [S]`.
  - **Left Floating `Browser` Card:** Collapsible (`^`) tree containing *Document Settings*,
    *Hierarchy* (sheets / sub-circuits), *Instances*, *Pins / Nets*, and *Layers* (with
    press-and-drag visibility toggles).
  - **Right Floating Context `Inspector` Card:** Shows contextual properties for the currently
    selected instance, pin, wire/net label, or document. Collapsible (`^`), floating over the
    full-bleed canvas so toggling visibility never resizes or shifts the canvas, and canvas selection
    clicks never steal keyboard focus away from canvas shortcuts.
  - **Bottom Navigation Pill + Read-Only `History` Scrubber Bar:**
    - Centered floating 2D navigation pill: Pan, Zoom, Fit (`F`, framing inside the unoccluded
      canvas rect between floating panels), Grid toggle, and world `(x, y)` coordinate readout.
    - Full-width read-only `|◀ ◀ ▶ ▶|` `History` scrubber bar at the bottom edge displaying command
      timeline markers so users can scrub backward/forward to visually inspect prior circuit states
      and step through staged AI edit batches (`ai.review_before_apply`) without destructive edits.
  - **Parametric Electrical Design (M3/M4+):** Rather than 3D parametric geometry replay,
    parametric workflows in the future `Configure` tab (`f(x) Parameters`, `Config Table`) model
    electrical design variables (`.param` expressions such as `W = 4 * L_min`) and multi-corner /
    variant tables.

## Consequences

- `xtask/src/layers.rs` will add `ferroschem-render` at `L1` when `crates/render` is scaffolded in
  M2 Phase 1, enforcing `render -> core` only (no dependency on `format`, `netlist`, `engine`, or
  `ui-egui`).
- Canvas geometry, symbol expansion, and offscreen PNG/SVG tests become runnable cleanly under
  `cargo test` in headless sandboxes before desktop or browser runners are wired up.
- UI layout components stay strictly in `L3 ui-egui` using original code, tokens, and icons, backed
  by `L2 engine` commands — preserving brand independence, UI framework swappability, and parity
  across desktop, web, and assistant tooling.
