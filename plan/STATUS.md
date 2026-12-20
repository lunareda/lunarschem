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
- **In-app updates for the desktop app (2026-12-20, uncommitted on `main`):** design
  [ADR 0036](./adr/0036-in-app-updates.md). New L1 crate `crates/update` (`ferroschem-update`):
  `latest.json` format 1 signed with minisign (Ed25519, `minisign-verify`), SHA-256 of each
  installer (`sha2`), install detection (`Installation`: macOS bundle, portable folder, AppImage,
  Debian package, Windows installer, or manual), download over `ureq`, `prepare` (unpack beside the
  running copy) and `install` (renames plus a helper that waits for the app and starts the new
  one; the `.msi` runs after quit; the `.deb` opens in the software installer with the `sudo apt
  install` command shown). Engine: `app.update.{check,status,download,cancel,install,skip,
  auto_check}` (`app_update.rs`) over one `AppUpdates` handle shared by every tab; download,
  cancel, install, skip and auto_check are on the assistant block list. UI: update notice card
  (`shell/update_notice.rs`, new `Overlay::corner`), Preferences > Updates (`home/prefs_updates.rs`),
  File > Check for Updates, macOS app menu entry. Desktop: `hosts/update_host.rs` (daily check 20 s
  after start, on by default per the owner), settings in prefs `updates`. Web: unsupported with a
  "reload" message. xtask: `update-keygen`, `update-manifest`; the release job signs `latest.json`
  with the `FERROSCHEM_UPDATE_KEY` secret. The release key (id 01E8DB7E02C25CE0) was made by
  Loki on 2026-12-20 and is kept offline by Loki; its public key is in `keys.rs`.
  Tests: 5 in `crates/update` (signature and tampering, hostile manifests, detection, download
  hash check with a local server, portable swap keeping user files), 2 engine
  (`app_update/tests.rs`), 1 xtask. Full check passes and the wasm build checks. Tried live on
  macOS against a local server with the real key, driven over the control channel: portable
  folder (swap, user file kept, relaunch) and app bundle from a `.dmg` (swap, relaunch, no
  quarantine flag). Not yet seen by eye: the notice card and the Updates page (no screen capture
  here).
  **Lab:** public throwaway repo `lokesh31415/update-lab` (keep until Loki says otherwise): stand-in
  app UpdateLab with a verbatim copy of `crates/update`, its own key (`~/.ferroeda-keys/update-lab.key`,
  repo secret `FERROSCHEM_UPDATE_KEY`), the same packager release workflow (published at once) and
  an `e2e` workflow that installs an older release per installer kind and runs
  `update-lab --update-now`. Releases v0.1.0 to v0.1.3 there; the `e2e` run from v0.1.2 passes
  all ten jobs (dmg on both Macs, macOS tar.gz, Windows `.msi` and zip on x64 and ARM, AppImage on
  x64 and ARM, Linux tar.gz, deb). Loki updated real installs by hand on macOS, including an Intel
  copy under Rosetta moving to the Apple silicon build.
  **Fixed from the lab:** Windows `.msi` installs looked unknown (the `\\?\` path form did not
  match Program Files); an Intel build under Rosetta now updates to the Apple silicon build;
  a browser-downloaded `.dmg` was called "damaged" (bundle not signed as a whole), so the
  desktop bundle is now ad-hoc signed (`signing-identity = "-"`) until a Developer ID exists.
  **Found:** WiX 3 (cargo-packager 0.11) cannot build ARM64 `.msi`, so FerroSchem's opt-in
  `windows-arm64` job fails at Installers (the lab ships the zip only there). FerroSchem's
  `linux-arm64` builds on `ubuntu-24.04-arm` (glibc 2.39), too new for Raspberry Pi OS bookworm
  (glibc 2.36); the lab builds on `ubuntu-22.04-arm`.
- **Unsaved work recovery and undo history kept between sessions (2026-12-20, branch
  `feat/history-persistence`, merged to `main`):** Design: [ADR 0035](./adr/0035-unsaved-work-recovery-and-saved-history.md),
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
  Clear + confirm, undo after a real reload). Desktop history features tried by Loki and fine.
- **FerroLayout split (2026-12-20):** the layout crates live in `ferro-eda/ferrolayout` (private;
  import commit `c179758` on top of the placeholder README commit, from FerroSchem `c14473e`), tag
  `v0.1.0`. FerroSchem depends on `ferrolayout` and `ferrolayout-egui` at that tag (code says
  `use ferrolayout::...`); `crates/layout-view` and `crates/layout-view-egui` are gone, `xtask
  layers` counts `ferrolayout-egui` as a UI crate, CI fetches both private repositories with
  `FERROWAVE_READ_TOKEN` (the token needs read access to `ferro-eda/ferrolayout` too). The
  standalone app shows the FerroLayout mark as window icon and in its toolbar; FerroWave `v0.4.2`
  shows its mark in the menu bar and About window. Checked: full check in all three repositories,
  the standalone app on desktop and FerroSchem's layout panel in the web build, both driven by the
  local agent; FerroSchem desktop against the tag (Start -> recent layout and FerroWave) tried by
  Loki and fine.
  **Working on both:** put a `[patch."https://github.com/ferro-eda/ferrolayout.git"]` with path
  entries in the parent folder's `.cargo/config.toml`, as for FerroWave.
- **FerroLayout visual track C, A, B, F, E, D (2026-12-20, branch `feat/ferrolayout-viewer`,
  uncommitted; synced to `../ferrolayout`):** plan [`plan/ferrolayout-visual-plan.md`](./ferrolayout-visual-plan.md).
  - **A, technology profile** (`layout-view/src/tech/`): `TechMap` gives each layer a role (well,
    implant, diffusion, poly, metal n, cut, label, pin, boundary, marker), doping, stack height and
    the layer a label belongs to. Built-in sky130A, gf180mcu and ihp-sg13g2 tables (layer numbers
    and heights from the PDK `.lyp`/`.lyd25`, Apache-2.0, recorded in `ATTRIBUTION.md`), picked by
    best match; other layouts fall back to layer names.
  - **B, display modes** (`layout-view-egui/src/look.rs`): Clean (default when the profile knows 3+
    conductors), Routing, Devices, PDK colours. Clean paints by role: metal 1 and below filled,
    higher metals hatched alternating direction, cuts with a cross, wells and implants dashed
    outlines; layers listed top of the stack first.
  - **C, focus and solo:** pointing at a layer row focuses it (others fade), a swatch click holds
    it, a double-click solos it. Labels are decluttered (gap, one per canvas patch, repeats nearby
    shown once).
  - **D, Net** (`view/net.rs`): click a conductor, the net is traced through cuts (diffusion is not
    followed or shown), the rest fades; status `Net X: N shapes in view`.
  - **E, Gates** (`view/devices.rs`): poly over diffusion, one gate per finger, W/L on hover, N/P
    from implant or well.
  - **F, Section** (`view/section.rs`): two clicks draw A-B; a panel at the bottom of the canvas
    shows each layer cut at its height.
  - One tool at a time (`controls.rs`, `Tool`; keys R/N/X; Esc ends it); the shared toolbar
    `view_tools` is used by both the FerroSchem layout panel and the standalone app.
  - **Verification:** full FerroSchem check set green; `ferrolayout` fmt/clippy/test/layers/
    brand-check/ui-components/headers green; six `lagent` web runs (modes, gates, net, section,
    IHP SRAM labels and zoom, phone width 390) checked from screenshots. Desktop not yet tried.
  - The standalone `NOTICE`/`TRADEMARK.md` still named FerroWave (copied); now FerroLayout, and
    `ATTRIBUTION.md` added there.
  - **Layer names (after Loki's desktop pass):** an IHP layout opened in a sky130A workspace got
    sky130A's `.lyp` (names like `cviam3.mask`, wrong PDK colours). The workspace PDK's layer
    properties are now applied only when `TechMap::suits_pdk` (the layout's numbers match that PDK
    or no built-in one), in `layout.open` and the DRC/LVS runs. Layers the file leaves unnamed show
    the matched PDK's own name (`Metal1.drawing  8/0`) from `tech/pdk_names/*.txt`; a name from the
    file or a chosen `.lyp` always wins, and the GDS number stays beside it.
- **Start page: Open Layout and Open Waveforms (2026-12-20, same branch, uncommitted):** two new
  action cards (`home.open_layout`, `home.open_waveforms`) reuse `OpenLayoutDialog` and
  `ImportRawFile`; loading switches to the workspace. Layouts (`.gds`, `.gds.gz`, `.mag`) and
  waveforms (`.raw`, `.vcd`, `.fst`) opened on desktop join Recent with their own icon and badge
  (`RecentKind`), reopen by kind, and are never read as schematic text for a preview. Web: the
  cards work; such files are not added to Recent yet (no path to reopen; would need the bytes in
  browser storage). Test in `tests/home_polish.rs`.
  - After Loki's desktop pass: the cards and panel headers are named **FerroLayout** and
    **FerroWave** and use the FerroEDA marks (`style/brand.rs`, `IconId::FerroWave` /
    `IconId::FerroLayout`, redrawn from `ferroeda.org` brand SVGs; FerroLayout's favicon below
    28 px). Bug fixed: Start -> FerroWave with the layout tab in front loaded the waveforms behind
    it; Start and the desktop's recent reopen now bring the schematic to the front first
    (`show_document_view`), while results that merely arrive still stay out of the way.
- **FerroLayout Phase 1 + Phase 2 review and browser pass (2026-12-20, branch
  `feat/ferrolayout-viewer`, uncommitted; standalone copy in `../ferrolayout`, not yet a git repo):**
  plan [`plan/ferrolayout-plan.md`](./ferrolayout-plan.md), design
  [ADR 0034](./adr/0034-ferrolayout-architecture.md). Review fixes on top of Slices 1.1-1.5,
  mirrored into `ferrolayout/crates/*` (core crate byte-identical; egui crate differs only in the
  crate path):
  - `SpatialIndex` is now used: built once per display list and passed to `hit_test_display` /
    `snap_display` (they scanned every item, every frame while the ruler was on). Hit-test picks
    the smallest shape under the pointer (a cell boundary no longer wins every click).
  - `Hierarchy::children(cell) -> &[ChildSummary]` is computed once in `Hierarchy::new` (the cell
    tree rebuilt it for every visible node each frame); the tree lists at most 200 children.
  - `view.rs` split into `view/{input,paint}.rs`; two-finger pinch no longer also pans; shortcuts
    ignore Cmd/Ctrl/Alt; Esc is taken by the view only when it has a ruler, selection, zoom drag or
    highlight to cancel (`has_escape_work` / `cancel_interaction`), and the host Esc chain cancels
    that before leaving the Layout tab (`EscapeAction::CancelLayoutWork`).
  - The layer list and cell tree lay themselves out top-down (in the FerroSchem drawer row they
    spilled sideways and hid the canvas). The narrow-drawer width is measured once per frame.
  - `.gds.gz` reaches the reader: `LayoutSource::find` takes `*.gds.gz`, the desktop and web
    pickers offer it, and DRC/LVS refuse it with `not supported yet` before starting a tool.
  - New web bridge command `open_layout { name, bytes_base64 }` (same path as the open dialog).
  - Standalone app: status bar before the central panel, Magic lambda by technology (gf180 0.05),
    cell names with `/` refused, `.lyp` opened before a layout is kept, unknown `--cell` is an error.
  - Tests: gzip reader (round trip, bomb limit, cut/damaged streams), compressed layout refused by
    checks, bridge `open_layout`, Esc order, hit-test/snap on hidden layers and boundary shapes.
  - Verified: full check suite in both repos, wasm32, headless `ferrolayout inspect|render` on IHP
    SRAM `.gds`/`.gds.gz`, a sky130 `.mag`, truncated files and a 1.1 GB gzip bomb; four `lagent`
    web runs (load, layer drawer, depth, grid, box zoom, ruler, selection, Esc, pinch, 390 px).
  - Not yet verified live: FerroSchem desktop and the standalone `ferrolayout` GUI (by Loki), and
    Cells/Layers exclusivity on a phone width.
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
0u. **Updater follow-ups:** look at the update notice and Preferences > Updates on desktop and a
   phone width; run the lab `e2e` workflow (from v0.1.0) and fix what it finds (Windows `.msi`
   upgrade, AppImage, `.deb`); decide Windows ARM (zip only, or WiX 4+) and move FerroSchem's
   `linux-arm64` build to `ubuntu-22.04-arm`; add `FERROSCHEM_UPDATE_KEY` to the public repo.
0a. **History persistence follow-ups:** a quit prompt for unsaved tabs, and histories
   spanning several sheet files (ADR 0035 consequences).
00. **FerroLayout follow-ups** (in `ferro-eda/ferrolayout`, then a tag bump here): stippled
    SVG/PNG export, `.lyp` `transparent`/`width`/`marked`; 2.5D and 3D (G1, G2) after the release.
    Move the FerroLayout mark to `ferroeda.org/public/brand/` and update the site wording.
    **Fixed 2026-12-20, blocks vanishing on zoom:** a full display list (80k items) dropped whole
    blocks a depth-first walk had not reached. `build_display` now opens the biggest cell copies
    first and outlines what a limit left out (`CellBox`, up to `max_items/4`), and the widget lists
    only shown layers. Test: `a_full_list_keeps_big_blocks_and_outlines_what_it_left_out`.
    **Backlog, issue #23 (flaky, seen once 2026-12-20):** the macOS file dialog ignored all mouse
    clicks once (Open Layout); the app was idle, not blocked. Probable cause: since the #22 fix
    every dialog is *started* on the `file-dialog` worker, so rfd's AppKit window lookups run off the
    main thread. An explicit `set_parent` does not fix that (still off-thread, adds an rfd
    `expect`). Proposed fix: call `AsyncFileDialog::pick_*()` on the main thread and only await the
    `Send` future on the worker; a separate change to `platform_io` + `deferred_dialogs`.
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
