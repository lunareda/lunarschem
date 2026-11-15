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
- **Rust (`docs/02-rust-for-ferroschem/`):**
  - `01-workspace-and-crates.md`: Cargo workspaces, library vs. binary crates, multi-file modules (`pub mod`, `crate::`, and `pub use` Facade re-exports), and strict `L0`–`L3` layering.
  - `02-structs-enums-and-errors.md`: `struct`, `#[derive]`, `Option<T>`, `#[must_use]`, `Result<T, E>`, `?`, and banning `unwrap()`.
  - `03-enums-and-collections.md`: Algebraic Data Types (`enum` variants carrying data: `LayerRole::Custom(u32)`, `PinDirection::Custom(String)`, `Document`), struct composition (`Graphics`), insertion-ordered `Properties` (`Vec<Property>`) vs. `HashMap`/`BTreeMap`, and `impl Into<String>`.
  - `04-strings-and-lexing.md`: Returning `(String, &str)` for zero-copy cursor slicing, UTF-8 safety with `.char_indices()` and `.len_utf8()`, `let Some(...) = ... else`, `matches!`, and `std::mem::take` in state machines.
  - `05-lifetimes-and-recursive-descent.md`: Struct lifetime annotations (`struct Cursor<'a>`), generic parsing with turbofish syntax (`.parse::<f64>()`), `.map_err(...)`, finite float checks, Rust 2024 `let`-chains, and recursive descent for `[...]` embedded symbols.
  - `06-string-building-and-round-trip-testing.md`: Zero-temp-string formatting with `std::fmt::Write` (`writeln!`), why `let _ = writeln!(...)` is panic-free on `String`, reconstructing `B 5` pins (`Pin::bounds()`) and `T` `layer=` attributes, and structural + idempotent round-trip testing.
  - `07-recursive-asts-and-s-expressions.md`: Recursive AST enums (`SExp::Atom` / `SExp::List(Vec<SExp>)`), slice pattern matching (`[Self::Atom(head), tail @ ..]`), `is_bare_atom` quoting rules, `Display` via shared `std::fmt::Write`, and limit-checked S-expression parsing.
  - `08-pattern-matching-ast-codecs.md`: Slice pattern matching to decode `SExp` trees (`parse_point_pair`, `parse_layer`, required clauses), shared multi-line/inline symbol emitters, format auto-detection, and the cross-codec round-trip law (`xschem -> core -> native -> core -> xschem`).
- **Architecture (`docs/03-architecture/01-command-engine-and-ai.md`):** Command-first engine (`Session::execute`), borrowing (`&mut self`, `&str`, `&Value`).

## Active Focus
- **Current Milestone:** **M2 — Read-Only `egui`/`wgpu` Schematic & Symbol Viewer** (`crates/render`, `crates/ui-egui`, `apps/ferroschem-desktop`, `apps/ferroschem-web`).
- **Completed Milestones & Accepted ADRs:**
  - M0 — Workspace scaffold, `xtask layers` check, `AGENTS.md` rules, and `docs/` learning handbook foundation.
  - ADR 0003 — Project renamed to **FerroSchem** under GitHub org `ferro-eda` (`https://github.com/ferro-eda/ferroschem`).
  - M1 — Canonical Core Domain Model & Pluggable Format Codecs (`xschem` ASCII + `native` `.fsch`/`.fsym` S-expressions) with library round-trip and cross-codec equivalence tests (`crates/core`, `crates/format`).
  - ADR 0004 — `L1 ferroschem-render` (`crates/render`), 3-tier visual verification loop (offscreen SVG/PNG via `tiny-skia` + `png`, headless `egui::Context` tests, early `apps/ferroschem-web` `wasm32` runner), and modern 3D CAD / studio-style EDA UI baseline (`plan/adr/0004-render-layer-visual-verification-and-ui-design.md`).

