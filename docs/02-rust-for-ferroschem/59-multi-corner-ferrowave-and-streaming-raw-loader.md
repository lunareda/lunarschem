# 59. Multi-Corner FerroWave Overlays & Streaming/Downsampled Large `.raw` Loading

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

> **Where this lives in the code:**
> - [`crates/waveform/src/model.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/model/mod.rs), [`spec.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/spec.rs), [`layout.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/layout/mod.rs), [`layout_project.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/layout/project.rs), [`measure.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/analysis/measure.rs), [`render.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/render/mod.rs) — `Plot` corner/downsampling metadata, `TraceSpec.plot_index`, `build_multi_plot_layout`, `evaluate_multi_plot_cursors`, and `render_multi_plot_{svg,png}`
> - [`crates/sim/src/raw_stream.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave-raw/src/stream.rs) — bounded generic `BufRead` `.raw` streaming parser, column filter, online min-max envelope decimation, and `inspect_raw_reader`
> - [`crates/sim/src/corners.rs`](../../crates/sim/src/deck/corners.rs) — `CornerSpec`, `default_pvt_corners()` (`tt`/`ff`/`ss`), safety-checked `.lib`/`.temp`/`.param` rewriting (`apply_corner_to_deck`)
> - [`crates/engine/src/{sim.rs,sim_query.rs,registry.rs,script.rs}`](../../crates/engine/src/simulation/sim.rs) — `sim.load_raw` (`append`/`corner`/`max_points`/`signals`), `Session::load_raw_reader`, `sim.corners.{list,set,prepare,run}`, and multi-corner `sim.plot.render` / `sim.measure`
> - [`crates/ui-egui/src/{waveform/state,waveform/spec,waveform/paint,waveform/drawer,waveform/viewer,sim/corners,sim/panel}.rs`](../../crates/ui-egui/src/sim/corners.rs) — Corner strip chips, smart visual encoding, `Overlay .raw...`, `Downsampled` badge, and sequential async `Corners` runner
> - [`apps/ferroschem-desktop/src/platform_io.rs`](../../apps/ferroschem-desktop/src/platform_io.rs), [`apps/ferroschem-web/src/{bridge,file_io,file_io_wasm}.rs`](../../apps/ferroschem-web/src/bridge.rs), [`apps/ferroschem-cli/src/sim.rs`](../../apps/ferroschem-cli/src/simulate/sim.rs) — Desktop `BufReader` streaming up to 2 GiB, Web `append` bridge, and CLI `--overlay-raw` / `--max-points` / `--signals` / `--corner`

---

## 1. EDA Concept: PVT Corners, Adaptive Timesteps & Multi-Million-Point `.raw` Files

Real integrated circuit verification never simulates just one ideal operating point. Designers sweep **Process–Voltage–Temperature (PVT) corners**—typically `tt` (27 °C nominal), `ff` (-40 °C fast silicon / high supply), and `ss` (125 °C slow silicon / low supply)—and compare the resulting waveforms directly on the same plot axes.

Two realities make multi-corner simulation and large-circuit viewing subtle:

1. **Adaptive SPICE Timesteps Differ Across Corners:** Transient solvers adapt step sizes dynamically around switching edges. Under `ff`, a ring oscillator switches earlier than under `ss`, so point index `k` in `ff.raw` occurs at a completely different time than index `k` in `ss.raw`. You **cannot** zip samples by array index; each trace must carry its own source plot's `x_values()` and project independently onto a shared union X-axis range `[min(X_all), max(X_all)]`.
2. **Large Transient `.raw` Files Blow Past Naive RAM Limits:** A 5-million-point multi-node mixed-signal transient `.raw` file can exceed 500 MiB on disk. Reading the whole file into a `Vec<u8>` or retaining every raw point in memory causes multi-gigabyte allocations—while a 1,280 px screen can only show a few thousand distinct X buckets anyway. Yet naive skip-decimation (`step = N / M`) silently drops single-step clock glitches and narrow current spikes!

---

## 2. Multi-Plot Overlay Rendering & Measurement (`L0 crates/waveform`)

Every `Plot` now carries three backwards-compatible metadata fields (`#[serde(default)]`):

- `corner: Option<String>` — optional corner tag (`"tt"`, `"ff"`, `"ss"`, or overlay filename stem).
- `source_points: Option<usize>` — original number of points in the simulation plot before decimation.
- `downsampled: bool` — set when streaming envelope decimation was applied.

`WaveformDataset::compatible_plot_indices(primary_idx)` groups plots whose `x_kind()` (for example `time` vs. `frequency`) and complex-vs-real nature match so FerroWave never tries to overlay a `.tran` trace onto an `.ac` sweep.

Inside [`crates/waveform/src/layout_project.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/layout/project.rs):

- Each `TraceSpec` adds `plot_index: Option<usize>` (default `None` → primary plot).
- `build_multi_plot_layout(dataset, primary_plot_index, spec)` resolves each referenced plot's X vector once, computes the **union X domain** across every participating plot, and projects each trace against its own source plot's adaptive X vector—preserving exact alignment for both Linear transient plots and Log10 AC Bode overlays.
- `evaluate_multi_plot_cursors` evaluates dual A/B cursors across heterogeneous `(label, unit, xs, ys)` slices rather than assuming one shared `xs` slice.

---

## 3. Single-Pass Streaming `.raw` & Spike-Preserving Min-Max Decimation (`L1 crates/sim`)

[`crates/sim/src/raw_stream.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave-raw/src/stream.rs) replaces eager whole-file `.raw` buffering with a bounded generic reader `parse_raw_reader<R: BufRead, ...>(reader, &RawLoadOptions)`:

1. **`wasm32`-Clean Bounded Budgeting (`BudgetedReader`):** Wraps any `BufRead` (`Cursor<&[u8]>` in memory/WASM, `BufReader<File>` on Desktop/CLI) up to `MAX_STREAM_RAW_BYTES` (2 GiB) and `MAX_STREAM_SOURCE_POINTS` (50,000,000), failing with `SimError::LimitExceeded` rather than panicking or exhausting memory.
2. **Column Filtering Without Loading Unwanted Nets:** When `RawLoadOptions::signal_filter` is set (`--signals v(out),i(r1)` or engine `signals`), unselected variables in both Binary and ASCII `.raw` streams are read and immediately discarded without allocating `Vec<f64>` storage, while column `0` (`time`/`frequency`/sweep) is always preserved.
3. **Online Temporal-Order Min-Max Envelope Decimation:** When `npts > max_points_per_signal` (default `DEFAULT_DOWNSAMPLE_MAX_POINTS = 32,768`), samples stream directly into `downsample_buckets = cap / 2` uniform point-index buckets. Inside each bucket, each signal tracks its `(min_key, min_val, min_pt)` and `(max_key, max_val, max_pt)`. Flushing a bucket emits `(x_first, x_last)` for column `0` paired with temporal-ordered `(earlier_extremum, later_extremum)`—meaning:
   - Every trace across every corner/node keeps **equal length and monotonically increasing X**;
   - Narrow glitches (`1`-sample spikes) survive with 100% peak amplitude;
   - Memory stays proportional to `cap` (`32,768` pts), never `npts`.

---

## 4. Safe Corner Rewriting & Zero-Host Sequential Execution

- **`crates/sim/src/corners.rs`:** `apply_corner_to_deck` rewrites existing `.lib <path> <section>` lines (quoted or unquoted), replaces/inserts `.temp <T>` and `.param ...` cards cleanly before `.control` / `.end`, and runs `validate_deck_safety` on both input and output decks so user or AI corner edits can never inject `.control` shell escapes.
- **No New Host Traits for Sequential Multi-Corner Runs (`crates/ui-egui/src/sim/corners.rs`):** Instead of adding multi-run host traits across Desktop threads, Emscripten Web Workers, and `sim-bridge`, `FerroSchemUi::trigger_run_corners` calls `sim.corners.set` + `sim.corners.prepare`, stores pending corner decks in `SimUiState::corner_queue: VecDeque<PendingCornerRun>`, and dispatches them sequentially through the existing `PlatformRequest::RunSimulation` intent. Each completed corner calls `sim.load_raw` (`append: true`, `corner`) and kicks off the next corner—so **Desktop native `ngspice`, Web `ngspice-wasm`, Web `sim-bridge`, and Tier 2 headless tests** all get multi-corner runs identically!
- **A run finishes in any tab (`crates/ui-egui/src/sim/delivery.rs`):** `SimTab` is a struct of `&mut` borrows of one tab's `session`, `sim_ui` and `waveform_ui`. `sim_tab(tab_id)` builds it from the live fields or from a parked tab, so loading results, starting the next corner and plotting probes are written once. Borrowing separate fields of `FerroSchemUi` at the same time is allowed because the compiler can see they do not overlap. Only the caller touches the screen (panels, canvas view, error toast), so a background finish moves nothing.
- **Smart Visual Encoding (`crates/ui-egui/src/waveform/spec.rs`):** When one visible signal is overlaid across corners (or `Color by corner` is toggled on), each corner receives a distinct palette color; when two or more signals share a pane, each signal retains its own base color and corners vary by `LineStyle` (`Solid` → `Dashed` → `Dotted`), tagged `[corner]` in legend chips, hover tooltips, Cursor HUD, and the `Stats` drawer.
