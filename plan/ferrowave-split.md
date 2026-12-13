# Plan: FerroWave as Its Own Repository and App

Status: **steps 1 to 5 done (2026-12-13)** on the branch `refactor/ferrowave-split`, started from
`main` at `bdf105a`. FerroWave `v0.1.0` (commit `f3fd8ad`) is tagged and FerroSchem builds against it.
Next: ask the user before merging this branch into `main`, then the standalone app (step 6).

Decisions already taken (user, 2026-12-13):
- **Names:** core crate `ferrowave`, raw SPICE reader `ferrowave-raw`, viewer widget
  `ferrowave-egui`; later readers `ferrowave-vcd` and `ferrowave-fst`; the app `ferrowave`.
- **The viewer moves too**, as a widget crate, so FerroWave can run as an app of its own.
- **The widget has its own small copy** of the plain controls it uses (button, menu, select, search
  box), drawn to look the same as FerroSchem's.
- **Fresh history:** the new repository starts with one import commit that names the FerroSchem
  commit it came from. FerroSchem's history is never rewritten.
- **Claude creates `ferro-eda/ferrowave`** (private).
- **The standalone app is built right after the split.**
- **The VCD and FST readers are built in the FerroWave repository**, and FerroSchem uses them from
  there.
- **Link:** FerroSchem depends on FerroWave through a git dependency pinned to a tag, with a local
  patch while working on both.

Decided (2026-12-13): **CI** on both repositories (see "CI" near the end).

Rules for every commit in both repositories: no minor commits (one meaningful commit per step), no
commercial product names in files, code, comments or messages (the brand check runs before each
commit and push), never force-push or rewrite history, a `Co-authored-by` line for the user, and
ask the user before any merge into `main`.

## Why
[ADR 0009](./adr/0009-ngspice-simulation-waveform-viewer-and-component-library.md) built
`crates/waveform` to move into a sibling repository, `ferro-eda/ferrowave`, with no API changes,
and promised digital VCD and FST support there.
[ADR 0010](./adr/0010-scripting-pdk-parity-and-signoff-roadmap.md) plans multi-corner overlays and
pre- versus post-layout comparison in FerroWave. A repository of its own gives FerroWave its own
releases and an app that opens simulation results without FerroSchem, while FerroSchem keeps the
same viewer it has today.

## What is there today (read on `main` at `bdf105a`)

| Part | Where | Size | Ties to FerroSchem |
|---|---|---|---|
| Core: data model, units, measurements, expressions, spectrum, timing, digital traces and buses, sweep families, live append, notes, plot layout, SVG/PNG export | `crates/waveform` (`ferroschem-waveform`) | about 8,700 lines with tests | None. Depends only on `serde`, `thiserror`, `tiny-skia`; `cargo xtask layers` keeps it at L0. |
| Raw SPICE reader (binary and ASCII `.raw`, streaming, downsampling) | `crates/sim/src/raw.rs`, `raw_stream.rs` | about 1,500 lines | Light: `SimError` (about 80 places) and `MAX_RAW_BYTES`. |
| Interactive viewer | `crates/ui-egui/src/waveform/` (24 files) | about 8,500 lines | Heavy in six files, light or none in the rest (below). |

Viewer files and what ties them to FerroSchem:
- **No ties:** `analysis.rs`, `export_csv.rs`, `extras.rs`, `interact_extras.rs`, `keys.rs`,
  `paint_extras.rs`, `spec_extras.rs`, `view.rs`, `interact.rs` (one constant from `phone.rs`).
