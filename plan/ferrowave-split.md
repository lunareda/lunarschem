# Plan: Moving the Waveform Work into `ferro-eda/ferrowave`

Status: **plan for later, not started (asked for by the user, 2026-12-13).** No repository has
been created and no code has moved.

**When (the user's order, 2026-12-13):** this work starts only after (1) the UI work on
`refactor/ui-components` is finished, hand tested and fixed, (2) M11 is finished, (3) the M11 branch
is merged into `refactor/ui-components`, and (4) `refactor/ui-components` is merged into `main`.
The steps below start from `main` after those merges, on a new branch. The file and line counts
below were read on 2026-12-13 and must be read again then, since the waveform extras and M11 will
have changed them. The open choices at the end need the user's answers before step 1.

## Why
[ADR 0009](./adr/0009-ngspice-simulation-waveform-viewer-and-component-library.md) built
`crates/waveform` to graduate into a sibling repository, `ferro-eda/ferrowave` (FerroWave), with no
API changes, and promised digital VCD and FST support there later.
[ADR 0010](./adr/0010-scripting-pdk-parity-and-signoff-roadmap.md) plans multi-corner overlays and
pre- versus post-layout comparison in FerroWave, and the `ferro-eda` organisation lists FerroWave
as its waveform viewer for VCD, FST and raw SPICE data. Moving it now gives FerroWave its own
releases and lets it run as an app of its own, while FerroSchem keeps the same viewer it has today.

## What is there today (read on 2026-12-13, branch tip `1e9aa1b`)

| Part | Where | Size | Ties to FerroSchem |
|---|---|---|---|
| Core: data model, units, measurements, expressions, spectrum, timing, plot layout, SVG/PNG export | `crates/waveform` (`ferroschem-waveform`) | about 7,100 lines with tests | None. Depends only on `serde`, `thiserror`, `tiny-skia`; `cargo xtask layers` keeps it at L0 with no `ferroschem-*` or UI crates. |
| Raw SPICE reader (binary and ASCII `.raw`, streaming, downsampling) | `crates/sim/src/raw.rs`, `raw_stream.rs` | about 1,500 lines | Light: uses `SimError` (about 80 places) and `MAX_RAW_BYTES`. Nothing else in `crates/sim`. |
| Interactive viewer | `crates/ui-egui/src/waveform/` (17 files) | about 6,200 lines | Heavy in some files, none in others (below). |

Viewer files with **no** links into the app: `analysis.rs`, `export_csv.rs`, `interact.rs`,
`keys.rs`, `view.rs`. Files with only theme, typography or small component links: `paint.rs`,
`spec.rs`, `overview.rs`, `menus.rs`, `state.rs` (it also uses the canvas `PalettePreset` and the
app's `WaveformViewMode`), `drawer_analysis.rs`. Files tied to the app itself (`FerroSchemUi`, the
`Session`, the panel host, dialogs): `viewer.rs`, `toolbar.rs`, `drawer.rs`, `dialog.rs`,
`op_table.rs`. Outside the folder, `app/`, `sim/delivery.rs`, `sim/panel.rs` and
`shell/panels_ui.rs` hold `WaveformUiState` and `WaveformView`.

Users of the core today: `crates/sim`, `crates/engine` (MCP plot images), `crates/ui-egui`,
`apps/ferroschem-cli`. The repository has no CI workflow files; the full check in `AGENTS.md` is
run by hand.

## Target layout of `ferro-eda/ferrowave`
```
ferrowave/
  crates/ferrowave/        core (today's crates/waveform), package name `ferrowave`
  crates/ferrowave-raw/    raw SPICE reader (today's raw.rs + raw_stream.rs), own error type
  crates/ferrowave-egui/   the reusable viewer widget: plot, cursors, notes, drawer, keys
  crates/ferrowave-vcd/    later: VCD reader
  crates/ferrowave-fst/    later: FST reader
  apps/ferrowave/          later: the standalone app (see below)
  xtask/                   layers check and brand check, copied from FerroSchem
```
Licence GPL-3.0-or-later, SPDX headers, `LICENSE`, `NOTICE`, `TRADEMARK.md` and the same lints
(`unsafe_code = "forbid"`, no `unwrap`, `expect`, `panic`) as FerroSchem. The "no commercial names"
rule and the brand check come along.

## The interactive viewer becomes a widget crate
The viewer cannot move as it is, because a third of it reads `FerroSchemUi` and the `Session`. The
split (step 2 below) draws a line between a **widget** and its **host**:

- **Widget (moves to `ferrowave-egui`):** `WaveformUiState` and the saved `WaveformView`, the plot
  painter, interaction, keys, snapping cursors, notes, measurements and spectrum tabs, the overview
  strip, CSV copy, context menus and the side drawer contents.
- **Inputs it takes each frame:** the dataset and its revision, whether the result is stale, the
  plot theme (already a `PlotTheme` value in the core) and a small `WaveTextStyle` with the font
  sizes the app wants.
- **Outputs it returns:** a list of events, for example "export SVG", "export PNG", "open another
  `.raw` as overlay", "probe this net", "view saved". The host acts on them. This is the same
  pattern the component library already uses (`PanelEvent`, `DialogOutcome`).
- **Stays in FerroSchem as the host:** `viewer.rs` (the panel and its header), the toolbar icons
  that open FerroSchem panels, the axis dialog frame, the `.op` table that links to the schematic,
  and the mapping from `UiTheme` and `PalettePreset` to a `PlotTheme`.
- The widget uses a handful of plain controls (button, menu, select, search box). It either gets a
  small copy of these in `ferrowave-egui`, kept in the same look, or takes them from the host
  through a short trait. Open choice 3.

Saved views and saved measurements are stored as JSON today. Their field names stay the same so a
user's saved views still load after the move; one test reads a view saved before the split.

## How FerroSchem depends on FerroWave afterwards (recommended)
**A git dependency pinned to a tag, with a local patch while working on both** (the user agreed on
2026-12-13).

```toml
# FerroSchem Cargo.toml
[workspace.dependencies]
ferroschem-waveform = { package = "ferrowave", git = "https://github.com/ferro-eda/ferrowave", tag = "v0.1.0" }
ferrowave-raw  = { git = "https://github.com/ferro-eda/ferrowave", tag = "v0.1.0" }
ferrowave-egui = { git = "https://github.com/ferro-eda/ferrowave", tag = "v0.1.0" }
```
- The `package = "ferrowave"` rename keeps every `use ferroschem_waveform::...` line compiling, so
  the first switch changes no Rust code; the imports can be renamed to `ferrowave::` later in one
  commit.
- `Cargo.lock` records the exact commit, so builds repeat.
- **Day to day on both:** keep both checkouts in one parent folder and put the patch in a
  `.cargo/config.toml` in that parent folder, outside both repositories. Cargo reads it from every
  folder above the project, so nothing is committed and nobody else is affected:
  ```toml
  # <parent>/.cargo/config.toml (not in either repo)
  [patch."https://github.com/ferro-eda/ferrowave"]
  ferrowave      = { path = "ferrowave/crates/ferrowave" }
  ferrowave-raw  = { path = "ferrowave/crates/ferrowave-raw" }
  ferrowave-egui = { path = "ferrowave/crates/ferrowave-egui" }
  ```
- **Versions:** `0.x` semantic versions. A FerroWave change that FerroSchem needs is tagged
  (`v0.1.1`, `v0.2.0`), then FerroSchem bumps the tag in one commit. Breaking API changes bump the
  minor number while below 1.0.
- **egui:** `ferrowave-egui` must use the same egui version as FerroSchem (0.31 today), or Cargo
  builds two copies and the types do not match. Both bump egui together.
- **Private repositories:** while both are private, a build needs GitHub access to
  `ferro-eda/ferrowave`; `net.git-fetch-with-cli = true` lets Cargo use the normal git credentials.
  FerroWave has to be public, or published to crates.io, before or with FerroSchem going public, or
  nobody else can build FerroSchem.

Other ways, not recommended:
- **Git submodule** with path dependencies: works offline and keeps one build, but submodules are
  easy to leave on the wrong commit and every clone needs an extra step.
- **crates.io:** cleanest for outside users, but every change waits on a publish, and it only works
  once FerroWave is public. A good later step once the API settles.
- **One shared workspace across both repos:** not possible across two repositories without the
  submodule.

## Steps, in order
Each step leaves both projects building and the full check passing.

0. **Wait for the merges** named at the top, then branch from `main` (for example
   `refactor/ferrowave-split`).
1. **Read the code again and decide.** Recount what is in `crates/waveform`, the raw reader and the
   viewer, check that the waveform extras (X-Y pane, sweep families, digital lanes, Y cursors, note
   editing, live traces) and M11's pre- versus post-layout overlay followed the rules in the next
   section, get the user's answers to the open choices, and write the next free ADR (FerroWave
   split) amending ADR 0009.