## Last Completed Slice
- **M1 — Teaching Phase 4B (Native `.fsch` & `.fsym` Parser, Writer & Cross-Codec Round-Trip Tests in `crates/format/src/native/{parser,writer}.rs`):**
  - Created [`crates/format/src/native/parser.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/parser.rs) and [`crates/format/src/native/writer.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/writer.rs) implementing `parse_symbol`, `parse_schematic`, `parse_document` (`*_with_limits`), and `write_symbol`, `write_schematic`, `write_document` with line-per-element formatting and inline `(embedded_sym ...)` support.
  - Re-exported `native::{parser, writer}` from [`crates/format/src/native/mod.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/mod.rs) and added `is_native_s_exp` auto-detection in top-level [`crates/format/src/lib.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/lib.rs).
  - Added right-sized file/module rule (~150–650 lines, split >700 lines) to [`AGENTS.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/AGENTS.md).
  - Verified native round-trips, `ParseLimits` / version / finite-float guards, and lossless cross-codec round-trips (`xschem -> core -> native -> core -> xschem`) across inline fixtures and real `xschem_library` files (`devices/res.sym`, `devices/capa.sym`, `devices/npn.sym`, `devices/vsource.sym`, `examples/Q1.sch`).
  - Added [`docs/02-rust-for-ferroschem/08-pattern-matching-ast-codecs.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/08-pattern-matching-ast-codecs.md) and updated `docs/README.md`.

## Immediate Next Slice
- **M2 — Teaching Phase 1 (`Camera2d`, `BoundingBox`, and `L1 ferroschem-render` Crate Setup in `crates/render`):**
  1. Add `crates/render` (`ferroschem-render`, `L1` depending only on `L0 core`) to `Cargo.toml` and update `xtask/src/layers.rs` so `cargo xtask layers` enforces `core -> render` cleanly.
  2. Implement `Camera2d` (world ↔ screen transforms, Y-axis orientation handling, cursor-anchored zoom, and fit-to-bounds within an arbitrary viewport rect) and `BoundingBox` over `core` primitives (`Symbol` / `Schematic`), with round-trip & invariant tests.
  3. Update `docs/` and `plan/STATUS.md`.
- **M2 Roadmap (per [ADR 0004](./adr/0004-render-layer-visual-verification-and-ui-design.md)):**
  - *Phase 1:* `crates/render` scaffold + `Camera2d` & `BoundingBox` + `xtask layers` update.
  - *Phase 2:* `LayerPalette`, `Scene2d`, pure-Rust SVG + PNG (`tiny-skia` + `png`) offscreen renderer + `view.render` / `ferroschem-cli render`.
  - *Phase 3:* Symbol resolution, orient/mirror matrix stack, `@prop` substitution, multi-sheet subcircuit lookup.
  - *Phase 4:* `crates/ui-egui` modern CAD-style shell (multi-theme tokens, Start/Home gallery, Top App Bar, Floating Ribbon, collapsible Left `Browser`, collapsible non-focus-stealing Right context `Inspector`, Bottom 2D Nav Pill + Read-Only `History` scrubber) + headless `egui::Context` tests.
  - *Phase 5:* `apps/ferroschem-desktop` + early read-only `apps/ferroschem-web` (`wasm32` `eframe` + `window.ferroschem`) verified live via Chrome DevTools MCP.

## Key Context & Rules to Remember
- **No Auto-Commit:** Never run `git commit` or `git push` without explicit user approval in the current turn.
- **Reference repos (`reference/xschem` and local reference repos in `reference/`):** Gitignored locally for study/porting (only permissively licensed architecture patterns or GPL-3.0-compatible code; record any ported logic in `ATTRIBUTION.md`; never copy restricted UI/brand material).
- **Ported `xschem` Copyright Headers:** Files ported from `reference/xschem` must carry both the FerroSchem copyright notice and `Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)` under `SPDX-License-Identifier: GPL-3.0-or-later` (add explicit `Copyright (C)` lines to `crates/format/src/xschem/*.rs` when next touching code).
- **Off-Repo Assets (`memory_bank/`):** Gitignored local directory tracking off-repo admin info (domain `ferroeda.org`, private repos, registries).
- **Checks:** `cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers`.
