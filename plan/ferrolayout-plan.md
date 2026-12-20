# Plan: FerroLayout Viewer Upgrade & Repository Split

Status: **Phases 1 and 2 done (2026-12-20).** FerroLayout lives in `ferro-eda/ferrolayout` (tag
`v0.1.0`, imported from FerroSchem `c14473e`); FerroSchem depends on it by tag.
Target: **Phase 1 + Phase 2 ready before Dec 26–27 public CI rehearsal** for the **29 December 2026 `v0.1.0` release**.
Decisions: [ADR 0020](./adr/0020-layout-view-and-verify-crates.md),
[ADR 0025](./adr/0025-layout-viewer-crate-and-check-panels.md),
[ADR 0034](./adr/0034-ferrolayout-architecture.md), and the FerroWave split precedent in
[plan/ferrowave-split.md](./ferrowave-split.md).

## Goals
1. Upgrade the existing read-only layout viewer (`crates/layout-view` + `crates/layout-view-egui`)
   into a genuinely practical IC layout viewer for real Sky130 / IHP SG13G2 / GF180MCU layouts.
2. Keep the crate boundary 100% free of `ferroschem-*` dependencies so extracting
   `ferro-eda/ferrolayout` is a clean one-commit import.
3. Extract `ferro-eda/ferrolayout` with a standalone desktop + web app (`apps/ferrolayout`) and
   switch `ferroschem` to git-tag dependencies (`v0.1.0`).
4. Lay the architectural seams (spatial index, rich layer/tech metadata, clean widget/host
   boundary) so Phase 3 can evolve `ferrolayout` into a full layout designer replacing Magic and
   KLayout.

---

## Phase 1 — KLayout-Grade Read-Only Viewer (inside `ferroschem`, Dec 20–23)

### Slice 1.1: `.lyp` Stipple Patterns, Rich Layer Styles & Upgraded Layer Panel
- **`crates/layout-view` (`readers/lyp.rs`, `view/render.rs`):**
  - Parse `.lyp` `fill-color`, `frame-color`, `dither-pattern` (`I0`..`I46` built-in KLayout stipple
    indices + custom stipple patterns), `transparent`, `width`, `marked`, and group names.
  - Extend `LayerStyle` and `LayerLook` with `frame_color`, `fill_color`, `stipple: StipplePattern`,
    and `group: Option<String>` (keeping backward-compatible defaults).
  - Add a standard stipple bitmap table (solid, hollow, 45°/135° hatches, cross-hatch, dot grids,
    checkerboards) usable by both `egui` textures and SVG/PNG export.
- **`crates/layout-view-egui` (`layers.rs`, `stipple.rs`, `tess.rs`, `view.rs`):**
  - Build a small `StippleAtlas` (`egui::TextureHandle` cache, 8×8 or 16×16 repeating tile per
    stipple pattern) and paint filled polygons with UV-mapped stipples + crisp `frame_color`
    outlines so overlapping diff/poly/contact/metal layers are immediately legible.
  - Upgrade `layers.rs` with:
    - Search/filter box for layer name or GDS `layer/datatype`
    - "Hide empty layers" toggle (using `Hierarchy` flat counts for the active cell)
    - "All", "None", "Invert", and single-click **Solo** (right-click or solo icon)
    - Visual stipple + fill + frame swatch matching the canvas.

### Slice 1.2: Host-Widget Boundary (`LayoutChrome`, `ControlSink`, `LayoutEvent`) & Canvas UX
- **`crates/layout-view-egui` (`chrome.rs`, `view.rs`):**
  - Introduce `LayoutChrome` (surface, grid, axis, text, muted, accent, marker, ruler, selection
    colours), `ControlSink` trait (matching `ferrowave-egui`), and `LayoutEvent`.
  - Add background **grid** (adaptive pitch in µm, toggleable) and a **scale bar** in the corner
    of the canvas.
  - Add **box-zoom** (right-drag or `Z` mode), **keyboard navigation** (`F` fit, `+/-` zoom, arrow
    keys pan, `G` toggle grid, `R` ruler tool, `Esc` cancel tool/selection), and touch pinch-zoom /
    one-finger pan for mobile PWA.
  - Add **DRC violation stepping** (Prev / Next marker buttons, active marker index highlight,
    rule name + description banner on canvas).

### Slice 1.3: Cell Hierarchy Browser & Configurable Display Depth
- **`crates/layout-view` (`view/display.rs`, `view/hier.rs`):**
  - Add `min_depth: usize` and `max_depth: Option<usize>` to `DisplayOptions` so users can inspect
    depth `0` (top-level boxes only), `1`, `2`, ..., or `All` (just like KLayout's `*` / `0` / `1`
    hierarchy controls).
  - Add `Hierarchy::children(cell)` / tree helper returning unique child cells with instance counts.
