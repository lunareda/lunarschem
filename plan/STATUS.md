# Status & Session Context

> Single source of truth for session continuity. Every agent must read this at session start and
> update it at the end of every Teaching Phase.

## Developer Profile & Teaching Mode
- **Rust experience:** Learning Rust alongside building FerroSchem.
- **EDA / Schematic Capture experience:** Learning schematic capture and xschem internals alongside building FerroSchem.
- **Mode:** **Teaching Phases (Strict)** —
  1. **Concept & Mental Model:** Explain the EDA/xschem concept + the Rust pattern first.
  2. **Small, Idiomatic Code Slice:** Write one small, self-contained, testable slice (no black-box dumps).
  3. **Walkthrough & Check-in:** Walk through key lines, update `docs/`, update `plan/STATUS.md`, and pause for review/questions.
- *(Note for agents: If a new contributor starts a session without a profile here, ask their Rust and EDA comfort level first.)*

## Concepts Already Covered in `docs/`
- **EDA (`docs/01-eda-and-xschem/`):**
  - `01-what-is-schematic-capture.md`: Cosmetic graphics vs. electrical objects, symbols (`.sym`) vs. instances (`.sch`), pins, wires vs. nets, hierarchy, netlisting overview.
  - `02-xschem-file-format.md`: Canonical Domain Model vs. Pluggable Codecs (ADR 0002), how xschem's ASCII record format works (`v`, `G`, `K`, `V`, `S`, `F`, `E`, `L`, `B`, `A`, `P`, `T`, `N`, `C`, `[...]`), how `B 5 ...` boxes map to first-class `core::Pin`s, and a preview of FerroSchem's native S-expression format (`.fsch` / `.fsym`).
  - `03-connectivity-and-netlisting.md`: Physical touching (endpoints, T-junctions, isolated `X`-crossings, pin-on-wire, pin-to-pin abutment), virtual label merging, ports/globals/noconn, ignoring `#netN`, net-short diagnostics, bus/label expansion, `bus_tap`, vectorized instances, and flat/hierarchical SPICE netlisting.