2. **Split the viewer inside FerroSchem.** Add `crates/waveform-egui` in this workspace, move the
   widget files into it behind the inputs and events described above, and leave the host files in
   `crates/ui-egui`. Teach `cargo xtask layers` that `waveform-egui` may use egui and
   `ferroschem-waveform` but no other `ferroschem-*` crate. Hand check the waveform viewer (all
   docked, floating, full page and window modes, multi-corner overlays, saved views).
3. **Move the raw reader** into `crates/waveform-raw` with its own error type and size limit;
   `crates/sim` re-exports `parse_raw_bytes`, `parse_raw_file` and friends so the engine, CLI, web
   and desktop code do not change.
4. **Create `ferro-eda/ferrowave`** (the user creates it, or says yes to it being created), copy the
   three crates in as `ferrowave`, `ferrowave-raw`, `ferrowave-egui`, add the xtask checks and the
   repository files, and tag `v0.1.0`.
5. **Switch FerroSchem to the git dependency** (one commit): delete `crates/waveform`,
   `crates/waveform-egui` and `crates/waveform-raw`, add the three git dependencies, update
   `xtask` layers (the FerroWave crates count as allowed outside L0 dependencies),
   `plan/architecture.md`, ADR 0009's status line, and the handbook chapters that link to the moved
   files (34, 35, 38, 39, 40, 59, 71) so they point at the new repository.
