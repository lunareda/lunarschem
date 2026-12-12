# CLAUDE.md

Guide for Claude Code in this repository. The rules in `AGENTS.md` apply in full and win over
anything here; this file is the short map.

## Start here
1. Read `AGENTS.md` (rules: never crash, everything is a command, layering, tests, git).
2. Read `plan/STATUS.md` (active focus, known bugs, next slice), then the relevant part of
   `plan/execution-plan.md`, `plan/architecture.md` and, for UI work, `plan/ui-components-plan.md`.
3. Decisions live in `plan/adr/`. Add an ADR when a decision changes.
4. When a slice is done, update `plan/STATUS.md` and the handbook in `docs/`.

## What FerroSchem is
A pure-Rust, xschem-compatible schematic capture and netlisting app: native `.fsch`/`.fsym`
S-expression format, round-trip `.sch`/`.sym`, an egui UI, a wasm web build, a CLI, and an MCP
server so agents can do anything a person can. License GPL-3.0-or-later (SPDX header in every file).

## Layout (layers enforced by `cargo xtask layers`)
- L0 `crates/core`: data model (documents, symbols, geometry). Also L0: `crates/waveform`,
  `crates/files` (safe file replacement for the native hosts).
- L1 `crates/format` (xschem and native readers/writers), `crates/netlist`, `crates/render`;
  also `crates/sim`, `crates/script`.
- L2 `crates/engine`: `Session`, the command registry (`registry.rs`) and dispatch (`lib.rs`),
  history/undo, hierarchy (`sheet.rs`).
- L3 `crates/mcp`, `crates/assistant`: headless adapters over the engine.
- L4 `crates/ui-egui`: the UI (tabs, panels, ribbon, dialogs). Only this layer and the apps may
  use egui/eframe/winit/wgpu/rfd.
- Apps: `apps/ferroschem-desktop` (native, `rfd` file dialogs, `platform_io.rs`),
  `apps/ferroschem-web` (wasm32, browser storage and downloads), `apps/ferroschem-cli`.
- `xtask/`: `layers`, `brand-check`, `web`, `ngspice-wasm`. `python/`: Python package.
  `docs/`: the learning handbook. `plan/`: status, plans, ADRs.

## Commands
```sh
# full check before finishing any task
cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers && cargo xtask brand-check

cargo run -p ferroschem-desktop                    # desktop app
cargo run -p ferroschem-cli -- --help              # CLI
rustup target add wasm32-unknown-unknown           # once, for the web build
cargo xtask web --release                          # build and stage the web app in apps/ferroschem-web/dist
```
`crates/script` tests include files from `reference/xschem` (gitignored). Clone xschem there
before running the whole test suite; see `AGENTS.md` for how reference code may be used.

## Conventions that bite
- Every user-visible action is an engine command `<area>.<thing>[.<variant>]` with a JSON schema,
  an `is_enabled` rule in `registry.rs` and a test. UI, CLI, MCP and scripts all call
  `Session::execute(id, json)`. Programmatic calls never open dialogs.
- No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!` or `unsafe` outside
  tests. Use `Result` and `?`; treat file input as hostile (`get()`, caps, finite checks).
- File I/O goes through `PlatformRequest` from the UI; each app answers it (`finish_save`,
  `abandon_save`). Each subcircuit sheet is saved to its own file (ADR 0015).
- Tests are few and meaningful: 1 per bug fix, 3-6 per slice, in the existing file for the area.
  Never test colours, pixels, fonts or wording.
- Keep files roughly 150-650 lines; split along domain lines past 700.
- Never name a commercial tool anywhere that goes into the repo: code, comments, test names, Markdown
  (this file included) and commit messages. Describe the feature instead ("a commercial simulator's
  netlist format"). Open-source projects such as xschem, ngspice and Gruvbox are fine. File format keys
  that xschem itself uses stay as they are. `cargo xtask brand-check` catches some names, not all.
- Never commit, push or rewrite history without the user's approval in the current turn, and never
  commit `python/**/__pycache__`.