- **`crates/layout-view-egui` (`hierarchy.rs`, `view.rs`):**
  - Collapsible **Cell Hierarchy** tree panel alongside the Layers tab (clicking a cell switches
    the viewed cell or highlights its instances; breadcrumb bar for descend/ascend).
  - Depth selector (`0`, `1`, `2`, `Full` or `+/-` stepper) in the viewer toolbar.

### Slice 1.4: Interactive Ruler, Shape Selection & Properties Inspector
- **`crates/layout-view` (`view/spatial.rs`, `view/query.rs`):**
  - Build a per-cell **R-tree spatial index** (`SpatialIndex`) over shape and cell-ref bounding
    boxes for fast viewport culling and point/box hit-testing (`hit_test`, `nearest_edge_or_vertex`).
  - Support `.gds.gz` decompression via `miniz_oxide` (already in workspace `Cargo.toml`) with the
    same hostile decompressed-size cap (`MAX_GDS_BYTES`).
- **`crates/layout-view-egui` (`ruler.rs`, `inspect.rs`, `view.rs`):**
  - **Ruler tool (`R`):** click-and-drag (or two-click) measurement with snap to nearest vertex,
    edge, or grid; displays ΔX, ΔY, and Euclidean distance in µm; supports multiple rulers and
    clear-all (`K`).
  - **Selection & Properties:** click a shape or cell instance to select and highlight it, showing
    layer (`name`, `layer/datatype`), geometry kind, coordinates/bbox/width/height/area in µm, or
    cell-ref name/transform/array spec.

### Slice 1.5: FerroSchem Integration & Mobile PWA Polish
- **`crates/ui-egui/src/layout_checks/viewer.rs` & `shell/phone.rs`:**
  - Wire `LayoutChrome`, `ControlSink` (`ShellLayoutSnapshot`), and `LayoutEvent`.
  - Keep phone/narrow-viewport ergonomics clean (collapsible Layers/Cells drawer, touch-friendly
    toolbar and ruler/fit controls).
  - Run full verification suite (`cargo fmt`, `clippy`, `test`, `xtask layers`, `xtask brand-check`,
    `xtask ui-components`, `xtask web --release`).

---

## Phase 2 — Extract `ferro-eda/ferrolayout` & Standalone App (Dec 24–25)

Follows the exact steps of `plan/ferrowave-split.md`:
1. Create `ferro-eda/ferrolayout` with one clean import commit:
   - `crates/ferrolayout` (from `crates/layout-view`)
   - `crates/ferrolayout-egui` (from `crates/layout-view-egui`)
   - `apps/ferrolayout` (standalone `eframe` desktop + `wasm32` web viewer: open/drop `.gds`,
     `.gds.gz`, `.mag`, `.lyp`, `.lyrdb`, multi-tab, file-watch auto-reload, export SVG/PNG,
     headless CLI `ferrolayout inspect|render`)
   - `xtask` (`layers` + `brand-check`), `LICENSE`, `NOTICE`, `TRADEMARK.md`, `AGENTS.md`, CI
     workflow.
2. Tag `ferrolayout v0.1.0`.
3. Switch `ferroschem` to git-tag dependencies (`ferrolayout`, `ferrolayout-egui` at `v0.1.0`),
   remove `crates/layout-view` and `crates/layout-view-egui`, update `xtask layers` and
   `plan/architecture.md`.
4. Update `ferroeda.org` and `docs.ferroeda.org` wording (resolving release-readiness Item C and
   Issue #2).

---

## Phase 3 — Layout Designer & Editor (Post-v0.1 in `ferro-eda/ferrolayout`)
- **Readability, 2.5D and 3D track:** see [ferrolayout-visual-plan.md](./ferrolayout-visual-plan.md).
- **v0.2.0:** OASIS (`.oas`) reader, layout XOR/diff overlay, schematic ↔ layout net cross-probing
  protocol.
- **v0.3.0:** Mutable layout database with stable IDs + transaction undo/redo log, GDSII/OASIS/`.mag`
  writers, grid-snapped box/polygon/path/label/instance editing, Magic-style paint/erase &
  KLayout-style polygon modes.
- **v0.4.0+:** Technology/via stacks, PCells (Rust/Lua/Python), polygon boolean/sizing ops, and
  native incremental DRC/connectivity/LVS/PEX engines.