6. **CI and tests** (below).
7. **Standalone FerroWave app**, first version for raw SPICE files (below).
8. **Digital formats:** VCD reader, then FST reader, then digital lanes reading them.
9. **Before going public:** make FerroWave public or publish it, and run the brand check over its
   history.

All steps happen on the new branch from `main`; steps 2 and 3 can each be merged to `main` on
their own before the repository exists, since they change no behaviour.

## Work before the split (the waveform extras and M11)
The waveform extras are being built now on `refactor/ui-components`, and M11 adds a pre- versus
post-layout overlay. Neither should wait for this plan, but to keep the move mechanical later they
should:
- Put all maths and data in `crates/waveform`: X-Y projection, sweep family grouping, digital lane
  and bus decoding, Y cursor readouts, note data and edits. No `ferroschem-*` or egui there.
- Keep drawing in the widget files (`paint.rs`, `interact.rs`, `keys.rs`, `spec.rs`,
  `analysis.rs`, `overview.rs`), taking `&mut WaveformUiState`, a plot theme and text sizes. Add no
  new uses of `FerroSchemUi`, `Session`, `crate::app` or `PalettePreset` there; anything the app
  must do goes out as a returned event and is handled in `viewer.rs`.
- **Live traces:** feed new samples through a core function that appends to a `Plot` (with the
  usual size caps), so FerroSchem's simulation delivery and the standalone app's file reload can
  both use it.
- **Digital lanes:** design the data so a VCD or FST reader can fill it. Those files hold value
  changes at times, not one value per analogue sample, so a change-list signal type (time, value,
  width for buses) fits better than stretching `DigitalLevel` onto the analogue X axis.
- Keep new saved fields serde-friendly with stable names, so saved views keep loading after the
  move.
