# Chapter 71: Waveform Analysis, Cached Results and Saved Views

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

Phase 8 of [the UI components plan](../../plan/ui-components-plan.md) turned the waveform viewer into a
tool for daily analysis: cursors that snap, saved measurements, a spectrum with distortion, notes on the
plot and a view that comes back with the design. This chapter walks through the Rust ideas behind it.

## 1. Mental model

The work is split by layer, as everywhere in FerroSchem:

- **`crates/waveform` (L0)** does the numbers and knows nothing about egui: `timing.rs` (rise time,
  period, overshoot and the rest), `spectrum.rs` (resampling and the FFT), new expression functions in
  `expr_eval.rs`, and notes in the renderer-agnostic layout (`layout_notes.rs`).
- **`crates/ui-egui/src/waveform` (L4)** keeps what the user chose and draws it: `analysis.rs` holds the
  rows, notes and settings, `drawer_analysis.rs` draws the tabs, `toolbar.rs` the icon toolbar, `keys.rs`
  the shortcuts and `view.rs` the saved view.

Because the numbers live at L0, the CLI or a script can reuse them later without pulling in a GUI.

## 2. A measurement is a pure function

```rust
pub fn measure(
    kind: MeasureKind,
    trace: (&[f64], &[f64]),
    reference: Option<(&[f64], &[f64])>,
    window: Option<(f64, f64)>,
    params: &MeasureParams,
) -> Option<f64>
```

It borrows slices, returns `Option<f64>` (a ramp that never crosses 90 % has no rise time, which is not an
error), and never panics. Slices make it cheap to call for every corner of an overlay: each corner's plot
has its own X grid, so each is measured on its own samples.

## 3. Results cached by what they were computed from

A frame runs about sixty times a second; measurements must not. The cache key is a tuple of everything a
result depends on:

```rust
type ResultsKey = (u64, u64, Vec<usize>, Option<(u64, u64)>);
//                 data    rows  corners   cursor bits, only if a row uses them
```

`rows_generation` is bumped whenever a row is added or removed, so the rows themselves need no `Eq`.
Cursors take part only when a row uses the cursor window, so dragging a cursor does not recompute rows
that measure the whole run. `f64` is not `Eq`; `to_bits()` makes an exact, hashable stand-in.

## 4. The spectrum of an uneven time step

A simulator's time step changes as the circuit moves. An FFT needs even spacing, so the trace is first
resampled onto a power-of-two grid by linear interpolation, then windowed (Hann by default) and
transformed with a small radix-2 FFT. A window spreads each tone over a few bins, so each harmonic's
amplitude is the energy summed around its peak, divided by the window's equivalent noise bandwidth. The
test checks both halves: a pure tone gives one line, and a known 1 % third harmonic reads back.

## 5. Notes that follow the curve

A note anchored to a trace stores the trace's expression and an X value, not a Y value:

```rust
pub enum NoteAnchor {
    Point { pane: usize, x: f64, y: f64 },
    Trace { expr: String, x: f64 },
}
```

When the plot is built, the Y value is read from the trace at that X, so the note stays on the curve after
a zoom or a rerun. The layout turns notes into pixels once, and the egui painter, the SVG writer and the
PNG writer all draw from that one layout, which is why notes appear in exports with no extra code.

## 6. A saved view that survives damage

The view is kept per design in the app's settings, keyed by the design's path, so the design file stays
untouched. Reading it uses the same rule as the panel layout: every field reads on its own.

```rust
impl<'de> Deserialize<'de> for WaveformView {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(d)?;
        Ok(Self::from_value(&value).unwrap_or_default())
    }
}
```

`from_value` reads lists element by element, so one unreadable note costs that note only, and a trace
the new results no longer have is dropped when the view is applied.

## 7. Practice

1. Add a "pulse width" measurement to `MeasureKind` and its label, unit and computation.
2. Make the overview strip show every visible trace, each in its own colour.
3. Why does the results cache key hold the corner indices as a `Vec<usize>` rather than a count?
