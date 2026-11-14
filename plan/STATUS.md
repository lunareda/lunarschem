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
- **Architecture (`docs/03-architecture/01-command-engine-and-ai.md`):** Command-first engine (`Session::execute`), borrowing (`&mut self`, `&str`, `&Value`).

## Active Focus
- **Current Milestone:** **M1 — Canonical Core Model & Pluggable Format Codecs (`xschem` + `native` S-expressions)** (`crates/core`, `crates/format`).
- **Completed Milestones:**
  - M0 — Workspace scaffold, `xtask layers` check, `AGENTS.md` rules, and `docs/` learning handbook foundation.
  - ADR 0003 — Project renamed to **FerroSchem** under GitHub org `ferro-eda` (`https://github.com/ferro-eda/ferroschem`).

## Last Completed Slice
- **M1 — Teaching Phase 4A (Native S-Expression AST, Parser, and Formatter in `crates/format/src/native/s_exp.rs`):**
  - Created [`crates/format/src/native/s_exp.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs) and [`crates/format/src/native/mod.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/mod.rs) (exported as `pub mod native;` in `crates/format/src/lib.rs`).
  - Implemented recursive `enum SExp` (`Atom(String)` / `List(Vec<SExp>)`) with `as_atom`, `as_list`, `head_and_tail`, and `find_child` helpers, plus `is_bare_atom`, `write_quoted`, `write_atom`, `write_s_exp`, and `Display`.
  - Implemented `parse_s_exp` and `parse_s_exp_with_limits` supporting `; ...` comments, C-style escapes, UTF-8-safe cursor slicing, and full `ParseLimits` enforcement (`max_string_bytes`, `max_records`, `max_nesting_depth`), verified by unit tests.
  - Added [`docs/02-rust-for-ferroschem/07-recursive-asts-and-s-expressions.md`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/docs/02-rust-for-ferroschem/07-recursive-asts-and-s-expressions.md) and updated `docs/README.md`.

## Immediate Next Slice
- **M1 — Teaching Phase 4B (Native `.fsch` & `.fsym` Document Codec & Cross-Codec Round-Trip Tests in `crates/format/src/native/codec.rs`):**
  1. Translate canonical `Symbol`, `Schematic`, and `Document` values to/from S-expression trees (`write_symbol`, `write_schematic`, `write_document`, `parse_symbol`, `parse_schematic`, `parse_document`) with clean one-line-per-element formatting.
  2. Round-trip test `Document` conversions both within `format::native` and across codecs (`xschem -> core -> native -> core -> xschem`, including `xschem_library` samples).
  3. Update `docs/` and `plan/STATUS.md`.

## Key Context & Rules to Remember
- **No Auto-Commit:** Never run `git commit` or `git push` without explicit user approval in the current turn.
- **Reference repos (`reference/xschem` and `reference/solidcraft`):** Gitignored locally for study/porting; record any ported logic in `ATTRIBUTION.md`.
- **Off-Repo Assets (`memory_bank/`):** Gitignored local directory tracking off-repo admin info (domain `ferroeda.org`, private repos, registries).
- **Checks:** `cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers`.
