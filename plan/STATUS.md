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
- **Architecture (`docs/03-architecture/01-command-engine-and-ai.md`):** Command-first engine (`Session::execute`), borrowing (`&mut self`, `&str`, `&Value`), M3 `net.list`/`net.inspect`/`netlist.spice` read commands, and M4 `cmd.list`/`sel.*`/`edit.history.*`/schematic editing + atomic `edit.batch`.

## Active Focus
- **Current Milestone:** **M4 — Editing Commands, Undo/Redo, Selection** (Phase 3 complete; moving to Phase 4).
- **Completed Milestones & Accepted ADRs:**
  - M0 — Workspace scaffold, `xtask layers` check, `AGENTS.md` rules, and `docs/` learning handbook foundation.
  - ADR 0003 — Project renamed to **FerroSchem** under GitHub org `ferro-eda` (`https://github.com/ferro-eda/ferroschem`).
  - M1 — Canonical Core Domain Model & Pluggable Format Codecs (`xschem` ASCII + `native` `.fsch`/`.fsym` S-expressions) with library round-trip and cross-codec equivalence tests (`crates/core`, `crates/format`).
  - ADR 0004 — `L1 ferroschem-render` (`crates/render`), 3-tier visual verification loop (offscreen SVG/PNG via `tiny-skia` + `png`, headless `egui::Context` tests, early `apps/ferroschem-web` `wasm32` runner), and modern 3D CAD / studio-style EDA UI baseline (`plan/adr/0004-render-layer-visual-verification-and-ui-design.md`).
  - ADR 0005 — M4 editing commands, bounded snapshot history unifying undo/redo and timeline scrubbing, canonical `L2` selection, per-sheet hierarchy write-back, and unified 16×16 stroke icons + `Search commands [S]` (`plan/adr/0005-editing-commands-history-and-selection.md`).

## Last Completed Slice
- **M4 — Teaching Phase 3 (UI Selection, Undo/Redo, Live History, Inspector Editing, Unified Icons & Command Palette):**
  - Added [`crates/ui-egui/src/icons.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/icons.rs) implementing 31 unified 16×16 (`1.5px` stroke) Lucide + custom EDA vector icons and credited Lucide (`ISC`) in [`ATTRIBUTION.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/ATTRIBUTION.md).
  - Added [`crates/ui-egui/src/inspector.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/inspector.rs) for live property editing (`sch.prop.{set,remove}`), Rotate/Flip/Delete actions, and multi-selection summary, plus [`crates/ui-egui/src/command_palette.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/command_palette.rs) for `Search commands [S]` backed by `cmd.list`.
  - Replaced UI-local `Selection` and `HistorySnapshot` in [`crates/ui-egui/src/app.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/app.rs), [`crates/ui-egui/src/canvas.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/canvas.rs), [`crates/ui-egui/src/shell.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/shell.rs), [`crates/ui-egui/src/home.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/home.rs), and [`apps/ferroschem-web/src/bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs) with `L2` `Session::selection`, `Session::history()`, `Session::revision()` auto-refresh, `Shift+click`, directional marquee box selection, Top App Bar Undo/Redo (`Cmd/Ctrl+Z`, `Cmd/Ctrl+Shift+Z`), and `Home` New Blank Schematic.
  - Moved and expanded Tier 2 headless `egui::Context` tests into [`crates/ui-egui/tests/headless_ui.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/tests/headless_ui.rs), added [`docs/02-rust-for-ferroschem/20-ui-selection-history-icons-and-command-palette.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/20-ui-selection-history-icons-and-command-palette.md), and updated [`docs/README.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/README.md).

## Immediate Next Slice
- **M4 — Teaching Phase 4 (Interactive Canvas Tools & Tier 1/2/3 Visual Verification):**
  1. Add an `Edit` floating ribbon tab with `Select [Esc]`, `Wire [W]` (live Manhattan H/V rubber-band preview + `Space` elbow flip), `Place [I]` (library symbol picker + ghost preview + pre-place rotate/flip), and click-drag move committing one `edit.move` undo step on release.
  2. Verify with Tier 2 headless `egui::Context` pointer/key simulations, Tier 1 PNG render checks, and Tier 3 live `apps/ferroschem-web` (`wasm32`) inspection via Chrome DevTools MCP.
  3. Update `docs/` and `plan/STATUS.md`.
- **M4 Roadmap:**
  - *Phase 1 (Done):* Engine modularization, ADR 0005, core mutators/snap helpers, command registry (`cmd.list`), canonical `SelectionSet` (`sel.*`), bounded `History` (`edit.undo`, `edit.redo`, `edit.history.*`), and per-sheet hierarchy write-back.
  - *Phase 2 (Done):* Schematic editing commands (`sch.wire.*`, `sch.instance.*`, `sch.prop.*`, `edit.{delete,move,batch}`, `doc.{export,grid.set}`) with atomic grouping.
  - *Phase 3 (Done):* UI selection (`Shift+click`, marquee box), Top App Bar Undo/Redo, live `History` scrubber, `revision`-driven connectivity/SPICE refresh, Inspector editing, unified 16×16 stroke icons, and `Search commands [S]` palette.
  - *Phase 4 (Next):* Interactive canvas tools (`Edit` ribbon tab: `Select`, `Wire`, `Place`, drag-move) + Tier 1/2/3 (`wasm32` Chrome DevTools MCP) verification.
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
