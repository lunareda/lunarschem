# Welcome to the FerroSchem Handbook

This `docs/` folder is written for **humans learning Rust, Electronic Design Automation (EDA), and FerroSchem at the same time**. You do not need prior experience with Rust or schematic capture internals to feel at home here.

Every time we build a feature in FerroSchem, we update this handbook using **real code from our repository** so nothing in the codebase ever feels like a black box.

---

## Reading Order

### Part 1: EDA & Xschem Concepts (`01-eda-and-xschem/`)
Learn how schematic capture tools actually work under the hood.
1. [What is Schematic Capture?](./01-eda-and-xschem/01-what-is-schematic-capture.md) — Drawings vs. circuits, symbols vs. instances, wires vs. nets, and what a netlister does.
2. [The Xschem `.sch` & `.sym` File Format](./01-eda-and-xschem/02-xschem-file-format.md) — How xschem stores schematics and symbols as plain ASCII records (`v`, `K`, `L`, `B`, `A`, `P`, `T`, `N`, `C`).
3. [Connectivity Extraction and Netlisting](./01-eda-and-xschem/03-connectivity-and-netlisting.md) — Physical wire/pin touching, isolated `X`-crossings, virtual labels, globals, ports, bus taps, and flat/hierarchical SPICE netlisting.