- **Rust (`docs/02-rust-for-ferroschem/`):**
  - `01-workspace-and-crates.md`: Cargo workspaces, library vs. binary crates, multi-file modules (`pub mod`, `crate::`, and `pub use` Facade re-exports), and strict `L0`–`L3` layering (including `crates/render` in `L1`).
  - `02-structs-enums-and-errors.md`: `struct`, `#[derive]`, `Option<T>`, `#[must_use]`, `Result<T, E>`, `?`, and banning `unwrap()`.
  - `03-enums-and-collections.md`: Algebraic Data Types (`enum` variants carrying data: `LayerRole::Custom(u32)`, `PinDirection::Custom(String)`, `Document`), struct composition (`Graphics`), insertion-ordered `Properties` (`Vec<Property>`) vs. `HashMap`/`BTreeMap`, and `impl Into<String>`.
  - `04-strings-and-lexing.md`: Returning `(String, &str)` for zero-copy cursor slicing, UTF-8 safety with `.char_indices()` and `.len_utf8()`, `let Some(...) = ... else`, `matches!`, and `std::mem::take` in state machines.
  - `05-lifetimes-and-recursive-descent.md`: Struct lifetime annotations (`struct Cursor<'a>`), generic parsing with turbofish syntax (`.parse::<f64>()`), `.map_err(...)`, finite float checks, Rust 2024 `let`-chains, and recursive descent for `[...]` embedded symbols.
  - `06-string-building-and-round-trip-testing.md`: Zero-temp-string formatting with `std::fmt::Write` (`writeln!`), why `let _ = writeln!(...)` is panic-free on `String`, reconstructing `B 5` pins (`Pin::bounds()`) and `T` `layer=` attributes, and structural + idempotent round-trip testing.
  - `07-recursive-asts-and-s-expressions.md`: Recursive AST enums (`SExp::Atom` / `SExp::List(Vec<SExp>)`), slice pattern matching (`[Self::Atom(head), tail @ ..]`), `is_bare_atom` quoting rules, `Display` via shared `std::fmt::Write`, and limit-checked S-expression parsing.
  - `08-pattern-matching-ast-codecs.md`: Slice pattern matching to decode `SExp` trees (`parse_point_pair`, `parse_layer`, required clauses), shared multi-line/inline symbol emitters, format auto-detection, and the cross-codec round-trip law (`xschem -> core -> native -> core -> xschem`).
  - `09-traits-and-2d-camera-math.md`: Custom traits (`HasBounds`), `Option<BoundingBox>` vs. `(0, 0)` sentinels, $O(1)$ swept circular arc bounds, xschem instance rotation/flip transforms, and `Camera2d` affine transforms (`world ↔ screen`, cursor-anchored zoom, and framing inside an arbitrary unoccluded `ViewportRect`).
  - `10-scene-display-lists-and-offscreen-rendering.md`: Decoupled `LayerPalette` presets (`DarkIc`, `LightCad`, `Paper`), flat `Scene2d` display lists (`DrawItem`), dual SVG + `tiny-skia` PNG backends with pure-Rust `stroke_font`, and keeping `Session::execute("view.render", ...)` filesystem-free via `png_base64` while `ferroschem-cli render` handles disk I/O.
  - `11-symbol-resolution-transforms-and-templates.md`: Dihedral `D4` transform composition (`Transform2d::compose`), bounded `TransformStack`, readable text orientation (`readable_text_layout`), trait-decoupled `SymbolResolver`/`MemoryLibrary`, `@prop`/`@#n:attr` template expansion, and `hier.descend`/`hier.ascend` multi-sheet navigation.
  - `12-egui-immediate-mode-and-headless-ui-testing.md`: Immediate-mode `egui` mental model (`FerroSchemUi` owning state), decoupled `UiTheme` chrome tokens vs. `LayerPalette`, full-bleed `Scene2d` canvas with floating `Area` overlays + `compute_unoccluded_viewport`, press-and-drag layer toggles, and Tier 2 headless `egui::Context::run` verification.
  - `13-cross-platform-eframe-desktop-and-wasm-runners.md`: Thin `eframe` native (`apps/ferroschem-desktop`) and `wasm32` (`apps/ferroschem-web`) runners, `target_arch = "wasm32"` conditional dependencies, host-agnostic `SharedBridge` / `window.ferroschem`, and Tier 3 live browser verification via Chrome DevTools MCP.
  - `14-union-find-and-connectivity-extraction.md`: Iterative bounds-checked `DisjointSet`, hostile-float geometry + sweep-line pruning, promoting shared pure primitives (`transform_symbol_point`, `parse_template_props`, `SymbolResolver`/`MemoryLibrary`) to `L0 core`, and deterministic `BTreeMap` graph assembly.
  - `15-recursive-descent-bus-expansion.md`: Hand-written recursive-descent bus parser (`expand_label`), prefix vs. postfix multipliers, $O(1)$ pre-allocation width caps (`MAX_BUS_WIDTH`, `MAX_BUS_DEPTH`), `map_pin_bus_to_instances`, and bounded fixed-point `bus_tap` propagation.
  - `16-spice-format-expansion-and-subcircuit-recursion.md`: Zero-panic `std::fmt::Write` emission, single-pass `@name`/`@pinlist`/`@@pin`/`@#n:attr`/`@savecurrent` expansion, `.global`/`.subckt` generation, and cycle/depth-guarded hierarchical recursion.
  - `17-command-adapters-cli-and-inspector.md`: `#[from]` error bridging in `L2 engine`, `ferroschem-cli netlist` recursive sheet autoloading, and keeping `L3 ui-egui` decoupled via cached `Session::execute` queries.
  - `18-command-registry-selection-and-bounded-history.md`: `BTreeSet` canonical `SelectionSet`, parametric Liang–Barsky box clipping, `VecDeque` bounded snapshot `History`, `std::mem::replace` per-sheet hierarchy write-back, `-0.0`-clean grid snap, `rem_euclid` rotation, and registry ↔ dispatch parity tests.
  - `19-schematic-editing-routing-and-atomic-batches.md`: Manhattan H/V wire routing, T-junction wire splitting, `template=` seeding & auto-designators, exact D4 world-axis mirroring, validate-before-mutate, descending-index removal, and atomic `edit.batch` rollback.
  - `20-ui-selection-history-icons-and-command-palette.md`: `Session::revision()` auto-refresh, directional marquee box selection, unified 16×16 `egui::Painter` stroke icons (Lucide + custom EDA), focus-safe Inspector draft buffers, and `cmd.list`-backed `Search commands [S]` palette.
  - `21-interactive-canvas-tools-and-ui-modularization.md`: Interactive `Select`/`Wire`/`Place`/drag-move state machine, transient `L3` ghost previews vs. single-commit `L2` commands, CAD `Esc` hierarchy, and `ui-egui` split (`types.rs`, `browser.rs`, `canvas_paint.rs`).
