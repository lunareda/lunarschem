# CLAUDE.md

Guide for Claude Code in this repository. `AGENTS.md` is the source of truth and wins over anything
here; this file restates its rules briefly and adds a map of the code. Keep the two in step: when
`AGENTS.md` changes, change this file in the same commit.

## Every session
1. Read `AGENTS.md`, then `plan/STATUS.md` (Developer Profile, Teaching Progress, Active Focus,
   Last Completed Slice, Immediate Next Slice, Key Context), then the task in
   `plan/execution-plan.md`, the relevant part of `plan/architecture.md` and, for UI work,
   `plan/ui-components-plan.md`.
2. If the Developer Profile in `plan/STATUS.md` is missing, ask the developer how much they know
   of Rust and of schematic capture before writing code, and record the answer there.
3. At the end of every phase or task, update `plan/STATUS.md` (what was done, the exact next
   slice) so a new session can resume with no lost context.
4. Decisions live in `plan/adr/`. Add an ADR for any decision that changes them.

## Git
- Never run `git commit`, `git push`, `git tag` or anything that rewrites history without the
  user's explicit approval in the current turn. Read-only git commands are always fine.
- When a slice is done and the checks pass, leave the changes and ask whether to commit.
- Before every commit, run `cargo xtask brand-check` and check the message with
  `cargo xtask brand-check --message <file>`; before a push, run
  `cargo xtask brand-check --commits <range>`. Never commit anything that fails.
- No minor commits: group related changes into one meaningful commit per finished item or phase
  step, and push after each. Never squash or rewrite what is already pushed.
- Never commit `python/**/__pycache__`.

## No commercial names
Never name a commercial or closed-source product anywhere that goes into the repository: code,
comments, test names, ADRs, plans, docs, Markdown (this file included), UI and commit messages.
Describe the feature instead ("compiled behavioral models", "a commercial simulator's netlist
format"). Open-source tools and formats that FerroSchem integrates or parses are fine (xschem,
ngspice, Magic, KLayout, Netgen, OpenVAF, KiCad, EDIF, Gruvbox). The brand check knows a list of
names, not every one, so read what you write too. Only a line holding an xschem file format key
that happens to be a product name may carry `// brand-check: allow (xschem format key)`.

## Development style
Teaching Phases are deprecated. Work cohesively end-to-end without per-slice pauses; `docs/` is
frozen for a separate consolidation pass (link repo files with relative paths, never `file:///`).
Keep files roughly 150-650 lines including tests; split along domain lines past 700, and do not
scatter one concept over many tiny files.

## What FerroSchem is
A pure-Rust, xschem-compatible schematic capture and netlisting app: native `.fsch`/`.fsym`
S-expression format, round-trip `.sch`/`.sym`, an egui UI, a wasm web build, a CLI, and an MCP
server so agents can do anything a person can. License GPL-3.0-or-later: every source file starts
with `SPDX-License-Identifier: GPL-3.0-or-later`. Not affiliated with xschem or its author.

## Layout (layers enforced by `cargo xtask layers`)
- L0 `crates/core`: data model (documents, symbols, geometry). Also L0:
  `crates/files` (safe file replacement for the native hosts).
- L1 `crates/format` (xschem and native readers/writers), `crates/netlist`, `crates/render`;
  also `crates/sim`, `crates/script`, `crates/verify` (DRC, LVS and extraction runs), `crates/hdl` (Verilog and VHDL headers and digital runs),
  `crates/update` (signed update manifests and installing app updates, ADR 0036; used by the desktop app).
- L2 `crates/engine`: `Session`, the command registry (`commands/registry.rs`) and dispatch
  (`lib.rs`), history/undo, hierarchy (`documents/sheet.rs`), requests for the app such as a layout
  reset (`commands/host.rs`).
- L3 `crates/mcp`, `crates/assistant`: headless adapters over the engine.
- FerroWave (`ferro-eda/ferrowave`, its own repository) provides the waveform dataset
  (`ferrowave`), the SPICE `.raw` reader (`ferrowave-raw`) and the viewer widget (`ferrowave-egui`)
  as git dependencies pinned to a tag. Any layer may use the first two; only L4 may use the widget.
- FerroLayout (`ferro-eda/ferrolayout`, its own repository) provides the layout readers and
  analyses (`ferrolayout`) and the viewer widget (`ferrolayout-egui`), pinned to a tag the same
  way. Any layer may use the first; only L4 may use the widget.
- L4 `crates/ui-egui`: the UI (tabs, panels, ribbon, dialogs). Only this layer and the apps may
  use egui/eframe/winit/wgpu/rfd. The UI crate is swappable.