### Part 2: Rust for FerroSchem (`02-rust-for-ferroschem/`)
Learn Rust step-by-step through the exact patterns used in this repo.
1. [Workspaces, Crates, and Layering](./02-rust-for-ferroschem/01-workspace-and-crates.md) — How a multi-crate Rust project is organized and why we enforce strict layers (`L0` to `L3`).
2. [Structs, Enums, and Error Handling](./02-rust-for-ferroschem/02-structs-enums-and-errors.md) — How our scaffold models data (`struct`, `enum`, `Option`, `Result`) and why we ban `unwrap()`.
3. [Enums, Struct Composition, and Insertion-Ordered `Properties`](./02-rust-for-ferroschem/03-enums-and-collections.md) — How we model semantic layers, pins, and order-preserving property maps in `ferroschem-core`.
4. [String Slices, `char_indices()`, and State-Machine Lexing](./02-rust-for-ferroschem/04-strings-and-lexing.md) — How `ferroschem-format` lexes `{...}` strings and `key=value` properties without copying or panicking.
5. [Lifetimes (`'a`), Turbofish Parsing (`.parse::<T>()`), and Recursive Descent](./02-rust-for-ferroschem/05-lifetimes-and-recursive-descent.md) — How `parser.rs` parses xschem `.sym` and `.sch` records into canonical `ferroschem-core` types.
6. [In-Memory Formatting (`std::fmt::Write`) and Round-Trip Laws](./02-rust-for-ferroschem/06-string-building-and-round-trip-testing.md) — How `writer.rs` serializes canonical types back to `.sym`/`.sch` and verifies round-trip idempotence.
7. [Recursive ASTs, Slice Patterns, and S-Expressions](./02-rust-for-ferroschem/07-recursive-asts-and-s-expressions.md) — How `format::native::s_exp` models recursive syntax trees with `enum SExp`, parses safely under `ParseLimits`, and formats bare vs. quoted atoms.
8. [Pattern Matching AST Codecs and Cross-Format Equivalence](./02-rust-for-ferroschem/08-pattern-matching-ast-codecs.md) — How `format::native::{parser, writer}` maps `SExp` trees to/from `ferroschem-core`, shares multi-line/inline formatters, and proves lossless cross-codec round-trips against `xschem_library`.
9. [Traits (`HasBounds`), `Option<BoundingBox>`, and 2D Camera Math](./02-rust-for-ferroschem/09-traits-and-2d-camera-math.md) — How `crates/render` (`L1 ferroschem-render`) computes tight bounding boxes across `ferroschem-core` types and maps world ↔ screen coordinates with `Camera2d`.
10. [Scene Display Lists (`Scene2d`) and Dual SVG/PNG Offscreen Rendering](./02-rust-for-ferroschem/10-scene-display-lists-and-offscreen-rendering.md) — How `LayerPalette`, `Scene2d`, `svg::render_svg`, `raster::render_png` (`tiny-skia` + `stroke_font`), `view.render`, and `ferroschem-cli render` form Tier 1 visual verification.
11. [Symbol Resolution, `D4` Matrix Stacks, `@prop` Templates & Multi-Sheet Hierarchy](./02-rust-for-ferroschem/11-symbol-resolution-transforms-and-templates.md) — How `Transform2d`/`TransformStack`, `expand_template`, `SymbolResolver`/`MemoryLibrary`, and `hier.descend`/`hier.ascend` render complete multi-sheet xschem schematics.
12. [Immediate-Mode UI (`egui`) and Headless UI Verification](./02-rust-for-ferroschem/12-egui-immediate-mode-and-headless-ui-testing.md) — How `crates/ui-egui` decouples `UiTheme` from `LayerPalette`, renders floating CAD cards over a full-bleed `Scene2d` canvas with unoccluded `Fit`, and verifies behavior headlessly via `egui::Context::run`.
13. [Cross-Platform `eframe` Runners (`desktop` + `wasm32`) and Tier 3 Live Verification](./02-rust-for-ferroschem/13-cross-platform-eframe-desktop-and-wasm-runners.md) — How thin native desktop (`apps/ferroschem-desktop`) and `wasm32` WebAssembly (`apps/ferroschem-web`) runners share `FerroSchemUi` and verify real browser WebGL2 frames via `window.ferroschem` and Chrome DevTools MCP.
14. [Union-Find (`DisjointSet`), Hostile-Float Geometry, and Layer Promotion](./02-rust-for-ferroschem/14-union-find-and-connectivity-extraction.md) — How `crates/netlist` extracts deterministic connectivity graphs using iterative path-halving `DisjointSet`, sweep-line geometry pruning, and `L0 core` shared resolver/transform primitives.
15. [Recursive-Descent Bus Expansion and `bus_tap` Propagation](./02-rust-for-ferroschem/15-recursive-descent-bus-expansion.md) — How `crates/netlist/src/bus.rs` parses xschem bus syntax under `MAX_BUS_WIDTH`/`MAX_BUS_DEPTH` caps and resolves `bus_tap` slices via bounded fixed-point iteration.
16. [SPICE Format Expansion, Zero-Panic Emission, and Subcircuit Recursion](./02-rust-for-ferroschem/16-spice-format-expansion-and-subcircuit-recursion.md) — How `crates/netlist` expands `@name`/`@pinlist`/`@savecurrent`, emits `.global`/`.subckt`/`.ends`, and guards against cyclic subcircuits.
17. [Thin Command Adapters: `L2` Engine Errors, CLI Subcommands, and Decoupled `ui-egui`](./02-rust-for-ferroschem/17-command-adapters-cli-and-inspector.md) — How `net.list`, `net.inspect`, and `netlist.spice` bridge `L1 netlist` into `ferroschem-cli` and `ui-egui` via `Session::execute`.
18. [Command Registry, Canonical Selection, and Bounded History](./02-rust-for-ferroschem/18-command-registry-selection-and-bounded-history.md) — How `crates/engine` structures `cmd.list`, `SelectionSet` (`sel.*`), bounded `History` snapshots (`edit.undo`/`edit.redo`/`edit.history.*`), and per-sheet hierarchy write-back.
19. [Schematic Editing, Wire Routing, and Atomic Batches](./02-rust-for-ferroschem/19-schematic-editing-routing-and-atomic-batches.md) — How `sch.wire.*`, `sch.instance.*`, `sch.prop.*`, and `edit.batch` implement Manhattan routing, T-junction splitting, `template=` seeding, D4 mirroring, and atomic grouped undo rollback.
20. [UI Selection, Live History, Unified Stroke Icons, and Command Palette](./02-rust-for-ferroschem/20-ui-selection-history-icons-and-command-palette.md) — How `crates/ui-egui` syncs with `Session::revision()`, paints unified 16×16 stroke icons, edits properties safely via draft buffers, and runs `Search commands [S]` from `cmd.list`.
21. [Interactive Canvas Tools and UI Modularization](./02-rust-for-ferroschem/21-interactive-canvas-tools-and-ui-modularization.md) — How `Select`, `Wire [W]`, `Place [I]`, and drag-move render transient `L3` ghosts, commit single `L2` undo steps, and keep `ui-egui` modular.
22. [CLI Modularization and Headless Verification Pipelines](./02-rust-for-ferroschem/22-cli-modularization-and-headless-pipelines.md) — How `apps/ferroschem-cli` splits into focused modules, caps stdin/file reads with `Read::take`, preloads symbols, and runs atomic `exec`/`export` pipelines.
23. [MCP JSON-RPC 2.0 Server and Trait-Abstracted Backends](./02-rust-for-ferroschem/23-mcp-json-rpc-server-and-trait-backends.md) — How `crates/mcp` projects `command_catalog()` into MCP tools over `BufRead`/`Write`, emits PNG `image` blocks, and stays `wasm32`-clean at layer `L3`.
24. [Localhost Control Channel and Lock-Free UI Bridge](./02-rust-for-ferroschem/24-localhost-control-channel-and-ui-bridge.md) — How `127.0.0.1:0`, 256-bit `getrandom` tokens, `0o600` discovery files, and `mpsc` + `request_repaint()` drive live desktop sessions safely.
25. [Multi-Document Tabs (`WorkspaceTab`) and Platform-Abstracted File I/O](./02-rust-for-ferroschem/25-multi-doc-tabs-and-platform-file-io.md) — How the active-slot zipper (`TabSlot` + `std::mem::replace`), `PlatformRequest` intent queue, and `FileDialogProvider` keep `L3 ui-egui` `wasm32`-clean while wiring native `rfd` dialogs strictly in `apps/ferroschem-desktop`.
26. [Structural Diffs, Dry-Run Validation, and Review-Before-Apply](./02-rust-for-ferroschem/26-structural-diffs-and-review-before-apply.md) — How `crates/engine/src/{diff.rs, review.rs}` computes two-pass deterministic `DocumentDiff`s, separates `revision()` from `document_revision()`, dry-runs staged AI proposals, and applies approved batches as one grouped undo step.
27. [BYOA Assistant Connectors, Sans-I/O State Machines, and Secret Redaction](./02-rust-for-ferroschem/27-byoa-assistant-sans-io-and-secret-redaction.md) — How `crates/assistant` (`L3`, `wasm32`-clean) keeps API keys redacted via `SecretString`/`SecretStore`, adapts OpenAI-compatible and Anthropic wire formats, blocks self-approval, coalesces mutating tool turns, and steps non-blockingly via `StepState`.

### Part 3: FerroSchem Architecture (`03-architecture/`)
Learn how FerroSchem's engine, UI, and AI assistant fit together.
1. [The Command Engine & AI-First Design](./03-architecture/01-command-engine-and-ai.md) — Why "everything is a command" lets the UI, CLI, and AI agents share the exact same brain.