- **Architecture (`docs/03-architecture/01-command-engine-and-ai.md`):** Command-first engine (`Session::execute`), borrowing (`&mut self`, `&str`, `&Value`), M3 `net.list`/`net.inspect`/`netlist.spice` read commands, and M4 `cmd.list`/`sel.*`/`edit.history.*`/schematic editing + atomic `edit.batch`.

## Active Focus
- **Current Milestone:** **M4 — Editing Commands, Undo/Redo, Selection** (**Complete across all 4 phases**; ready for **M5 — CLI + MCP Server + Control Channel**).
- **Completed Milestones & Accepted ADRs:**
  - M0 — Workspace scaffold, `xtask layers` check, `AGENTS.md` rules, and `docs/` learning handbook foundation.
  - ADR 0003 — Project renamed to **FerroSchem** under GitHub org `ferro-eda` (`https://github.com/ferro-eda/ferroschem`).
  - M1 — Canonical Core Domain Model & Pluggable Format Codecs (`xschem` ASCII + `native` `.fsch`/`.fsym` S-expressions) with library round-trip and cross-codec equivalence tests (`crates/core`, `crates/format`).
  - ADR 0004 — `L1 ferroschem-render` (`crates/render`), 3-tier visual verification loop (offscreen SVG/PNG via `tiny-skia` + `png`, headless `egui::Context` tests, early `apps/ferroschem-web` `wasm32` runner), and modern 3D CAD / studio-style EDA UI baseline (`plan/adr/0004-render-layer-visual-verification-and-ui-design.md`).
  - ADR 0005 — M4 editing commands, bounded snapshot history unifying undo/redo and timeline scrubbing, canonical `L2` selection, per-sheet hierarchy write-back, and unified 16×16 stroke icons + `Search commands [S]` (`plan/adr/0005-editing-commands-history-and-selection.md`).

