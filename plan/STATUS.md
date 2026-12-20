# Status & Session Context

> Single source of truth for session continuity. Every agent must read this at session start and
> update it at the end of every finished task or phase.
>
> Full historical milestone log archived at [`plan/archive/STATUS-history.md`](./archive/STATUS-history.md).

## Developer Profile & Execution Mode
- **Rust experience:** Comfortable with FerroSchem's Rust architecture; learning through real implementation.
- **EDA / Schematic Capture experience:** Building schematic capture and xschem parity directly.
- **Mode:** **Direct Cohesive Execution (Teaching Phases Deprecated, 2026-12-18)** —
  - Teaching Phases (micro-slice pauses and per-slice `docs/` updates) are permanently off across all sessions for speed and token efficiency.
  - Execute cohesive phases end-to-end, maintaining strict zero-panic/zero-`unsafe`, `xtask`, and multi-platform QA checks.
  - `docs/` is frozen and marked for a separate low-cost consolidation pass (or dropped before public cut per Decision 7 in [`plan/release-readiness.md`](./release-readiness.md)).
  - `books/` is marked to be moved into its own repository before v0.1.0 release.

## Active Focus
- **Current Milestone:** **v0.1.0 Release Preparation (Target: 2026-12-29)** — tracked in [`plan/release-readiness.md`](./release-readiness.md).
- **Scheduled Multi-Platform Hardware & Toolchain Pass (2026-12-19–2026-12-20):**
  - End-to-end local installation, build, and toolchain verification across **macOS ARM (Apple silicon)**, **Windows ARM64 (VM)**, **Windows x86_64**, **Ubuntu x86_64**, and **Ubuntu ARM64 (Raspberry Pi)**, documenting step-by-step setup instructions for the separate `ferro-eda/docs.ferroeda.org` repository.
- **Pre-Launch Rehearsal Plan (2026-12-26–2026-12-27):**
  - Never flip the private full-history repository to public; publish the fresh single-commit public repository (alongside `FerroWave`) 1–2 days before release to run CI `check`, `pdk-smoke`, and draft `v0.1.0` release builds + GitHub Pages live tests.

## Completed Milestones Summary
All core architecture milestones (`M0`–`M11B`) and pre-release UI/simulation polish through `fe8c1c9` are complete on `main`. See [`plan/archive/STATUS-history.md`](./archive/STATUS-history.md) and [`plan/adr/`](./adr/) (`ADR 0001`–`ADR 0032`).

## Last Completed Slice
- **Unsaved work recovery and undo history kept between sessions (2026-12-20, branch
  `feat/history-persistence`, uncommitted):** Design: [ADR 0034](./adr/0034-unsaved-work-recovery-and-saved-history.md),
  plan: [`plan/history-persistence.md`](./history-persistence.md).
  Engine: `edit.history.export` / `edit.history.import` / `edit.history.clear` and
  `text_fingerprint` (`changes/history/saved.rs`); snapshots travel as native text, import
  only against the exact file text (fingerprint) and only into an unedited, top-level tab;
  export stops at the last subcircuit-sheet change. UI (`app/kept_history.rs`): per-tab file
  fingerprint, history in `RestoredTabInput`, Preferences > Editing "Keep undo history after
  closing" (desktop and web prefs), History panel Clear with a confirm step, start-up recovery
  prompt (`shell/recovery_prompt.rs`). Desktop: per-app recovery file with a file lock
  (`platform_io/recovery.rs`, kept on quit while tabs are unsaved, so quitting no longer loses
  edits) and a per-file history store (`platform_io/history_store.rs`); the desktop crate now
  declares `rust-version = "1.89"` for `File::try_lock`. Web: history goes with each autosaved
  tab inside the existing record budget, cached per tab revision. Tests: 3 engine
  (`history_tests.rs`), 2 desktop (`platform_io/tests.rs`), 1 web (`tests/storage.rs`). Full
  check and wasm build pass; web verified live at desktop and phone sizes (settings page,
  Clear + confirm, undo after a real reload). The desktop recovery prompt was not seen live.