- Keep FerroSchem-only wording out of `crates/waveform` doc comments.

## Can FerroWave run on its own as an app?
**Yes, once steps 2 and 3 are done.** The core already runs without FerroSchem: the CLI renders
plots to SVG and PNG today. What is missing is a window around the viewer and file readers that do
not live in `crates/sim`.

What the standalone app (`apps/ferrowave`, an eframe app like the FerroSchem desktop app) needs:
- **Opening files:** raw SPICE files first (`ferrowave-raw`), then VCD and FST. Open from a file
  dialog, by dropping a file on the window, or from the command line (`ferrowave out.raw`); recent
  files.
- **Its own shell:** a window with a menu (Open, Overlay, Reload, Export SVG/PNG/CSV, Theme), a
  signal browser on the side, and the `ferrowave-egui` widget filling the rest. Several open files
  as tabs.
- **Reload and live view:** watch the open file and reload it when a simulator rewrites it, using
  the same append path as live traces in FerroSchem.
- **Sessions:** save which signals, panes, cursors, notes and measurements are shown to a small
  JSON file next to the data, using the same saved view format FerroSchem stores.
- **Web build (later):** the core and widget are wasm-clean, so a browser build that opens files
  from disk is possible, as FerroSchem's web app does.

What it shares with FerroSchem: the core crate, the readers, the viewer widget, the plot themes and
the saved view format. What it does not share: FerroSchem's engine, panel host, component library,
commands and simulation runner. In FerroSchem nothing changes for the user: the same viewer opens
after a simulation, and a "Open in FerroWave" button could later hand a run to the standalone app.

Where it sits: step 7, right after the split, so after the merges named at the top. A first version for raw files is small (a window,
open and reload, a signal list) because the widget already does the plotting. VCD and FST come in
step 8.

## Git history
FerroSchem's own history is never rewritten: removing the moved crates is a normal commit.
For the new repository there are two ways:
- **Fresh start (recommended):** the first FerroWave commit imports the crates and names the
  FerroSchem commit they came from. History stays readable in FerroSchem, and nothing old is
  carried over. The viewer files are reshaped in step 2 anyway, so their old history says little.
- **Keep history:** filter a fresh copy of FerroSchem down to the moved paths (including the older
  `crates/ui-egui/src/waveform_*.rs` names) and push that as FerroWave's start. Checked on
  2026-12-13: none of the three older commits that name commercial simulators touch these paths,
  but the brand check must pass over the new history before it is pushed.

## CI and tests
- Tests move with their code: the core's unit tests and `tests/multi_plot.rs`, the raw reader's
  tests, and any widget-only tests. FerroSchem keeps the tests that check its wiring
  (`ui-egui/tests/sim_waveform_ui.rs`, `multi_corner_waveform.rs`, `waveform_analysis.rs`, the CLI
  `sim_cli.rs`, live ngspice tests).
- FerroWave's check: `cargo fmt --check`, `cargo clippy --workspace --all-targets`,
  `cargo test --workspace`, a `wasm32-unknown-unknown` build of the core and widget, the layers
  check (core has no egui) and the brand check.
- FerroSchem's full check stays as it is. Neither repository has CI workflow files today; adding a
  GitHub Actions workflow to both is open choice 5.

## Open choices for the user
1. **Names:** core crate `ferrowave` with crates `ferrowave-raw` and `ferrowave-egui` (proposed), or
   other names.
2. **Move the viewer too, or only the core?** Proposed: core, raw reader and viewer widget, so the
   standalone app is possible. Core only is less work but leaves the viewer in FerroSchem.
3. **Plain controls in the widget:** a small copy in `ferrowave-egui` (proposed, simpler) or taken
   from FerroSchem's component library through a trait.
4. **Git history:** fresh start (proposed) or keep the history of the moved files.
5. **CI:** add a GitHub Actions workflow to both repositories now, or keep running the check by
   hand.
6. **Creating the repository:** the user creates `ferro-eda/ferrowave` (private) or says yes to it
   being created.
7. **Standalone app timing:** right after the split (proposed), or after VCD and FST readers exist.
