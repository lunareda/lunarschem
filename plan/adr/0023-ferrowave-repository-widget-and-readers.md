# ADR 0023: FerroWave repository, viewer widget and file readers

Status: Accepted (2026-12-13). Amends ADR 0009, section 1. Plan: [ferrowave-split.md](../ferrowave-split.md).
Update (2026-12-13): FerroSchem uses the crates under their FerroWave names (`ferrowave`,
`ferrowave-raw`, `ferrowave-egui`), pinned to tag `v0.1.0`, rather than renamed back to the old names.

## Context
ADR 0009 built `crates/waveform` to move into a sibling repository, `ferro-eda/ferrowave`, with no API
changes. Since then the interactive viewer in `crates/ui-egui/src/waveform` has grown to about 8,500
lines, and the user wants FerroWave to run as an app of its own and to read digital VCD and FST files.
The viewer cannot move as it is: part of it reads `FerroSchemUi`, the `Session`, FerroSchem's theme, its
panel host and its layout snapshot.

## Decision
1. **Three FerroWave crates in this workspace first**, then moved to `ferro-eda/ferrowave` together:
   - `crates/waveform` (`ferroschem-waveform`, later `ferrowave`): the core, unchanged.
   - `crates/waveform-raw` (`ferroschem-waveform-raw`, later `ferrowave-raw`): the raw SPICE reader that
     was in `crates/sim`, with its own error type. `crates/sim` re-exports it.
   - `crates/waveform-egui` (`ferroschem-waveform-egui`, later `ferrowave-egui`): the viewer widget.
2. **Widget and host.** The widget holds the viewer state, the saved view, the plot painter,
   interaction, keys, cursors, notes, the analysis drawer, context menus and the overview strip.
   FerroSchem keeps the host: the panel and its header, the toolbar, the drawer tabs, the `.op` table,
   the dialog frame and the phone sheets.
3. **What the widget takes and gives.** The host passes plot colours (`PlotTheme`), chrome colours
   (`WaveChrome`) and a place to record control ids (`ControlSink`, implemented by FerroSchem for its
   layout snapshot). The widget has its own small copies of the plain controls it uses (menu button,
   select). The two named text styles (`panel_title`, `section_heading`) keep their names, and the
   widget falls back to egui's own sizes where a host has not registered them. Control ids, saved JSON
   field names and behaviour do not change.
4. **Layers.** The FerroWave crates depend only on each other and on outside crates, never on other
   `ferroschem-*` crates. Only `waveform-egui` uses egui, and only L4 may depend on it.
5. **The repository.** `ferro-eda/ferrowave` starts with one import commit that names the FerroSchem
   commit it came from (no carried-over history). FerroSchem then depends on it through git
   dependencies pinned to a tag, with a local
   patch in a folder above both checkouts while working on both.
6. **Readers live in FerroWave.** VCD and FST readers are built there, after a standalone FerroWave
   app; FerroSchem picks them up by bumping the tag and adding a `wave.load` command.

## Consequences
- The split is three commits in FerroSchem (widget and raw reader, then the git dependency, then the
  readers) and needs a hand check of the viewer after the first.
- Both repositories bump egui together, or Cargo builds two copies whose types do not match.
- While FerroWave is private, building FerroSchem needs read access to it, in CI too. FerroWave must be
  public or published before FerroSchem goes public.