## Last Completed Slice
- **M4 — Teaching Phase 4 (Interactive Canvas Tools, UI Modularization & M4 Complete):**
  - Added `MemoryLibrary::symbol_names` in [`crates/core/src/resolver.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/core/src/resolver.rs).
  - Modularized `crates/ui-egui` cleanly into [`types.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/types.rs), [`browser.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/browser.rs), [`canvas_paint.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas_paint.rs), [`canvas.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas.rs), [`shell.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell.rs), [`app.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app.rs), and [`home.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/home.rs) (all files under 650 lines).
  - Implemented the `Edit` floating ribbon tab (`Select`, `Wire [W]` with `Space` elbow flip, `Place [I]` with library symbol picker + `R`/`X`/`Y` pre-place transforms, and `Snap` toggle) plus click-drag move committing a single `edit.move` undo step on release.
  - Updated [`apps/ferroschem-web/src/bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs) (`active_tool`, `wire_count`, `instance_count`, `revision`, `"set_tool"` command) and rebuilt the release `wasm32` bundle (`apps/ferroschem-web/dist`).
  - Added Tier 2 interactive tool tests + Tier 1 PNG verification in [`crates/ui-egui/tests/headless_ui.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/tests/headless_ui.rs), added [`docs/02-rust-for-ferroschem/21-interactive-canvas-tools-and-ui-modularization.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/21-interactive-canvas-tools-and-ui-modularization.md), and updated [`docs/README.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/README.md).
  - Applied post-live-test UX/ergonomics polish: 4-tier wire-vs-instance hit-testing with live hover highlight, single-click-drag pan in `Select` (`Shift+Drag` or `Box [B]` for marquee), trackpad pinch-to-zoom, macOS `⌘`/`⇧⌘` shortcut hints + `⌘0`/`⌘+`/`⌘-`, workspace-safe `Esc`, `36px` centered Top/History bars with scrollable history markers, `124px` collapsed Browser/Inspector cards, contextual cursors/bottom pill hints, and a dismissible command error toast.
  - Upgraded wiring to magnetic orthogonal wiring ergonomics (extracting [`canvas_snap.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas_snap.rs)): `10.0` default pin-aligned grid + adjustable `[`/`]` / UI grid spacing presets (`2.5/5/10/20/40`), magnetic pin/wire-endpoint/wire-body T-junction snap, full-viewport alignment crosshairs, automatic dominant-axis elbow (`Space` overrides), auto-finish on terminal connection, and T-junction dots.
  - Added configurable [`NavigationConfig`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/types.rs) presets (`Pan-First (Trackpad)` default with 2-finger/Right-drag + Middle-drag marquee, `Pan-First (Mouse)`, and `Classic CAD`) plus a `Scroll wheel zooms` / `2D scroll pans` toggle in `Home -> Preferences`, and split overlays into [`canvas_overlay.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas_overlay.rs).

## Immediate Next Slice
- **M5 — Teaching Phase 1 (CLI File Editing/Batch Runner, Control Channel & MCP Server Foundation):**
  1. Design `crates/mcp` (or `ferroschem-cli mcp`) exposing `Session::execute` and `command_catalog()` over JSON-RPC / stdio (`cmd.list` schemas map directly to MCP tools) plus localhost control channel with per-launch token.
  2. Add `ferroschem-cli` editing/batch/export commands and multi-doc / `File` menu (`Open`, `Save`, `Save As`) behind platform traits.
- **M4 Roadmap (Complete):**
  - *Phase 1 (Done):* Engine modularization, ADR 0005, core mutators/snap helpers, command registry (`cmd.list`), canonical `SelectionSet` (`sel.*`), bounded `History` (`edit.undo`, `edit.redo`, `edit.history.*`), and per-sheet hierarchy write-back (`64e0926`).
  - *Phase 2 (Done):* Schematic editing commands (`sch.wire.*`, `sch.instance.*`, `sch.prop.*`, `edit.{delete,move,batch}`, `doc.{export,grid.set}`) with atomic grouping (`4085860`).
  - *Phase 3 (Done):* UI selection (`Shift+click`, marquee box), Top App Bar Undo/Redo, live `History` scrubber, `revision`-driven connectivity/SPICE refresh, Inspector editing, unified 16×16 stroke icons, and `Search commands [S]` palette (`6b33e53`).
  - *Phase 4 (Done):* Interactive canvas tools (`Edit` ribbon tab: `Select`, `Wire`, `Place`, drag-move), `ui-egui` modularization, and Tier 1/2/`wasm32` verification.
- **M3 Roadmap (Complete):**
  - *Phase 1 (Done):* Connectivity Graph & Wire/Pin/Label Extraction (`crates/netlist` + `L0 core` promotion, commit `3f5721b`).
  - *Phase 2 (Done):* Bus & Label Expansion (`A[3:0]`, `A[3..0]`, `4*VDD`, `bus_tap`, vectorized instances, commit `29dd752`).
  - *Phase 3 (Done):* Flat & Hierarchical SPICE Netlister (`@name @pinlist ...`, `.subckt`, `.global`, diffed vs. xschem, commit `8123ade`).
  - *Phase 4 (Done):* Engine, CLI & Inspector Integration (`net.list`, `net.inspect`, `netlist.spice`, `ferroschem-cli netlist`, `ui-egui`).
- **M2 Roadmap (Complete — per [ADR 0004](./adr/0004-render-layer-visual-verification-and-ui-design.md)):**
  - *Phase 1 (Done):* `crates/render` scaffold + `Camera2d` & `BoundingBox` + `xtask layers` update.
  - *Phase 2 (Done):* `LayerPalette`, `Scene2d`, pure-Rust SVG + PNG (`tiny-skia` + `png`) offscreen renderer + `view.render` / `ferroschem-cli render`.
  - *Phase 3 (Done):* Symbol resolution, orient/mirror matrix stack, `@prop` substitution, multi-sheet subcircuit lookup.
  - *Phase 4 (Done):* `crates/ui-egui` modern CAD-style floating shell + decoupled UI chrome theme vs. canvas palette + Tier 2 headless `egui::Context` tests.
  - *Phase 5 (Done):* `apps/ferroschem-desktop` + early read-only `apps/ferroschem-web` (`wasm32` `eframe` + `window.ferroschem`) verified live via Chrome DevTools MCP.

## Key Context & Rules to Remember
- **No Auto-Commit:** Never run `git commit` or `git push` without explicit user approval in the current turn.
- **Reference repos (`reference/xschem` and local reference repos in `reference/`):** Gitignored locally for study/porting (only permissively licensed architecture patterns or GPL-3.0-compatible code; record any ported logic in `ATTRIBUTION.md`; never copy restricted UI/brand material).
- **Ported `xschem` Copyright Headers:** Files ported from `reference/xschem` must carry both the FerroSchem copyright notice and `Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)` under `SPDX-License-Identifier: GPL-3.0-or-later`.
- **Off-Repo Assets (`memory_bank/`):** Gitignored local directory tracking off-repo admin info (domain `ferroeda.org`, private repos, registries).
- **Checks:** `cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers`.
