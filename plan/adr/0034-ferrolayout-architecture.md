# ADR 0034: FerroLayout architecture, viewer upgrade, and repository split

Status: Accepted (2026-12-20); split done, FerroLayout `v0.1.0` in `ferro-eda/ferrolayout`. Extends [ADR 0020](./0020-layout-view-and-verify-crates.md) and
[ADR 0025](./0025-layout-viewer-crate-and-check-panels.md), following the same extraction pattern
as [ADR 0023](./0023-ferrowave-repository-widget-and-readers.md).

## Context
`crates/layout-view` and `crates/layout-view-egui` already ship an extract-ready v0.1 read-only
layout viewer inside FerroSchem (`.gds`, `.mag`, `.lyp`, `.lyrdb`, DRC markers, basic layer list).
Before the 29 December 2026 release, we want to upgrade this into a full-featured read-only layout
viewer and extract it into its own repository (`ferro-eda/ferrolayout`) with a standalone app,
while laying the data-model and rendering seams needed for FerroLayout to grow into a full layout
editor and designer (replacing Magic and KLayout) after v0.1.

## Decision
1. **Repository & crate layout (Phase 2 split, mirroring FerroWave):**
   - `ferro-eda/ferrolayout` holds:
     - `crates/ferrolayout` (from `crates/layout-view`): L0 core model, spatial index, hierarchy,
       display list, technology/layer styles, readers (`.gds`, `.gds.gz`, `.mag`, `.lyp`, `.lyrdb`,
       and later `.oas`), and SVG/PNG export. Zero UI dependencies, zero filesystem I/O in core
       bytes APIs, `wasm32-unknown-unknown` clean.
     - `crates/ferrolayout-egui` (from `crates/layout-view-egui`): standalone `egui` viewer widget
       (canvas, stippled fills, ruler, hierarchy browser, layer panel, selection inspector, DRC
       marker navigation). Depends only on `egui` and `ferrolayout`.
     - `apps/ferrolayout`: standalone desktop (`eframe`) and web (`wasm32`) application plus
       headless CLI (`inspect`, `render`, `diff`).
     - `xtask`: enforces `layers` and `brand-check` with the same workspace lints
       (`unsafe_code = "forbid"`, no `unwrap`/`expect`/`panic`).
   - FerroSchem switches to git-tag dependencies on `ferrolayout` and `ferrolayout-egui` (pinned to
     `v0.1.0`, with a local parent `.cargo/config.toml` patch during co-development), keeping the
     same `egui` version (`0.31`).

2. **Host-widget boundary (`LayoutChrome`, `ControlSink`, `LayoutEvent`):**
   - `ferrolayout-egui` takes host colours via `LayoutChrome` (extending `LayoutViewStyle`),
     registers interactive control rectangles via a `ControlSink` trait (implemented by FerroSchem's
     `ShellLayoutSnapshot`), and returns typed `LayoutEvent`s (open layout, open checks, focus
     violation, cell changed, export image) so FerroSchem's `crates/ui-egui/src/layout_checks/`
     remains a thin panel/tab/phone-sheet host.

3. **Designer-ready data model & spatial index:**
   - Core geometry keeps stable indices and adds a per-cell spatial index (`SpatialIndex` R-tree)
     for fast viewport culling and hit-testing, replacing linear scans and removing the hard
     80,000-shape truncation ceiling on large tiles.
   - Layer visual properties (`LayerStyle` / `LayerLook`) extend beyond flat RGB to include
     `.lyp` `dither-pattern` (stipple), `frame-color`, `fill-color`, `width`, `transparent`, and
     group membership, forming the display half of a future `TechStack` (grid, via stacks, rules).
   - Post-v0.1 editing (Phase 3) will layer a command/transaction undo log, GDSII/OASIS/`.mag`
     writers, polygon boolean/sizing operations, PCells, and native DRC/LVS/PEX on top of the same
     `ferrolayout` core without breaking the viewer API.

4. **Stippled & layered rendering:**
   - Overlapping IC layers (diffusion, polysilicon, contacts, metals) require stipple/hatch fill
     patterns to be readable. `layout-view-egui` generates small tiled stipple textures (matching
     KLayout's standard `.lyp` dither patterns) and maps UV coordinates in layout/screen space onto
     tessellated meshes, keeping full Desktop + Web/WASM compatibility while leaving a clean
     renderer seam for a future instanced GPU backend.

## Consequences
- Phase 1 upgrades land inside `ferroschem` on `feat/ferrolayout-viewer` with zero coupling to
  `ferroschem-*` crates, verified by `cargo xtask layers`.
- Phase 2 moves `crates/layout-view` and `crates/layout-view-egui` into `ferro-eda/ferrolayout`
  with one clean import commit, resolving release-readiness Item C by shipping `FerroLayout v0.1.0`
  alongside `FerroSchem v0.1.0` and `FerroWave`.
- OASIS (`.oas`), custom `wgpu` rendering, and interactive layout editing stay cleanly scoped to
  `ferrolayout v0.2+` after the 29 December release.