- **Theme, text sizes, control ids or plain controls only:** `paint.rs`, `spec.rs`, `overview.rs`,
  `menus.rs`, `menus_extras.rs`, `drawer_analysis.rs`, `options.rs` (also the canvas palette),
  `state.rs` (also the app's view mode enum, and the dialog and phone state types).
- **Tied to the app** (`FerroSchemUi`, the `Session`, the panel host, sheets): `viewer.rs`,
  `toolbar.rs`, `drawer.rs`, `op_table.rs`, and the drawing halves of `dialog.rs` and `phone.rs`.
  The other halves of those two (the `AxisEditDialog` and `WaveformPhone` state) are widget state.

Users of the core: `crates/sim`, `crates/engine` (MCP plot images), `crates/ui-egui`,
`apps/ferroschem-cli`, and the web and desktop apps through `ui-egui`.

## The finished picture
```
ferro-eda/ferrowave  (new, private)          ferro-eda/ferroschem
  crates/ferrowave        core                  Cargo.toml: git dependencies on ferrowave,
  crates/ferrowave-raw    raw SPICE reader        pinned to a tag
  crates/ferrowave-vcd    VCD reader            crates/sim     uses ferrowave-raw
  crates/ferrowave-fst    FST reader            crates/engine  wave.load uses all three readers
  crates/ferrowave-egui   viewer widget         crates/ui-egui hosts ferrowave-egui in its panel,
  apps/ferrowave          the standalone app                   window, phone sheets and toolbar
  xtask/                  layers + brand check
```
Licence GPL-3.0-or-later with SPDX headers, `LICENSE`, `NOTICE`, `TRADEMARK.md`, the same lints
(`unsafe_code = "forbid"`, no `unwrap`, `expect` or `panic`), the same "never crash" rules for
hostile files, and the "no commercial names" rule with its brand check.

## Step 1: prepare (FerroSchem, branch `refactor/ferrowave-split`)
**Done (2026-12-13), with steps 2 and 3 and FerroSchem's CI in one commit.**
- Write ADR 0023 "FerroWave repository, widget and readers" that amends ADR 0009: the crate list,
  the widget and host line, the git dependency, the readers living in FerroWave.
- Update `plan/architecture.md` and `plan/STATUS.md`.
- Goes in the same commit as step 2.

## Step 2: split the viewer into a widget crate (FerroSchem)
**Done (2026-12-13).** As built, three details differ from the text below:
- Typography: in place of a `WaveText` value, the widget uses two named egui text styles
  (`panel_title`, `section_heading`). A host that registers them keeps its own sizes; otherwise
  every entry point of the widget registers them from egui's body size first.
- `Session` calls: none of the moved files called the session, so no `WaveEvent` was needed yet.
  The host's `viewer.rs` still turns the toolbar's actions into session calls. `WaveEvent` comes
  with the standalone app in step 6, which needs the same actions.
- `SearchBox` was not needed; the widget has `menu_button`, `Select` and the shared menu flag.
`ui-egui/src/waveform/mod.rs` re-exports the widget's modules under their old paths, so the host
code and the tests did not change their imports.
New crate `crates/waveform-egui` (`ferroschem-waveform-egui`), depending only on `egui`, `serde`
and `ferroschem-waveform`.

**Moves into the widget:** the no-ties and light files above, plus `AxisEditDialog` and its form
body from `dialog.rs`, and `WaveformPhone`, `CURSOR_GRAB` and the touch gesture logic from
`phone.rs`. `WaveformUiState` and the saved `WaveformView` move with `state.rs` and `view.rs`.

**Stays in FerroSchem as the host:** `viewer.rs` (the panel, its header, stale and live badges,
export file names), `toolbar.rs`, `drawer.rs` (the tab frame), `op_table.rs` (it links to the
schematic), the dialog frame and sheet around the axis form, the phone bar and sheets, and the map
from FerroSchem's theme and canvas palette to plot colours.

**What replaces each tie:**
- `UiTheme` → a small `WaveChrome` value (text, muted text, accent, danger, subtle border and
  raised surface colours) and the plot palette, both filled in by the host each frame.
- Typography helpers → a `WaveText` value (title, heading, label and code font sizes).
- `ShellLayoutSnapshot` → a `ControlSink` trait with `register(id)` and `register_rect(id, rect)`.
  FerroSchem implements it for `ShellLayoutSnapshot`. Control ids stay exactly as they are, so
  the web bridge, agent tests and layout snapshots keep working.
- `menu_button`, `mark_menu_open`, `Select`, `SearchBox`, `INPUT_MARGIN` → small copies in
  `waveform-egui/src/controls.rs`. The "a menu is open" flag uses one shared egui id that the
  widget defines and FerroSchem's Esc handling reads, so Esc still closes a waveform menu first.
- `WaveformViewMode` → the widget's own `Placement` enum (docked, floating, window, full page,
  closed); FerroSchem maps its mode onto it.
