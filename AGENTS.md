# FerroSchem — instructions for agents

FerroSchem is an open-source, pure-Rust schematic capture and netlisting application with its own
native S-expression format (`.fsch`/`.fsym`), full xschem (`.sch`/`.sym`) compatibility, a modern
egui/wgpu UI, a web build, and an AI-first design: anything a person can do, an agent can do.

License: **GPL-3.0-or-later**. Every source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`.
FerroSchem is an independent project, not affiliated with or endorsed by xschem or its author.

## Start & End of Every Session (Seamless Context Continuity)
`plan/` is our single source of truth across sessions for code and architecture. A gitignored `memory_bank/` holds private off-repo administrative context (domains, accounts, private companion repos).
1. **At the start of every session:** Read `plan/STATUS.md` (Developer Profile, Teaching Progress,
   Active Focus, Last Completed Slice, Immediate Next Slice, and Key Context), then the task in
   `plan/execution-plan.md` and the relevant `plan/architecture.md` section.
2. **Check the Developer Profile** in `plan/STATUS.md`. If it is missing or unset, **ask the
   developer** about their experience level with (a) Rust and (b) Schematic Capture / EDA tools
   before writing code, and record their answer in `plan/STATUS.md`.
3. **At the end of every Teaching Phase / task:** Update `plan/STATUS.md` with what was just
   completed, what concepts were added to `docs/`, and the exact next slice so a new session can
   resume at any moment with zero lost context.
4. Decisions live in `plan/adr/`. Add a new ADR for any decision that changes them.

## Git & Version Control (No Auto-Commit)
- **NEVER run `git commit`, `git push`, `git tag`, or any history-rewriting git command without the
  user's explicit approval in the current turn.**
- **No minor commits:** group related changes into one meaningful commit per finished item or
  phase step, rather than many small fixups. Never squash or rewrite history that is already pushed.
- You may run read-only git commands (`git status`, `git diff`, `git log`) freely to inspect state.
- When a teaching phase or slice is complete and checks pass, leave the changes in the working tree
  and ask the user if they would like to commit (or let them commit themselves).

## Teaching-First Development (No Black Boxes)
Developers on this project (including the lead author) may be learning Rust and schematic capture
concepts while building FerroSchem. **Never dump large black-box implementations.**
- **Work in Teaching Phases** for every task:
  1. **Concept & Mental Model:** Briefly explain the EDA/xschem concept we are tackling and the
     Rust pattern we will use to model it (and *why*).
  2. **Small, Idiomatic Code Slice:** Write one small, self-contained, testable slice of code with
     clear doc-comments explaining non-obvious Rust syntax or domain rules.
  3. **Walkthrough & Check-in:** Walk through the key lines, update the living handbook in `docs/`,
     and pause to let the developer review or ask questions before moving to the next slice.
- **Right-sized files and modules (no monoliths, no micro-fragmentation).** Keep each source file
  focused on one cohesive responsibility (aim for roughly 150–650 lines including tests; treat
  >700 lines as a signal to split along natural domain boundaries such as `parser.rs` /
  `writer.rs`). Avoid both extremes: do not combine distinct concerns into 1,000+ line files that
  are hard for humans and agents to navigate, and do not scatter a single concept across many tiny
  files.
- **`docs/` is a first-class deliverable.** Maintain `docs/` so any newcomer reading `docs/README.md`
  can learn:
  - `docs/01-eda-and-xschem/` — schematic capture, symbols, pins, wires, nets, netlisting, xschem format.
  - `docs/02-rust-for-ferroschem/` — Rust concepts taught directly through FerroSchem's own code.
  - `docs/03-architecture/` — layering, command engine, AI safety, rendering.
  - Link to repo files with relative paths (`../../Cargo.toml`), never absolute `file:///` links,
    so the links work in any clone and on the web.

## Reference material (`reference/`, gitignored, never committed)
- `reference/xschem` (GPL-2.0-or-later): **may be read and ported** (file formats, netlisting,
  label/bus expansion). Every ported area must be recorded in `ATTRIBUTION.md`, and ported source
  files must carry both the FerroSchem copyright line and
  `Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)` under
  the SPDX header.
- Other local reference repositories in `reference/` may be inspected only for permissively
  licensed (`MIT` / `Apache-2.0` / `BSD`) architectural conventions (workspace layout, command
  model, `xtask` checks). Never copy or imitate restricted UI kits, theme tokens, icons, artwork,
  or brand material from any reference project, and never use any other software's brand name in
  FerroSchem's UI themes, product branding, or design docs (except nominative references to supported
  file formats/tools such as `xschem` `.sch`/`.sym` compatibility and required open-source
  attribution in `ATTRIBUTION.md`).
- Do not pull in code from other projects unless its license is GPL-3.0-or-later compatible and
  it is recorded in `ATTRIBUTION.md`. Never copy code, icons, text or workflows from commercial
  EDA or CAD products.
