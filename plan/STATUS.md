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
  - `26-structural-diffs-and-review-before-apply.md`: Two-pass deterministic `DocumentDiff` matching, panic-free `get()`/`get_mut()` helpers, separating `revision()` vs. `document_revision()` for stale-proposal detection, dry-run validation with unconditional rollback, and shared atomic `execute_batch_steps` with `source: "ai"` staging.
  - `27-byoa-assistant-sans-io-and-secret-redaction.md`: `SecretString`/`HttpHeader` debug redaction, `SecretStore` + `ChatTransport` traits, OpenAI-compatible & Anthropic JSON wire adapters, tool allow-listing against self-approval, turn-level mutating batch coalescing, and Sans-I/O `StepState` stepping (`begin_user_turn` / `handle_http_response`).
  - `28-assistant-panel-and-inline-diff-review.md`: Clean 5-layer stack (`L3` headless adapters vs. `L4` UI frontends), strict `show_ai_features` gating, `PlatformRequest::Assistant*` intents, non-overlapping floating Assistant Panel + inline Proposal Diff review cards, and Tier 2 headless end-to-end Sans-I/O tests.
  - `29-desktop-http-keychain-and-web-fetch-bridge.md`: Non-blocking desktop `ureq` worker threads + RAII concurrency guards + `mpsc`/`request_repaint()` pumping, lazy OS keychain `KeyringSecretStore` (`keyring` v3) with trait-injected test isolation, `wasm32` `spawn_local` + `web_sys::fetch` with ephemeral session secrets, and loopback HTTP server end-to-end verification.
  - `30-wasm-browser-file-io-and-async-channels.md`: Progressive-enhancement browser file I/O (`#[wasm_bindgen(inline_js)]` File System Access API + `<input>`/`<a download>` fallback), opaque `u32` handle IDs with closed-tab pruning, pre-exported Save As, dual SPICE preview + `.cir` download, multi-file companion `.sym` registration, and `Ctrl/Cmd+S`/`O` browser shortcut interception.
  - `31-indexeddb-offline-storage-and-debounced-autosave.md`: Host-testable `WebStorageBackend` trait (`MemoryStorageBackend` + pure-Rust `web-sys` `IndexedDB` with leak-free scoped `Closure::once`), simulated-clock debounced auto-save with `request_repaint_after`, startup race safety, corrupt-record recovery, clickable `Recent` via `PlatformRequest::OpenRecent`, and strict ADR 0007 secret exclusion.
- **Architecture (`docs/03-architecture/01-command-engine-and-ai.md`):** Command-first engine (`Session::execute`), borrowing (`&mut self`, `&str`, `&Value`), M3 `net.list`/`net.inspect`/`netlist.spice` read commands, M4 `cmd.list`/`sel.*`/`edit.history.*`/schematic editing + atomic `edit.batch`, and M6 review-before-apply staging (`ai.config.*`, `ai.proposal.*`), `L3 crates/assistant`, `L4 ui-egui` Assistant Panel, and desktop/web host transports.

## Active Focus
- **Current Milestone:** **M7 — Full Web IDE (In Progress — Phases 1–2 Complete, Next: Phase 3 PWA Manifest, Service Worker, `beforeunload` Guard & `cargo xtask web`)**.
- **Completed Milestones & Accepted ADRs:**
  - M0 — Workspace scaffold, `xtask layers` check, `AGENTS.md` rules, and `docs/` learning handbook foundation.
  - ADR 0003 — Project renamed to **FerroSchem** under GitHub org `ferro-eda` (`https://github.com/ferro-eda/ferroschem`).
  - M1 — Canonical Core Domain Model & Pluggable Format Codecs (`xschem` ASCII + `native` `.fsch`/`.fsym` S-expressions) with library round-trip and cross-codec equivalence tests (`crates/core`, `crates/format`).
  - ADR 0004 — `L1 ferroschem-render` (`crates/render`), 3-tier visual verification loop (offscreen SVG/PNG via `tiny-skia` + `png`, headless `egui::Context` tests, early `apps/ferroschem-web` `wasm32` runner), and modern 3D CAD / studio-style EDA UI baseline (`plan/adr/0004-render-layer-visual-verification-and-ui-design.md`).
  - ADR 0005 — M4 editing commands, bounded snapshot history unifying undo/redo and timeline scrubbing, canonical `L2` selection, per-sheet hierarchy write-back, and unified 16×16 stroke icons + `Search commands [S]` (`plan/adr/0005-editing-commands-history-and-selection.md`).
  - ADR 0006 — M5 `crates/mcp` at layer `L3`, underscore MCP tool mapping (`sch_wire_add`), localhost control channel with `getrandom` bearer token + `mpsc` UI bridge, modularized CLI, and platform-abstracted file I/O (`plan/adr/0006-cli-mcp-control-channel-and-platform-io.md`).
  - ADR 0007 — M6 review-before-apply staging & structural diff in `L2 engine`, UI-independent `L3 crates/assistant` BYOA connector + tool loop, platform-abstracted `SecretStore` (OS keychain desktop-only), and `show_ai_features`-gated Assistant Panel (`plan/adr/0007-assistant-panel-and-review-before-apply.md`).
  - ADR 0008 — M7 Full Web IDE: progressive-enhancement File System Access API + fallback file I/O, `IndexedDB` offline persistence (strictly excluding API keys), PWA manifest + Service Worker, and `cargo xtask web` (`plan/adr/0008-full-web-ide-file-io-storage-and-pwa.md`).