- `ferroschem_render::PalettePreset` and `UiThemeId` → the host resolves them to a `PlotTheme`
  before calling the widget.
- `Session` calls → inputs (dataset, revision, stale, live) and returned `WaveEvent`s (export SVG,
  PNG or CSV, open a `.raw` as overlay, probe, view saved, open Simulation Setup). The host acts
  on them, as panels already do with `PanelEvent`.

**Checks:** `cargo xtask layers` learns about the FerroWave crates: they may depend only on each
other and never on other `ferroschem-*` crates, and only `waveform-egui` may use egui. Any layer
may depend on the non-UI ones; only L4 may depend on `waveform-egui`. `cargo xtask ui-components`
drops its `waveform/paint.rs` exception, since that file leaves `ui-egui`.

**Saved data:** the JSON field names of saved views, notes and measurements do not change, so the
user's saved views still load. One test loads a saved view written before the split.

**Hand check by the user after this step:** the waveform viewer docked, floating, full page and in
its own window, on a phone, with multi-corner overlays, notes, cursors and saved views.

## Step 3: move the raw SPICE reader (FerroSchem)
**Done (2026-12-13).** The crate's modules are `bytes` and `stream`. `sim::raw` is now a thin
wrapper with the old names that maps `RawError` to `SimError`, and has the test that a damaged
file reaches the engine as a `SimError`.
New crate `crates/waveform-raw` (`ferroschem-waveform-raw`) with `raw.rs` and `raw_stream.rs`, its
own `RawError` and size limit. `crates/sim` re-exports `parse_raw_bytes`, `parse_raw_file` and the
rest and turns `RawError` into `SimError`, so the engine, CLI, desktop and web code do not change.
Steps 2 and 3 can be one commit or two; each leaves the full check passing.

Ask the user before merging this branch into `main`.

