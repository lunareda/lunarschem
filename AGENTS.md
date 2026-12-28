# LunarSchem — instructions for agents

LunarSchem is an open-source, pure-Rust schematic capture and netlisting application with its own
native S-expression format (`.lsch`/`.lsym`), full xschem (`.sch`/`.sym`) compatibility, a modern
egui/wgpu UI, a web build, and an AI-first design: anything a person can do, an agent can do.

License: **GPL-3.0-or-later**. Every source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`.
LunarSchem is an independent project, not affiliated with or endorsed by the xschem project.

## Start & End of Every Session
`plan/` is the single source of truth across sessions for code and architecture. `HISTORY.md`
records how the project got here before the public repository; it is not edited.
1. **At the start of every session:** read `plan/STATUS.md` (Active Focus, Last Completed Slice,
   Immediate Next Slices, Key Context), then the task in `plan/execution-plan.md`, the relevant
   part of `plan/architecture.md` and, for UI work, `plan/ui-components-plan.md`.
2. **At the end of every phase or task:** update `plan/STATUS.md` with what was just completed
   and the exact next slice, so a new session can resume with no lost context.
3. Decisions live in `plan/adr/`. Add a new ADR for any decision that changes them.

## PDK results are public
The docs site page `reference/pdk-compatibility` (still to be written) says what works with each PDK and what
does not.
- A change that moves a result (a netlist, simulation, DRC, LVS or extraction of PDK files) updates
  that page in the same piece of work, with the date and the version measured.
- Numbers come from a run of `scripts/pdk-checks/` (`parity.py`, `pdk_checks.py`, `cells.py`), never
  from memory or an estimate. What was not checked, and what is not explained, is said there.

## Git & Version Control (No Auto-Commit)
- **NEVER run `git commit`, `git push`, `git tag`, or any history-rewriting git command without the
  user's explicit approval in the current turn.**
- **No minor commits:** group related changes into one meaningful commit per finished item or
  phase step, rather than many small fixups. Never squash or rewrite history that is already pushed.
- You may run read-only git commands (`git status`, `git diff`, `git log`) freely to inspect state.
- When a phase or slice is complete and checks pass, leave the changes in the working tree
  and ask the user if they would like to commit (or let them commit themselves).

## Development Style
Work in cohesive end-to-end phases while keeping strict code quality, tests and `xtask` checks.
- **Right-sized files and modules (no monoliths, no micro-fragmentation).** Keep each source file
  focused on one cohesive responsibility (aim for roughly 150–650 lines including tests; treat
  >700 lines as a signal to split along natural domain boundaries such as `parser.rs` /
  `writer.rs`). Avoid both extremes: do not combine distinct concerns into 1,000+ line files that
  are hard for humans and agents to navigate, and do not scatter a single concept across many tiny
  files.
- User documentation lives on the docs site (`lunareda/docs.lunareda.org`). Links in Markdown
  files here use relative paths (`../../Cargo.toml`), never `file:///` links.

## Reference material (`reference/`, gitignored, never committed)
- `reference/xschem` (GPL-2.0-or-later): **may be read and ported** (file formats, netlisting,
  label/bus expansion). Every ported area must be recorded in `ATTRIBUTION.md`, and ported source
  files must carry, under the SPDX header, the LunarSchem copyright line and the line
  `Adapted from XSCHEM, Copyright (C) 1998-2026 <copyright holder of the xschem source>
  (GPL-2.0-or-later)`, copied exactly from an existing ported file such as
  `crates/format/src/xschem/parser.rs` (the licence requires the original notice). Nowhere
  else names the xschem author: credit goes in `ATTRIBUTION.md`.
- Other local reference repositories in `reference/` may be inspected only for permissively
  licensed (`MIT` / `Apache-2.0` / `BSD`) architectural conventions (workspace layout, command
  model, `xtask` checks). Never copy or imitate restricted UI kits, theme tokens, icons, artwork,
  or brand material from any reference project, and never use any other software's brand name in
  LunarSchem's UI themes, product branding, or design docs (except nominative references to supported
  file formats/tools such as `xschem` `.sch`/`.sym` compatibility and required open-source
  attribution in `ATTRIBUTION.md`).
- Do not pull in code from other projects unless its license is GPL-3.0-or-later compatible and
  it is recorded in `ATTRIBUTION.md`. Never copy code, icons, text or workflows from commercial
  EDA or CAD products.
