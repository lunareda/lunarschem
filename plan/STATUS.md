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
  - `24-localhost-control-channel-and-ui-bridge.md`: Loopback-only TCP (`127.0.0.1:0`), 256-bit `getrandom` token + constant-time compare, `0o600` discovery JSON, `mpsc::sync_channel` + `request_repaint()` UI bridge, and `ControlClient` implementing `CommandBackend`.
  - `25-multi-doc-tabs-and-platform-file-io.md`: Active-slot zipper (`TabSlot` + `std::mem::replace`) for zero-clone `WorkspaceTab` switching, `saved_cursor` dirty `*` tracking, `PlatformRequest` intent outbox, `FileDialogProvider` + `rfd` desktop wiring, and `wasm32`-clean web handling.
- **Architecture (`docs/03-architecture/01-command-engine-and-ai.md`):** Command-first engine (`Session::execute`), borrowing (`&mut self`, `&str`, `&Value`), M3 `net.list`/`net.inspect`/`netlist.spice` read commands, and M4 `cmd.list`/`sel.*`/`edit.history.*`/schematic editing + atomic `edit.batch`.

## Active Focus
- **Current Milestone:** **M5 — CLI + MCP Server + Control Channel (Complete)** → **M6 — Built-in Assistant Panel & Review-Before-Apply (Next)**.
- **Completed Milestones & Accepted ADRs:**
  - M0 — Workspace scaffold, `xtask layers` check, `AGENTS.md` rules, and `docs/` learning handbook foundation.
  - ADR 0003 — Project renamed to **FerroSchem** under GitHub org `ferro-eda` (`https://github.com/ferro-eda/ferroschem`).
  - M1 — Canonical Core Domain Model & Pluggable Format Codecs (`xschem` ASCII + `native` `.fsch`/`.fsym` S-expressions) with library round-trip and cross-codec equivalence tests (`crates/core`, `crates/format`).
  - ADR 0004 — `L1 ferroschem-render` (`crates/render`), 3-tier visual verification loop (offscreen SVG/PNG via `tiny-skia` + `png`, headless `egui::Context` tests, early `apps/ferroschem-web` `wasm32` runner), and modern 3D CAD / studio-style EDA UI baseline (`plan/adr/0004-render-layer-visual-verification-and-ui-design.md`).
  - ADR 0005 — M4 editing commands, bounded snapshot history unifying undo/redo and timeline scrubbing, canonical `L2` selection, per-sheet hierarchy write-back, and unified 16×16 stroke icons + `Search commands [S]` (`plan/adr/0005-editing-commands-history-and-selection.md`).
  - ADR 0006 — M5 `crates/mcp` at layer `L3`, underscore MCP tool mapping (`sch_wire_add`), localhost control channel with `getrandom` bearer token + `mpsc` UI bridge, modularized CLI, and platform-abstracted file I/O (`plan/adr/0006-cli-mcp-control-channel-and-platform-io.md`).

## Last Completed Slice
- **Pre-M6 QA Bugfix & Polish Pass (all 5 verified bugs from `memory_bank/QA-TEST-WASM.md` + web bridge polish):**
  - **§6.9 Layer visibility click & press-and-drag** (`crates/ui-egui/src/browser.rs`): fixed press-vs-`clicked()` double-toggle on mouse release and switched hover checks to `ui.rect_contains_pointer(resp.rect)` so both single clicks and cross-row press-and-drag sweeps work reliably.
  - **§6.4 Global toast visibility** (`crates/ui-egui/src/app.rs`): moved `show_error_toast` outside `show_workspace` so error/notice toasts render and dismiss cleanly on both `AppView::Home` and `AppView::Workspace` with text wrapping on narrow viewports.
  - **§6.7 SPICE preview card overlap** (`crates/ui-egui/src/shell.rs`, `crates/ui-egui/src/types.rs`): positioned `show_spice_preview_card` inside the live horizontal corridor between `browser_rect` and `inspector_rect` (below `ribbon_rect`, above `nav_pill_rect`) with a clean narrow-viewport fallback and recorded `spice_preview_rect` / `control_rects` on `ShellLayoutSnapshot`.
  - **§6.1 & §6.2 Responsive Home page & About copy** (`crates/ui-egui/src/home.rs`): added vertical `ScrollArea` on Home `CentralPanel`, replaced broken `horizontal_wrapped` around card frames with an explicit `available_width()`-driven responsive column grid, switched Shortcuts rows and Preferences pills to `horizontal_wrapped`, and updated the About page milestone label to M5.
  - **Web bridge polish** (`apps/ferroschem-web/src/bridge.rs`, `apps/ferroschem-web/src/lib.rs`, `apps/ferroschem-web/index.html`): exposed `hidden_layers`, `wire_elbow`, `toast_error`, `spice_preview_rect` in `WebStatusSnapshot` and added `window.ferroschem.lastResult()` so live QA can inspect `dispatch("execute", ...)` payloads; rebuilt `apps/ferroschem-web/dist/`.
  - Added Tier 2 multi-frame regression suite in [`crates/ui-egui/tests/ui_regressions.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/tests/ui_regressions.rs) and updated [`docs/02-rust-for-ferroschem/12-egui-immediate-mode-and-headless-ui-testing.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/12-egui-immediate-mode-and-headless-ui-testing.md).