## Step 4: create `ferro-eda/ferrowave` and import (FerroWave)
1. Create the private repository `ferro-eda/ferrowave` (user's yes, 2026-12-13).
2. One import commit: `crates/ferrowave` (from `crates/waveform`), `crates/ferrowave-raw`,
   `crates/ferrowave-egui`, a workspace `Cargo.toml` with the same lints and egui version,
   `xtask` with `layers` and `brand-check`, `README.md`, `AGENTS.md` and `CLAUDE.md` with the same
   rules, `LICENSE`, `NOTICE`, `TRADEMARK.md`, and `ATTRIBUTION.md` for anything ported. The
   message names the FerroSchem commit the files came from.
3. Package names become `ferrowave`, `ferrowave-raw` and `ferrowave-egui`. Code inside FerroWave
   uses `ferrowave::`; nothing else changes.
4. The full check passes there; tag `v0.1.0`.

## Step 5: FerroSchem switches to the git dependency
Done (2026-12-13), one commit in FerroSchem, in the form the user gave:
```toml
[workspace.dependencies]
ferrowave      = { git = "https://github.com/ferro-eda/ferrowave.git", tag = "v0.1.0" }
ferrowave-raw  = { git = "https://github.com/ferro-eda/ferrowave.git", tag = "v0.1.0" }
ferrowave-egui = { git = "https://github.com/ferro-eda/ferrowave.git", tag = "v0.1.0" }
```
- The crates keep their FerroWave names, so the code says `use ferrowave::...` (the earlier idea of a
  `package =` rename was dropped). FerroWave grouped its files into folders before the tag, so
  FerroSchem's host now uses the widget's new module paths, such as `waveform::state::saved_view`.
- Delete `crates/waveform`, `crates/waveform-egui` and `crates/waveform-raw`; update `xtask`
  layers (the FerroWave crates become outside dependencies; `ferrowave-egui` counts as a UI crate),
  `plan/architecture.md`, ADR 0009's status line, and the handbook chapters that link to moved
  files (34, 35, 38, 39, 40, 59, 71) so they point at the FerroWave repository.
- `Cargo.lock` records the exact FerroWave commit, so builds repeat.
- **Working on both at once:** keep both checkouts in one parent folder and put the patch in a
  `.cargo/config.toml` in that parent folder, outside both repositories. Cargo reads config files
  from every folder above the project, so nothing is committed:
  ```toml
  # <parent>/.cargo/config.toml
  [patch."https://github.com/ferro-eda/ferrowave.git"]
  ferrowave      = { path = "ferrowave/crates/ferrowave" }
  ferrowave-raw  = { path = "ferrowave/crates/ferrowave-raw" }
  ferrowave-egui = { path = "ferrowave/crates/ferrowave-egui" }
  ferrowave-vcd  = { path = "ferrowave/crates/ferrowave-vcd" }
  ferrowave-fst  = { path = "ferrowave/crates/ferrowave-fst" }
  ```
- **Versions:** `0.x` semantic versions. A FerroWave change that FerroSchem needs gets a tag, then
  FerroSchem bumps the tag in one commit. Breaking changes bump the minor number while below 1.0.
- **egui:** both repositories use the same egui version (0.31 today) and bump it together, or
  Cargo builds two copies whose types do not match.
- **Private repositories:** a build needs GitHub access to `ferro-eda/ferrowave` while it is
  private; `net.git-fetch-with-cli = true` lets Cargo use the normal git credentials. FerroWave
  must be public, or published to crates.io, before or with FerroSchem going public.
- Other ways, not chosen: a git submodule (easy to leave on the wrong commit), crates.io (every
  change waits on a publish; a good later step once the API settles).

Ask the user before merging into `main`.

## Step 6: the standalone FerroWave app (FerroWave, right after the split)
`apps/ferrowave`, an eframe app, tag `v0.2.0`.
- **Open files:** raw SPICE files from a file dialog, by dropping a file on the window, or from the
  command line (`ferrowave out.raw`). Recent files. Overlay another file onto the open one, as
  FerroSchem's "Overlay .raw" does.
- **Window:** a menu (Open, Overlay, Reload, Export SVG, PNG and CSV, Theme, text size), a signal
  browser on the side (the hierarchy tree the widget already has), and the widget filling the
  rest. Several files as tabs.
- **Reload and live view:** watch the open file and reload it when a simulator rewrites it, using
  the core's live append so the view and cursors stay put.
- **Sessions:** save the shown signals, panes, cursors, notes and measurements to a small JSON file
  next to the data, in the same saved view format FerroSchem uses, and load it on open.
- **Headless:** `ferrowave render <file> --signal <name> -o plot.svg` for scripts, using the
  core's SVG and PNG export.
- **Themes:** the same plot themes as FerroSchem, with a dark default.
- **Never crash:** hostile file sizes and values are capped as in FerroSchem; a bad file shows a
  message and keeps the window open.
- **Later:** a web build that opens files from disk (the core and widget are wasm-clean), and an
  "Open in FerroWave" button in FerroSchem that hands a run to the app.

What the app shares with FerroSchem: the core, the readers, the widget, plot themes and the saved
view format. What it does not have: FerroSchem's engine, commands, panel host, component library
and simulation runner.

## Step 7: VCD reader (FerroWave)
`crates/ferrowave-vcd`, tag `v0.3.0`.
- Our own reader, since the text format is small and our own code keeps the hostile-input caps
  (file size, number of signals, changes per signal, scope depth, bus width) in one place.
- Reads the header (timescale, scopes, variables of any width, aliases that share an id) and the
  value changes into `DigitalTrace`s, which already store changes over time the way VCD does.
  `real` variables become analogue signals.
- **The data model gains a home for digital traces:** `WaveformDataset` gets a digital group per
  plot (name, scope path, traces), so one dataset can hold analogue plots, digital traces or both.
  New fields are optional in the saved JSON, so older saved data still loads.
- The widget draws them in the digital lanes it already has; the app opens `.vcd` files.

## Step 8: FST reader (FerroWave)
`crates/ferrowave-fst`, tag `v0.4.0`.
- FST is a compressed binary format, so this uses the `fst-reader` crate (safe Rust,
  BSD-3-Clause, GPL-compatible; recorded in `ATTRIBUTION.md`) behind a thin layer that fills the
  same digital groups as the VCD reader and applies the same caps.
- Check before starting: that `fst-reader` builds for `wasm32-unknown-unknown`. If it does not,
  FST files open only in the desktop builds.
- The app opens `.fst` files.

## Step 9: FerroSchem picks up the readers (FerroSchem)
Done on `feat/wave-load-vcd-fst` (2026-12-13), against tag `v0.3.0`: FerroWave shipped both
readers in that one tag, so there is no `v0.4.0`. `path` is read only outside the browser.
The plan as written:

One commit after FerroWave tags `v0.4.0`:
- Bump the FerroWave tag and add `ferrowave-vcd` and `ferrowave-fst` as git dependencies.
- A new engine command `wave.load` (`path` or `bytes`; `format`: auto by extension, `raw`, `vcd`
  or `fst`; `append` and `corner` as `sim.load_raw` has). `sim.load_raw` stays and calls it, so
  scripts, the CLI and agents keep working. MCP and the Python SDK get it through the command list.
- Desktop and web open dialogs accept `.vcd` and `.fst` next to `.raw`; the viewer shows the
  digital groups in its lanes next to analogue traces.
- This is how FerroSchem shows results from a digital simulation of a Verilog netlist it wrote, or
  digital outputs written by ngspice's mixed-signal models.
- A handbook chapter on reading VCD and FST and on how FerroSchem uses FerroWave.

Ask the user before merging into `main`.

## Tests
Few and meaningful, as `AGENTS.md` asks; tests move with their code.
- **Step 2:** the existing viewer tests in `ui-egui/tests/` (`sim_waveform_ui.rs`,
  `multi_corner_waveform.rs`, `waveform_analysis.rs`) keep passing unchanged, since control ids and
  behaviour do not change. New: one test that a saved view written before the split still loads.
- **Step 3:** the raw reader tests move with it; `sim` keeps one test that a `.raw` error reaches
  the engine as a `SimError`.
- **Step 4:** FerroWave's full check: `cargo fmt --check`, `cargo clippy --workspace
  --all-targets`, `cargo test --workspace`, a `wasm32-unknown-unknown` build of the core, raw
  reader and widget, `cargo xtask layers` (the core and readers have no egui) and
  `cargo xtask brand-check`.
- **Step 5:** FerroSchem's full check passes with the git dependency and with the local patch.
- **Step 6:** the app opens a real ngspice `.raw` file headless and renders it to SVG; a cut-off or
  oversized file gives an error, not a crash.
- **Steps 7 and 8:** each reader reads a small real file from an open-source simulator correctly,
  buses and aliases included, and a cut-off file and an over-the-cap file give errors. VCD and FST
  files of the same run give the same traces.
- **Step 9:** `wave.load` on a `.vcd` and an `.fst` file, and `sim.load_raw` still working.
- Live ngspice tests stay in FerroSchem.

## CI (decided: both repositories, user, 2026-12-13)
CI means GitHub runs the full check by itself on every push and shows a green tick or a red cross
on the commit. FerroSchem's workflow is `.github/workflows/check.yml`: formatting, lints with
warnings as errors, tests, the layer and UI-component rules, the brand check on files and on the
pushed commit messages, and the browser build. FerroWave gets the same workflow when it is created
in step 4. Private repositories get a monthly allowance of free build minutes, and a full FerroSchem
check takes several minutes. Once FerroSchem depends on FerroWave by git (step 5), its CI needs read
access to the private FerroWave repository through a deploy key or token; the user is asked before
that is set up. The live ngspice and PDK tests stay out of CI, as they skip when ngspice is missing.

## Order and merges
| Step | Repository | Tag | Merge into `main` |
|---|---|---|---|
| 1 to 3: ADR, widget crate, raw reader crate | FerroSchem | | ask the user |
| 4: create the repository, import | FerroWave | `v0.1.0` | |
| 5: git dependency | FerroSchem | | ask the user |
| 6: standalone app | FerroWave | `v0.2.0` | |
| 7: VCD reader | FerroWave | `v0.3.0` | |
| 8: FST reader | FerroWave | `v0.3.0` (with step 7) | |
| 9: FerroSchem uses the readers | FerroSchem | | ask the user |

FerroWave work goes on its `main`, one commit per step. FerroSchem work goes on
`refactor/ferrowave-split`, with a new branch for step 9 if that one is merged by then.