## Last Completed Slice
- **M7 — Teaching Phase 2 (Offline `IndexedDB` Storage, Debounced Auto-Save & Clickable Recent Files):**
  - Added versioned persistence schema & backend trait in `apps/ferroschem-web/src/storage_schema.rs` (`WebStorageBackend`, `MemoryStorageBackend`, `WebStorageChannel`, `PersistedPreferences`/`PersistedWorkspace`/`PersistedSymbols`/`PersistedSavedDoc`), controller in `apps/ferroschem-web/src/storage.rs` (`WebStorageHost` with startup restore, simulated-clock debounced auto-save, corrupt-record recovery, bounded `MAX_SAVED_DOCS = 32` eviction, and 7 unit tests including ADR 0007 secret-boundary verification), and pure-Rust `web-sys` `IndexedDB` adapter in `apps/ferroschem-web/src/storage_wasm.rs`.
  - Upgraded Start/Home `Recent` list in `crates/ui-egui` (`RecentDocEntry`, clickable `home.recent.*` buttons, `PlatformRequest::OpenRecent { id }`, `TabSummary::revision`, `FerroSchemUi::replace_workspace_tabs`, and Tier 2 headless test) and wired `OpenRecent` in both `apps/ferroschem-desktop/src/platform_io.rs` and `apps/ferroschem-web/src/{bridge,lib}.rs`.
  - Added handbook chapter `docs/02-rust-for-ferroschem/31-indexeddb-offline-storage-and-debounced-autosave.md` and updated `docs/README.md`.
