# Chapter 39 — FerroWave Expressions, Minor Grids, and Dual Axes

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

> **Milestone:** M8 — Teaching Phase 4B.1 (`crates/waveform`)  
> **Key files:** [`crates/waveform/src/units.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/model/units.rs), [`expr.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/expr/mod.rs), [`expr_eval.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/expr/eval.rs), [`spec.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/spec.rs), [`layout.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/layout/mod.rs), [`layout_project.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/layout/project.rs), [`render.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave/src/render/mod.rs)

---

## 1. Concept & Mental Model

A raw `.raw` file only stores the variables SPICE recorded directly (`v(vin)`, `v(vout)`, `i(v1)`, `@r1[i]`). Engineers constantly inspect **derived quantities** and need **dense, readable grids**:

1. **Non-SI units vs. engineering prefixes:** Applying SI prefixes (`m`, `u`, `k`) blindly to `"dB"` or `"deg"` turns `0.5 dB` into `500mdB`. Separating ratio/angle units (`dB`, `deg`, `°`, `%`, `rad`) in `format_si` keeps Bode labels clean.
2. **Adaptive major + minor ticks:** Instead of hard-coding 5 or 7 gridlines regardless of panel size, `build_plot_layout` computes target tick counts from pixel dimensions (`total_w / 85`, `pane.h / 36`) and attaches minor subdivisions (`4` for step mantissa `2`, `5` for `1`/`5`, and `2..9` per decade on `Log10` axes — promoting `2` and `5` to labeled major ticks when zoomed narrower than `1.5` decades).
3. **Dual-axis Bode overlay & Log-Y:** A single `PaneSpec` can host left-axis (`YAxisSide::Left`, e.g. Magnitude `dB` solid) and right-axis (`YAxisSide::Right`, e.g. Phase `deg` dashed) traces with independent Y ranges, `ScaleMode`, and tick steps (`PaneSpec::bode_overlay`).
4. **Single-point DC rendering:** A 1-point operating-point plot (`n == 1`) used to be skipped because `points.len() < 2`. Projecting `n == 1` into a 2-point horizontal line spanning `[rect.x, rect.right()]` ensures scalar DC levels plot cleanly.
5. **Bounded trace-math expressions:** `resolve_trace_signal` first tries an exact signal lookup (`O(n)` zero-parse fast path), then falls back to a depth- and token-capped recursive-descent expression parser (`v(a) - v(b)`, `v(a, b)`, `v(out) * i(r1)` aliasing `@r1[i]`, `db()`, `ph()`, `abs()`, `d()`, `integ()`, and SPICE literal suffixes like `500m`, `2k`, `1meg`).

---

## 2. Key Rust Patterns Used

### A. Serde Field Defaults for Backward-Compatible Specs
Adding new styling and axis fields (`line_width`, `line_style`, `y_axis`, `visible`, `y_scale`, `show_minor_grid`) with `#[serde(default = "...")]` keeps existing JSON plot requests valid while unlocking full customization via `PaneSpec::new` and `PaneSpec::bode_overlay`.

### B. Bounded Recursive-Descent Parsing (`MAX_EXPR_LEN`, `MAX_EXPR_TOKENS`, `MAX_EXPR_DEPTH`)
Hostile expressions (deeply nested parentheses `((((...))))`, oversized strings, or division by zero) never crash or blow the call stack:
- `tokenize` rejects inputs above `MAX_EXPR_LEN = 512` and `MAX_EXPR_TOKENS = 256`.
- `parse_expr(..., depth)` rejects nesting deeper than `MAX_EXPR_DEPTH = 24`.
- Division by zero yields `f64::NAN` / `Complex64::new(NaN, NaN)` rather than panicking.

### C. Splitting Growing Modules Along Natural Boundaries
When `expr.rs` and `layout.rs` crossed ~700 lines, arithmetic/function kernels moved into private `expr_eval.rs` and coordinate projection + min-max decimation moved into private `layout_project.rs` — keeping every module cohesive and easy to read.

---

## 3. Verification
- Unit tests in `crates/waveform/src/{units,expr,layout,render}.rs` verify clean `dB`/`deg` formatting, adaptive major+minor linear/log ticks, `v(a, b)` / `v*i` / `db()` / `ph()` / `d()` / `integ()` expressions, hostile expression bounds, dual-axis Bode overlay SVG/PNG output, `PlotTheme::HighContrastDark`, and single-point DC lines.