- Apps: `apps/ferroschem-desktop` (native, `rfd` file dialogs, `platform_io.rs`),
  `apps/ferroschem-web` (wasm32, browser storage and downloads), `apps/ferroschem-cli`.
- `xtask/`: `layers`, `brand-check`, `ui-components`, `web`, `ngspice-wasm`, `icons`, `update-keygen`, `update-manifest`. `python/`: Python package.
  `docs/`: the learning handbook. `plan/`: status, plans, ADRs.

## Commands
```sh
# full check before finishing any task
cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers && cargo xtask brand-check && cargo xtask ui-components

cargo xtask brand-check --message .git/COMMIT_EDITMSG   # a commit message
cargo xtask brand-check --commits origin/main..HEAD     # commits about to be pushed
cargo run -p ferroschem-desktop                    # desktop app
cargo run -p ferroschem-cli -- --help              # CLI
rustup target add wasm32-unknown-unknown           # once, for the web build
cargo xtask web --release                          # build and stage the web app in apps/ferroschem-web/dist
```
`crates/script` tests include files from `reference/xschem` (gitignored). Clone xschem there
before running the whole test suite.

## Reference code and dependencies
- `reference/` is gitignored and never committed. `reference/xschem` (GPL-2.0-or-later) may be read
  and ported; record every ported area in `ATTRIBUTION.md`, and give ported files the FerroSchem
  copyright line and `Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers
  (GPL-2.0-or-later)` under the SPDX header.
- Other reference repositories: only permissively licensed architectural conventions. Never copy
  UI kits, theme tokens, icons, artwork or brand material, and never copy code, icons, text or
  workflows from commercial products.
- Dependencies must be GPL-3.0-or-later compatible (MIT, Apache-2.0, BSD, MPL). Never add
  GPL-2.0-only, proprietary or non-commercial code. Code from other projects is recorded in
  `ATTRIBUTION.md`.

## Never crash
A crash loses a user's design and outranks feature work.
- No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!` in non-test code; no
  `unsafe` (`unsafe_code = "forbid"`). Every production crate root carries the matching
  `#![deny(clippy::...)]`.
- Errors are `Result` with `?`. An unfinished feature returns `not supported yet: ...`.
- Input-derived numbers and files are hostile: `get()` not `[i]`, finite checks, size and loop caps.
- Every crash fix lands with a regression test in the existing test file for its area.

## Non-negotiables
- Everything is a command: an engine command `<area>.<thing>[.<variant>]` with a JSON schema, an
  `is_enabled` rule in `commands/registry.rs` and a test. UI, CLI, MCP, scripts and the assistant
  all call `Session::execute(id, json)`, which never opens a dialog.
- AI edits are one grouped undo step; review-before-apply shows the edit as a diff and waits.
  Agents get read commands (instances, nets, ERC, render) to verify their work.
- Bring your own agent: no bundled model or key; keys go in the system keychain; the "Show AI
  features" switch removes all AI UI and starts nothing when off.
- Web is first-class: `core`, `format`, `netlist`, `engine` build for `wasm32-unknown-unknown` with
  no threads, filesystem or processes; platform services sit behind traits. File I/O goes through
  `PlatformRequest` from the UI and each app answers it. Each subcircuit sheet is saved to its own
  file (ADR 0015).
- Cross-platform & mobile PWA UI: every UI and feature change must support **Desktop** (macOS,
  Linux, Windows), **Web/WASM**, and **Mobile PWA** (`SizeClass::Phone` portrait/landscape and touch
  input) — wire panels into `phone.rs`, keep overlays/forms fitting narrow screens above
  `keyboard_inset` without keyboard-only or right-click-only gates, and verify on mobile viewports.
- Compatibility first: xschem `.sch`/`.sym` files round-trip, and netlists are diffed against
  xschem output in tests.

## UI components
- In `crates/ui-egui`, build on `components/` and theme tokens from `style/`; no raw `egui::Window`,
  `egui::Area` or hard-coded colours elsewhere (`cargo xtask ui-components` fails on them). The
  canvas and waveform plot painter are allowed; other exceptions carry
  `// ui-components: allow: <reason>`. Keep control ids when moving a widget onto a component.

## Tests: few and meaningful
- Add a test only if it protects user data, prevents a crash, guards a bug that really happened,
  or checks the main behaviour of a feature, command, file format or netlist.
- Never test colours, contrast, fonts, pixel positions, spacing, icons, tooltips or wording. No
  sweeps over window sizes, fonts or themes, no unrealistic cases, no tests of private details or
  of what egui does.
- One behaviour, one test: extend an existing test where possible. Normally 3-6 new tests per
  slice, 1 per bug fix, in the existing file for the area; more need a reason in the report.
- Remove tests a change makes pointless. Never delete, ignore or weaken a test because it fails.
