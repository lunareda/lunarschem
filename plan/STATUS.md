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
  - `22-cli-modularization-and-headless-pipelines.md`: Splitting `apps/ferroschem-cli` into `pub(crate)` modules (`assets`, `render`, `netlist`, `export`, `exec`), bounded `Read::take` stdin/file reading, symbol preloading before `edit.batch`, and `impl Read` + `CARGO_BIN_EXE_*` integration testing.
  - `23-mcp-json-rpc-server-and-trait-backends.md`: Dynamic MCP tool projection (`sch.wire.add` ↔ `sch_wire_add`), JSON-RPC 2.0 requests vs. notifications, PNG `image` content blocks, `CommandBackend` trait abstraction, bounded `fill_buf` framing, and `L3` non-UI layering.
- **Architecture (`docs/03-architecture/01-command-engine-and-ai.md`):** Command-first engine (`Session::execute`), borrowing (`&mut self`, `&str`, `&Value`), M3 `net.list`/`net.inspect`/`netlist.spice` read commands, and M4 `cmd.list`/`sel.*`/`edit.history.*`/schematic editing + atomic `edit.batch`.

## Active Focus
- **Current Milestone:** **M5 — CLI + MCP Server + Control Channel** (**Phases 1–2 complete**; **Phase 3 next**).
- **Completed Milestones & Accepted ADRs:**
  - M0 — Workspace scaffold, `xtask layers` check, `AGENTS.md` rules, and `docs/` learning handbook foundation.
  - ADR 0003 — Project renamed to **FerroSchem** under GitHub org `ferro-eda` (`https://github.com/ferro-eda/ferroschem`).
  - M1 — Canonical Core Domain Model & Pluggable Format Codecs (`xschem` ASCII + `native` `.fsch`/`.fsym` S-expressions) with library round-trip and cross-codec equivalence tests (`crates/core`, `crates/format`).
  - ADR 0004 — `L1 ferroschem-render` (`crates/render`), 3-tier visual verification loop (offscreen SVG/PNG via `tiny-skia` + `png`, headless `egui::Context` tests, early `apps/ferroschem-web` `wasm32` runner), and modern 3D CAD / studio-style EDA UI baseline (`plan/adr/0004-render-layer-visual-verification-and-ui-design.md`).
  - ADR 0005 — M4 editing commands, bounded snapshot history unifying undo/redo and timeline scrubbing, canonical `L2` selection, per-sheet hierarchy write-back, and unified 16×16 stroke icons + `Search commands [S]` (`plan/adr/0005-editing-commands-history-and-selection.md`).
  - ADR 0006 — M5 `crates/mcp` at layer `L3`, underscore MCP tool mapping (`sch_wire_add`), localhost control channel with `getrandom` bearer token + `mpsc` UI bridge, modularized CLI, and platform-abstracted file I/O (`plan/adr/0006-cli-mcp-control-channel-and-platform-io.md`).

## Last Completed Slice
- **M5 — Teaching Phase 2 (MCP Server `crates/mcp` + `ferroschem-cli mcp`):**
  - Scaffolded [`crates/mcp`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/Cargo.toml) (`ferroschem-mcp`) at layer `L3` in [`Cargo.toml`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/Cargo.toml) and tightened [`xtask/src/main.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/xtask/src/main.rs) so `mcp` cannot depend on `ui-egui` or UI crates (`egui`/`eframe`/`winit`/`wgpu`/`rfd`).
  - Implemented [`crates/mcp/src/protocol.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/protocol.rs) (dynamic `command_catalog()` → MCP `tools/list` projection with underscore naming `sch.wire.add` ↔ `sch_wire_add`, bidirectional lookup, JSON-RPC helpers, and PNG `image` content blocks for `view.render`) and [`crates/mcp/src/server.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/server.rs) (`CommandBackend` trait, `McpServer<B>`, bounded `fill_buf` NDJSON loop).
  - Added [`apps/ferroschem-cli/src/mcp.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/src/mcp.rs) (`CliMcpBackend` with automatic `--lib` symbol/subcircuit autoloading) and wired `ferroschem-cli mcp` in [`apps/ferroschem-cli/src/main.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/src/main.rs).
  - Added end-to-end stdio JSON-RPC integration tests in [`apps/ferroschem-cli/tests/cli_m5_phase2_mcp.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/tests/cli_m5_phase2_mcp.rs) and handbook chapter [`docs/02-rust-for-ferroschem/23-mcp-json-rpc-server-and-trait-backends.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/23-mcp-json-rpc-server-and-trait-backends.md).

## Immediate Next Slice
- **M5 — Teaching Phase 3 (Localhost Control Channel & Live UI Bridge):**
  1. Add `crates/mcp/src/control.rs` (native-only): `ControlServer` bound to `127.0.0.1:0` with a 256-bit `getrandom` bearer token verified in constant time, `0o600` runtime discovery JSON (cleaned on drop), 4 MiB frame cap, `ControlClient`, and `RemoteBackend` implementing `CommandBackend`.
  2. Wire `ControlServer` into `apps/ferroschem-desktop` (`mpsc::SyncSender` + `egui::Context::request_repaint()` pumping requests on the UI thread) and add `ferroschem-cli connect` + `ferroschem-cli mcp --connect`.
- **M5 Roadmap:**
  - *Phase 1 (Done):* ADR 0006, CLI modularization (`assets`, `render`, `netlist`, `export`, `exec`), bounded stdin/file batches, and end-to-end CLI tests (`47b3b8a`).
  - *Phase 2 (Done):* `crates/mcp` JSON-RPC 2.0 server (`tools/list`, `tools/call`, PNG image blocks) + `ferroschem-cli mcp`.
  - *Phase 3 (Next):* Localhost TCP control channel (`127.0.0.1:0`, 256-bit `getrandom` token, `0o600` discovery file, `mpsc` UI bridge) + `ferroschem-desktop` & `ferroschem-cli connect` / `mcp --connect`.
  - *Phase 4:* Platform-abstracted file I/O (`PlatformRequest` + desktop `rfd`), UI `File` menu (`New`, `Open`, `Save`, `Save As`, `Export SPICE`), and multi-doc `WorkspaceTab` tabs (`wasm32`-clean).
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