- **One property-row layout and confirmed removal (2026-12-20, uncommitted on `main`):**
  New component `components/prop_rows.rs` (`PropRows`) draws `key  value  remove` rows for the
  Inspector (instances, wires, symbol document, pins, graphics) and the Edit Component dialog.
  The key column is as wide as the longest key (6-14 characters), every value box shares one
  x range, values wrap and grow with their text instead of switching to a stacked layout, and below a
  12-character value column every row stacks the same way. Rows use the whole body width (the
  panel frame's width is only the room beside the title), every value uses the body font, and
  trash icons are muted everywhere. Removing asks first ("Remove <key>?" with
  Remove/Keep under the row); Keep, Esc, a press elsewhere or the rows not being drawn (selection
  changed) disarm it. Commit rules and control ids are unchanged; new ids
  `*.prop.remove.<key>`, `*.prop.remove_confirm.<key>`, `*.prop.remove_keep.<key>`. In the
  dialog, Enter in a one-line value now applies the dialog (it used to insert a line in values
  over 28 characters). Tests: `components/prop_rows/tests.rs` and the extended
  `component_popup_edits_resistor_and_commits_single_undo`. Full check and wasm build pass;
  desktop, web and phone look still to be confirmed by the user.
  Same change set: the desktop canvas right-click menu no longer opens short and scrolling after
  a shorter menu (egui lays the shared menu area out inside last frame's size; the scroll area now
  takes `min_scrolled_height`, as `components::menu::dropdown` already did). Regression test
  `a_long_canvas_menu_after_a_short_one_shows_every_row` in `tests/headless_ui.rs`.
- **Compact helper blocks (issue #15, 2026-12-20, branch `feat/compact-helper-symbols`):**
  View > Compact Helper Blocks draws pinless `netlist_commands` blocks such as
  `sky130_fd_pr/corner.sym` as a small frame around their text. Display only: badges are built
  when a symbol enters a `MemoryLibrary`, `Session::display_resolver()` serves them to drawing,
  hit tests, box selection, placement and `view.render`, and netlists, files and the inspector
  keep the real symbol. New command `view.compact_helpers`; saved in desktop and web
  preferences; off by default. Design: [ADR 0033](./adr/0033-display-view-of-helper-symbols.md),
  plan: [`plan/compact-helper-symbols.md`](./compact-helper-symbols.md).
  The desktop check also found the cause of the 1% canvas zoom from the overnight pass: with a
  card docked to the edge of a narrow canvas, Fit used the free strip left beside it (about 80 px)
  and its fixed 36 px margins left the drawing a few pixels. Fit now uses the whole canvas when the
  cards leave less than 40% of it, and margins take at most 15% of a side.
- **Per-label / per-parameter visibility for placed instances (issue #12, 2026-12-20):**
  - Added `Instance.hidden_labels: BTreeSet<usize>` in `crates/core` with native `.fsch` `(hidden_label <idx>)` round-tripping in `crates/format` (never alters properties or netlists).
  - Filtered `hidden_labels` in `Scene2d` rendering and `instance_label_boxes` hit-testing (`show_hidden_text` still reveals them), and added `instance_label_info` in `crates/render`.
  - Added `sch.instance.set_label_visibility` command (single/batch/restore-all, grouped undo step, input validation) in `crates/engine`.
  - Added foldable **`Visible Labels`** checkbox section (with `Hide Params` and `Show All`) in `crates/ui-egui/src/inspector/labels.rs`, plus **`Hide This Label`** on label context menu and **`Show Hidden Labels (N)`** on component context menu (desktop & phone sheets).
  - Extended `crates/format/tests/native_writer.rs` and added tests in `crates/engine/src/editing/edit_instance/tests.rs` and `crates/render/tests/scene.rs`.
  - Verified: `cargo fmt --check`, `cargo clippy --workspace --all-targets`, affected crate tests + doc-tests (`core`, `format`, `render`, `engine`, `ui-egui`), loopback CLI/desktop tests, `cargo xtask layers`, `cargo xtask brand-check`, `cargo xtask ui-components`, and live desktop verification by user.
- **Overnight desktop-issue pass and SKY130 flow test (2026-12-19/20, merged to `main`):**
  fixed #22, #9/#10/#13, #14, #17, #11, #21, #19, #12, #8, plus three bugs the flow found (corners
  without a model section, `exec --new` ignoring workspace libraries, KLayout LVS with differently
  named top cells). FerroWave fixes for #18/#19/#20 shipped as FerroWave `v0.4.1`, and the five
  `ferrowave*` pins point at it. #15 is done in the slice above; #16 belongs in the docs site. Full log: [`plan/overnight-qa-2026-12-19.md`](./overnight-qa-2026-12-19.md).
- **Release-Prep Phases 2–4 — Fundamentals/Starter Expansion, 17-Example Gallery, Bundled `ngspice`, Opt-In SKY130 Pack, Netlist Warnings, & Public Docs (uncommitted working tree on `main` atop Phase 1 commit `c56a274`, 2026-12-18):**
  - **Phase 2 (Symbols, Models, & Examples):** Expanded `fundamentals` to 55 symbols (+10 analog passives/devices, +10 XSPICE digital/bridge gates) and expanded clean-room datasheet-fitted `starter.lib` to 30 board models (surfaced in `Home -> Libraries` with negative-regulator testbench support in `ferroschem-sim`); shipped 17 curated examples (`Basic`/`Intermediate`/`Advanced` × `Analog`/`IC`/`Digital`/`Mixed-Signal`/`Symbol`, plus opt-in `sky130_inverter`) with wrapped Level/Domain filter pills and automated `erc.run` + live `ngspice` integration tests (`builtin_examples`).
  - **Phase 3A (Desktop Bundled `ngspice 47` & Installer Polish):** Added `Source::Bundled` fallback in `crates/toolpaths`, executable-relative probing (`register_bundled_tools()`) in `ferroschem-desktop`, `scripts/build-ngspice-native.sh`, normalized `FerroSchem_${version}_...` release artifacts + optional `linux-arm64`/`windows-arm64` dispatch targets in `.github/workflows/release.yml`, and legal attribution in `ADR 0032`, `ATTRIBUTION.md`, and `NOTICE`.
  - **Phase 3B (Opt-In Lazy-Loaded SkyWater 130A Analog Core Pack):** Added `scripts/build-sky130-pack.py`, zip-slip/cap-safe `read_zip_filtered` in `crates/sim`, `PdkPackSpec`/`unpack_pdk_pack_zip` (SHA-256 verified) in `crates/engine`, `Optional PDK Packs` card + SKY130 confirmation modal + Component Picker opt-in prompt in `crates/ui-egui`, `pdk_pack_host.rs` in `ferroschem-desktop`, and `fetch` + `IndexedDB` persistence in `ferroschem-web`. Local `$PDK_ROOT` / `sky130A` takes precedence (`Detected via local PDK`).
  - **Phase 4 (Items D & F):** Added `ConnectivityDiagnostic::UnsupportedFeature` warnings for non-`"[]"` `bus_replacement_char` and unmaterialized `@lab` generator scripts in `crates/netlist`/`crates/engine`; authored `README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, and `.github/ISSUE_TEMPLATE/{bug_report,feature_request}.md`; updated [`plan/release-readiness.md`](./release-readiness.md).
  - **Verification:** `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `cargo xtask layers`, `cargo xtask brand-check`, `cargo xtask ui-components`, `cargo xtask web --release`, and sequential live `lagent` QA across Desktop Web (including live Web `ngspice` simulation of `xspice_ripple_counter.fsch`), Mobile Portrait (`390x844`), Mobile Landscape (`844x420`), and native macOS `ferroschem-desktop` all passed and were visually verified from screenshots.
- **Release-Prep Phase 1 — Startup Option B, Empty Canvas Quick-Start, Script Console Defaults, & Repo Hygiene (`c56a274` on `main`, 2026-12-18):**
  - Deprecated Teaching Phases in [`AGENTS.md`](../AGENTS.md)/[`CLAUDE.md`](../CLAUDE.md), switched launch to `Home -> Start` + blank `Untitled.fsch`, enhanced Empty Canvas Quick-Start overlay (with `Open examples`), cleared Script Console default drafts, and added `prefs.startup.view`.

## Immediate Next Slices
0a. **History persistence:** review and commit `feat/history-persistence`; then look at the
   desktop recovery prompt live (quit with an unsaved tab, start again). Later: a quit
   prompt for unsaved tabs, histories spanning several sheet files (ADR 0034 consequences).
0. **Close the fixed issues** (#8, #9-#15, #17-#22) once `feat/compact-helper-symbols` is merged.
1. **Dec 19–20 — 5-Machine Hardware & Toolchain Setup Pass:** Run local end-to-end builds, `ngspice`/PDK detection, and desktop QA across macOS ARM, Windows ARM64 (VM), Windows x86_64, Ubuntu x86_64, and Ubuntu ARM64 (Raspberry Pi), capturing setup guides for `ferro-eda/docs.ferroeda.org`.
2. **Repo Organization (`books/` & `docs/`):** Extract `books/` into its own repository in the org and run the separate consolidation/pruning pass on `docs/`.
3. **Dec 22–23 — Pre-Cut Cleanup (`plan/release-readiness.md` Items E, B, C):** Execute Item E internal name/doc sweep, publish `docs.ferroeda.org` (Item B), and finalize FerroLayout wording (Item C).
4. **Dec 26–27 — Fresh-Repo Public CI Rehearsal & `v0.1.0` Release:** Publish the fresh single-commit public repo, upload `sky130-core-v1.zip` + `sky130-core-v1.json` release asset (and lock `sha256`), verify CI `check`/`pdk-smoke`/`release` installers + GitHub Pages live tests, and tag `v0.1.0` (target Dec 29).

## Key Context & Checks
- **Checklist:** [`plan/release-readiness.md`](./release-readiness.md) is the canonical checklist before `v0.1.0` (2026-12-29).
- **Required verification before finishing any task:**
  `cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers && cargo xtask brand-check && cargo xtask ui-components`
- **Live UI verification:** For UI changes, build `cargo xtask web --release` and verify Desktop Web, Mobile Portrait (`390x844`), Mobile Landscape (`844x420`), and native `ferroschem-desktop` sequentially via `lagent`.