- **No commercial EDA/CAD trademarks or brand names:** Never mention commercial or closed-source
  product names or trademarks anywhere that goes into the repository: source code, comments, test
  names, ADRs, plans, docs, Markdown files (including `CLAUDE.md`), UI and commit messages.
  Always use vendor-neutral engineering terms (e.g., "compiled behavioral models",
  "Verilog-A / OSDI", "XSPICE code models"). Only nominative references to open-source tools and
  formats that FerroSchem directly integrates or parses (e.g., `xschem`, `ngspice`, `Magic`,
  `KLayout`, `Netgen`, `OpenVAF`, `KiCad`, `EDIF`, and literal `.sch` format record keys) are
  allowed. Enforced by `cargo xtask brand-check`, which knows a list of names, not every one, so
  read what you write too. Run it before every commit, check the message with
  `cargo xtask brand-check --message <file>`, and check commits before a push with
  `cargo xtask brand-check --commits <range>`. Never commit anything that fails. A line holding
  an xschem file format key that happens to be a product name carries
  `// brand-check: allow (xschem format key)`; nothing else may use that marker.

## Never crash
A crash loses a user's design. This outranks feature work.
- No `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!`, `unreachable!` in non-test code;
  no `unsafe` (`unsafe_code = "forbid"`). Every production crate root carries the matching
  `#![deny(clippy::...)]`.
- Errors are `Result<T, E>` with `?`. An unfinished feature returns `not supported yet: ...`.
- Input-derived numbers and files are hostile: `get()` not `[i]`, finite checks, size and loop caps.
- Every crash fix lands with a regression test in the existing test file for its area.

## Non-negotiables
- **Everything is a command.** User-visible behaviour is a command in `crates/engine` with our own
  dotted lower-case id `<area>.<thing>[.<variant>]` (e.g. `sch.wire.add`), a JSON parameter schema,
  an `enabled` rule and tests. UI, CLI, MCP, scripts and the assistant all call the same commands.
- **Programmatic calls never open dialogs.** `Session::execute` takes JSON and returns JSON.
- **AI edits are safe.** An agent's edits are one grouped undo step. A **review-before-apply** mode
  (user setting) shows the pending edit as a diff and waits for approval. Agents also get
  read commands (list instances, net connectivity, ERC, render/screenshot) so they can verify.
- **Bring your own agent.** The assistant connects to agents/endpoints the user already has; it
  bundles no model and no key. API keys go in the system keychain. A master "Show AI features"
  switch removes all AI UI and starts nothing when off.
- **Web is first-class.** `core`, `format`, `netlist`, `engine` compile to
  `wasm32-unknown-unknown`: no threads, filesystem or process spawning there; platform services sit
  behind traits.
- **Cross-platform & mobile PWA UI.** Every UI and feature change must account for **Desktop**
  (macOS, Linux, Windows), **Web/WASM**, and **Mobile PWA** (`SizeClass::Phone` in both portrait
  and landscape, narrow viewports, and touch input):
  - Every panel must define explicit phone behaviour (`phone_placement` and `SIDE_SHEETS` or
    `FullTab` in `crates/ui-egui/src/shell/phone.rs`).
  - Overlays, menus, and forms must fit narrow screens, stay clear of `keyboard_inset`, and keep
    essential actions reachable without hover, right-click, or keyboard-only shortcuts.
  - Verify non-trivial UI changes on both desktop and mobile viewports (tests and live WASM QA).
- **Layering** is enforced by `cargo xtask layers`: L0 `core` → L1 `format`, `netlist`, `render` →
  L2 `engine` → L3 `mcp`, `assistant` (headless adapters) → L4 `ui-egui` → apps. Nothing below L4
  depends on egui/eframe/winit/wgpu/rfd. The UI crate is swappable.
- **Compatibility first.** `.sch`/`.sym` files written by xschem must round-trip; netlists are
  diffed against xschem output in tests.
- **Dependencies** must be GPL-3.0-or-later compatible (MIT/Apache-2.0/BSD/MPL). Never add
  GPL-2.0-only, proprietary or non-commercial code. Check with `cargo deny` once configured.

## Tests: few and meaningful (strict)
Every test is code someone has to maintain. This applies to all agents, including test agents, and
overrides any brief that asks for more.
- **Add a test only if it** protects user data, prevents a crash, guards a bug that really happened,
  or checks the main behaviour of a feature, command, file format or netlist.
- **Never test** exact colours, contrast, fades, fonts, pixel positions, spacing, icons, tooltips or
  wording. Check looks with a screenshot or by eye.
- **No sweeps** over window sizes, font sizes, themes or toolbar menus. One normal and one small window
  are enough, and only where the layout itself is the feature.
- **No unrealistic cases** (a 240 px high window, a font size no setting allows) and no tests of
  private details or of what `egui` does. Hostile files and input from outside are realistic.
- **One behaviour, one test.** Search the existing tests first and extend one where possible. Do not
  repeat a unit test at UI level.
- **Budget:** normally 3-6 new tests per slice, 1 per bug fix, in the existing test file for the area.
  More tests or a new test file need a reason in the report. Coverage is not a goal.
- A change that only affects looks needs no new test. Remove tests that a change makes pointless.
- These rules never justify deleting, ignoring or weakening a test because it fails.

## UI components
- UI code in `crates/ui-egui` builds on `components/` (panels, dialogs, toasts, menus, `Segmented`,
  `SearchBox`, `Select`, `SelectList`, `Form`, `Section`, `CodeView`, badges) and theme tokens from
  `style/`. Do not add raw `egui::Window`, `egui::Area` or hard-coded colours elsewhere;
  `cargo xtask ui-components` fails on them. The canvas and the waveform plot painter are allowed;
  any other exception carries `// ui-components: allow: <reason>`. Keep existing control ids when
  moving a widget onto a component. See handbook chapter 67.

## Checks before finishing a task
`cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers && cargo xtask brand-check && cargo xtask ui-components`