- **No commercial EDA/CAD trademarks or brand names:** Never mention commercial or closed-source
  product names or trademarks anywhere that goes into the repository: source code, comments, test
  names, ADRs, plans, docs, Markdown files (this one included), UI and commit messages.
  Always use vendor-neutral engineering terms (e.g., "compiled behavioral models",
  "Verilog-A / OSDI", "XSPICE code models"). Only nominative references to open-source tools and
  formats that LunarSchem directly integrates or parses (e.g., `xschem`, `ngspice`, `Magic`,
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
- **One program on every system.** LunarSchem behaves the same on macOS, Linux, Windows and the web.
  A fix for one system must not change the others:
  - Prefer code that is right on every system. Where systems really differ, keep the difference in
    one small helper behind `cfg` (`cfg!(windows)`, `#[cfg(unix)]`), not spread over callers.
  - Use `lunarschem_files::real_path` instead of `canonicalize` for paths that are searched, shown or
    given to another program: Windows answers `\\?\C:\...`, which many programs refuse. Build paths with `join`, never with a fixed
    `/` or `\`, and compare them as `Path`, not as text.
  - Program names, install folders, links and line endings differ between systems. Look tools up
    through `crates/toolpaths` only.
  - A change to shared code (paths, tool lookup, starting programs) is checked on macOS, Linux and
    Windows. `plan/STATUS.md` names any system it has not been checked on.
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
  moving a widget onto a component.

## Map of the code (layers enforced by `cargo xtask layers`)
- L0 `crates/core`: data model (documents, symbols, geometry); `crates/files` (safe file
  replacement for the native hosts); `crates/toolpaths` (one lookup for external tools);
  `crates/https` (the certificates that every request of the apps trusts).
- L1 `crates/format` (xschem and native readers/writers), `crates/netlist`, `crates/render`,
  `crates/sim`, `crates/script`, `crates/hdl`
  (Verilog and VHDL headers and digital runs), `crates/update` (signed update manifests and
  installing app updates, ADR 0036; used by the desktop app).
- From LunarLayout's repository: `lunarlayout-verify` (DRC, LVS and extraction runs), its reader,
  editor and canvas.
- L2 `crates/engine`: `Session`, the command registry (`commands/registry.rs`) and dispatch
  (`lib.rs`), history/undo, hierarchy (`documents/sheet.rs`), requests for the app
  (`commands/host.rs`).
- L3 `crates/mcp`, `crates/assistant`: headless adapters over the engine.
- L4 `crates/ui-egui`: the UI. Only this layer and the apps may use egui, eframe, winit, wgpu or
  rfd.
- Apps: `apps/lunarschem-desktop` (native, `rfd` file dialogs, `platform_io.rs`),
  `apps/lunarschem-web` (wasm32, browser storage and downloads), `apps/lunarschem-cli`.
- LunarWave (`lunareda/lunarwave`) provides the waveform dataset (`lunarwave`), the SPICE `.raw`
  reader (`lunarwave-raw`) and the viewer widget (`lunarwave-egui`); LunarLayout
  (`lunareda/lunarlayout`) provides the layout readers (`lunarlayout`) and the viewer widget
  (`lunarlayout-egui`). Both are git dependencies pinned to a tag; any layer may use the
  non-widget crates, only L4 the widgets.
- `xtask/`: `layers`, `brand-check`, `ui-components`, `third-party`, `web`, `ngspice-wasm`,
  `icons`, `update-keygen`, `update-manifest`. `python/`: the Python package. `plan/`: status,
  plans and ADRs.

## Which checks, and when
| When | Run |
|---|---|
| While working | `cargo xtask verify --quick` |
| Before a release, or after a change to netlisting, simulation or layout checks | `cargo xtask verify` (the comparison with xschem runs only here) |
| Before updating the docs page `reference/pdk-compatibility` | also `python3 scripts/pdk-checks/cells.py` |

A pull request into `main` runs the code checks and a PDK smoke test on GitHub, a merge runs the code
checks on `main` once more, and the full PDK suite runs on `main` every night. Do not run the full
set after every small change.

## Commands
```sh
cargo xtask verify                               # everything below, plus the PDKs; --quick without them
# the code checks one by one
cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers && cargo xtask brand-check && cargo xtask ui-components

cargo xtask third-party                          # after a dependency change: regenerate the licence notices
cargo xtask brand-check --message .git/COMMIT_EDITMSG   # a commit message
cargo xtask brand-check --commits origin/main..HEAD     # commits about to be pushed
cargo run -p lunarschem-desktop                  # desktop app
cargo run -p lunarschem-cli -- --help            # CLI
rustup target add wasm32-unknown-unknown         # once, for the web build
cargo xtask web --release                        # build the web app into apps/lunarschem-web/dist
```
`crates/script` tests include files from `reference/xschem` (gitignored). Clone xschem there
before running the whole test suite.