- **M7 — Teaching Phase 1 (ADR 0008 + Progressive-Enhancement Browser File I/O & Multi-File Companion Symbols, commit `a27dbb3`):**
  - Authored [`plan/adr/0008-full-web-ide-file-io-storage-and-pwa.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/plan/adr/0008-full-web-ide-file-io-storage-and-pwa.md) covering all four M7 phases.
  - Added host-testable [`apps/ferroschem-web/src/file_io.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/file_io.rs) (`WebFileIoHost`, `WebFileChannel`, `16 MiB` / `64`-file bounds, UTF-8 validate-before-mutate, companion `.sym`/`.fsym` session cache & registration, closed-tab handle pruning, and 8 host unit tests) and `wasm32` bindings [`apps/ferroschem-web/src/file_io_wasm.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/file_io_wasm.rs) (`#[wasm_bindgen(inline_js)]` File System Access API with automatic `<input type="file" multiple>` / `<a download>` fallback and silent `AbortError` handling).
  - Wired `WebFileIoHost` into [`apps/ferroschem-web/src/bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/bridge.rs) (`handle_web_platform_requests_with_hosts` fulfilling `OpenFileDialog`, `SaveFile`, `SaveFileAsDialog`, and dual preview + download `ExportSpiceDialog`) and [`apps/ferroschem-web/src/lib.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/src/lib.rs) (pumping async file events + multi-file drag-and-drop).
  - Updated [`apps/ferroschem-web/index.html`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-web/index.html) to intercept `Ctrl/Cmd+S` and `Ctrl/Cmd+O` via `preventDefault()` so browser modals do not hijack editor shortcuts.
  - Added handbook chapter [`docs/02-rust-for-ferroschem/30-wasm-browser-file-io-and-async-channels.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/30-wasm-browser-file-io-and-async-channels.md) and updated `docs/README.md`.
- **M6 — Teaching Phase 4 (Desktop Native HTTP + OS Keychain Wiring, Web `fetch` Bridge, and End-to-End Verification — Milestone M6 Complete, commit `f8992c0`):**
  - Added `apps/ferroschem-desktop/src/assistant_host.rs`, `apps/ferroschem-web/src/assistant_web.rs`, and full loopback E2E verification.
- **M6 — Teaching Phase 3 (Clean 5-Layer Stack `L0`–`L4` + `crates/ui-egui` Built-in Assistant Panel & Inline Proposal Diff Review, commit `34a6573`):**
  - Updated `xtask/src/main.rs` to 5 layers (`L0`–`L4`), built `crates/ui-egui/src/{assistant_panel,proposal_diff}.rs`, and added 4 Tier 2 headless UI tests.
- **M6 — Teaching Phase 2 (`crates/assistant` at Layer `L3`, commit `709d967`):**
  - Implemented `crates/assistant/src/{config,secrets,transport,protocol,controller}.rs` (`wasm32`-clean, zero UI deps).
- **M6 — Teaching Phase 1 (ADR 0007 + Review-Before-Apply Staging & Diff Engine in `L2 engine`, commit `594fe2d`):**
  - Authored `plan/adr/0007-assistant-panel-and-review-before-apply.md`, implemented `crates/engine/src/{diff.rs, review.rs}`, and added `ai.*` commands.

## Immediate Next Slice
- **M7 — Teaching Phase 3 (PWA Packaging, `beforeunload` Dirty Guard & `cargo xtask web`):**
  1. Ship `apps/ferroschem-web/manifest.webmanifest`, original FerroSchem SVG/PNG app icons, and a cache-versioned `sw.js` Service Worker precaching the app shell and WASM bundle while bypassing cross-origin BYOA assistant HTTP requests.
  2. Wire a `beforeunload` guard in `apps/ferroschem-web` that prompts only when any open tab has unsaved edits (`dirty`), and add a reproducible `cargo xtask web` build command staging all static PWA assets into `apps/ferroschem-web/dist/`.
- **M7 Roadmap (In Progress — per [ADR 0008](./adr/0008-full-web-ide-file-io-storage-and-pwa.md)):**
  - *Phase 1 (Done):* ADR 0008 + `apps/ferroschem-web/src/{file_io,file_io_wasm}.rs` (progressive File System Access API + `<input>`/`<a download>` fallback, multi-file companion `.sym` loading, dual SPICE preview + `.cir` download, `Ctrl/Cmd+S`/`O` interception, commit `a27dbb3`).
  - *Phase 2 (Done):* `apps/ferroschem-web/src/{storage_schema,storage,storage_wasm}.rs` (`IndexedDB` offline workspace/symbol/preference persistence, debounced auto-save, startup restore, corrupt-record recovery) + clickable `Recent` items via `PlatformRequest::OpenRecent` across `ui-egui`, desktop, and web.
  - *Phase 3 (Next):* PWA `manifest.webmanifest`, FerroSchem icons, cache-versioned `sw.js` Service Worker, `beforeunload` dirty guard, and `cargo xtask web`.
  - *Phase 4:* Web IDE copy polish, `window.ferroschem` storage/export hooks, and Tier 3 live browser verification across reload & offline mode.
- **M6 Roadmap (Complete):**
  - *Phase 1 (Done):* ADR 0007 + `crates/engine/src/{diff.rs, review.rs}` staging queue, structural diff, `ai.*` commands, and `edit.batch` AI-source routing (`594fe2d`).
  - *Phase 2 (Done):* `crates/assistant` (`L3`, `wasm32`-clean) with `ChatTransport`, `SecretStore`, OpenAI-compatible & Anthropic JSON protocol adapters, and Sans-I/O tool-calling controller (`709d967`).
  - *Phase 3 (Done):* Clean 5-layer stack (`L0`–`L4`), `crates/ui-egui` Assistant Panel, inline Proposal Diff review cards, `Review before apply` toggle, and Tier 2 headless UI tests (`34a6573`).
  - *Phase 4 (Done):* Desktop HTTP transport (`ureq`) + OS keychain (`keyring`) in `apps/ferroschem-desktop`, web `fetch` transport bridge + `window.ferroschem` assistant controls in `apps/ferroschem-web`, and full end-to-end verification.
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
