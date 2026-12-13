# FerroWave Core: Datasets, Measurements, and Renderer-Agnostic `PlotLayout`

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

In M8 Teaching Phase 1 we created [`crates/waveform`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/lib.rs) (`ferroschem-waveform`) as an **extract-ready library at layer `L0`** with zero dependencies on any other `ferroschem-*` crate.

---

## 1. Enforcing a Clean Library Boundary via `xtask layers`

In [`xtask/src/main.rs`](../../xtask/src/main.rs), `("waveform", 0)` sits at layer `0` alongside `("core", 0)`. Because `cargo xtask layers` rejects any `ferroschem-*` dependency at the same or higher layer, `crates/waveform` **cannot accidentally depend on `ferroschem-core`**, `netlist`, or `ui-egui`. Whenever we spin out the standalone `ferro-eda/ferrowave` repository, `crates/waveform` moves with zero API rewrites.

---

## 2. Binary Search (`partition_point`) & Slice Safety

When evaluating dual A/B cursors at an arbitrary timestamp `x`, [`value_at_x`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/analysis/measure.rs) does not scan the entire array linearly. Because SPICE time/frequency axes are monotonically ascending, Rust's standard-library [`slice::partition_point`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/analysis/measure.rs) finds the bracketing index in $O(\log N)$ time, and every array lookup uses `.get()` instead of `xs[i]` so malformed inputs never panic.

---

## 3. Min-Max Pixel-Column Decimation

A long transient run can easily contain 500,000+ points, while a chart on screen is only ~800 pixels wide. Plotting every single vertex wastes CPU/GPU time, yet naive stride sampling ("take every 100th point") silently **deletes narrow glitches and ringing spikes**.

In [`project_and_decimate`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/layout/mod.rs), once a trace exceeds `4 * width` vertices, samples falling into the same horizontal pixel column are collapsed into a 4-point envelope `(first, min, max, last)`. Vertex count stays bounded to `<= 4 * width`, and every vertical excursion remains visibly intact.

---

## 4. One `PlotLayout` Shared Across SVG, PNG, and `egui`

Just as `crates/render` produces a renderer-agnostic `Scene2d`, `crates/waveform` separates layout computation (`build_plot_layout(&plot, &spec) -> PlotLayout`) from pixel/XML emission:

- `PlotSpec::from_signals` automatically splits complex AC frequency sweeps into a **2-pane Bode layout** (Magnitude in `dB` + Phase in `deg` on a `Log10` X axis).
- [`render_plot_svg`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/render/mod.rs) emits standalone clipped XML `<svg>` for crisp docs/CLI export.
- [`render_plot_png`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/render/mod.rs) rasterizes offscreen via `tiny-skia` + our pure-Rust [`stroke_text`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/render/stroke_text.rs) glyph table (`wasm32`-clean, zero OS font lookups) so AI agents and headless tests can inspect waveform plots visually.
- In Phase 4, `crates/ui-egui` will paint the exact same `PlotLayout` interactively with `egui::Painter`.