- **M5 — Teaching Phase 4 (Platform File I/O, UI `File` Menu & Multi-Doc Tabs):**
  - Added [`crates/ui-egui/src/tabs.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/src/tabs.rs) (`WorkspaceTab`, `TabSummary`, active-slot `TabSlot` zipper, `PlatformRequest` intent queue, `infer_export_format`, `suggested_spice_name`) and wired Top App Bar `File` menu (`New`, `Open`, `Save`, `Save As`, `Export SPICE`, `Close Tab`), `IconId::Save`, multi-doc tab strip, shortcuts (`Cmd/Ctrl+N/O/S/W`, `Shift+Cmd/Ctrl+S`), and Tier 2 headless tests in [`crates/ui-egui/tests/tabs_and_file_io.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/ui-egui/tests/tabs_and_file_io.rs) (`d4c65ff`).
  - Added `rfd = "0.15"` strictly in [`apps/ferroschem-desktop/Cargo.toml`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/Cargo.toml) and implemented [`apps/ferroschem-desktop/src/platform_io.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/src/platform_io.rs) (`FileDialogProvider`, `NativeFileDialogs`, bounded 16 MiB UTF-8 reader, `process_platform_requests`, mock-dialog end-to-end test), wired into [`apps/ferroschem-desktop/src/main.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/src/main.rs).
  - Updated [`apps/ferroschem-web/src/bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs) and [`apps/ferroschem-web/src/lib.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/lib.rs) (`handle_web_platform_requests`, `tab_count`/`dirty` snapshot fields, dropped-file new-tab opening) and verified `wasm32-unknown-unknown` build.
  - Added handbook chapter [`docs/02-rust-for-ferroschem/25-multi-doc-tabs-and-platform-file-io.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/25-multi-doc-tabs-and-platform-file-io.md).

## Immediate Next Slice
- **M6 — Teaching Phase 1 (ADR 0007 + Review-Before-Apply Staging & Diff Engine in `L2 engine`):**
  1. Write `plan/adr/0007-assistant-panel-and-review-before-apply.md` covering bring-your-own-agent endpoints, keychain secret storage, master `show_ai_features` gating, and staged AI edit review.
  2. Add `ai.review_before_apply` staging queue, structural diff summary (added/removed/modified wires, instances, properties), and `ai.proposal.{stage,list,approve,reject}` commands in `crates/engine` so approved agent batches apply as one grouped undo step.
- **M5 Roadmap (Complete):**
  - *Phase 1 (Done):* ADR 0006, CLI modularization (`assets`, `render`, `netlist`, `export`, `exec`), bounded stdin/file batches, and end-to-end CLI tests (`47b3b8a`).
  - *Phase 2 (Done):* `crates/mcp` JSON-RPC 2.0 server (`tools/list`, `tools/call`, PNG image blocks) + `ferroschem-cli mcp` (`be6a421`).
  - *Phase 3 (Done):* Localhost TCP control channel (`127.0.0.1:0`, 256-bit `getrandom` token, `0o600` discovery file, `mpsc` UI bridge) + `ferroschem-desktop` & `ferroschem-cli connect` / `mcp --connect` (`1b10dd6`).
  - *Phase 4 (Done):* Platform-abstracted file I/O (`PlatformRequest` + desktop `rfd`), UI `File` menu (`New`, `Open`, `Save`, `Save As`, `Export SPICE`, `Close Tab`), multi-doc `WorkspaceTab` tabs, and `wasm32` verification.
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
