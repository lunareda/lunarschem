# Chapter 75: The Waveform Extras

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

This round built the waveform viewer features that phase 8 of
[the UI components plan](../../plan/ui-components-plan.md) left for later: X-Y panes, sweep families,
logic lanes and buses, horizontal cursors, moving and editing notes, and the data side of live traces.
This chapter walks through the Rust ideas behind them.

## 1. Mental model

- **`crates/waveform`** holds every piece of maths and data: `digital.rs` (logic words and change
  lists), `sweep.rs` (grouping runs into a family), `live.rs` (appending samples), `notes.rs` (note
  edits and hit tests), and `layout_extra.rs` (lanes, X-Y and horizontal cursor geometry). SVG and PNG
  exports draw the extras in `render_extra.rs`.
- **`crates/ui-egui/src/waveform`** only paints and handles input: `paint_extras.rs`,
  `interact_extras.rs` and `menus_extras.rs`, with the state in `extras.rs`.

Keeping the split this strict is what lets the waveform crate move into its own repository later (see
[the split plan](../../plan/ferrowave-split.md)) without carrying any egui code along.

## 2. Logic as change lists, not samples

Simulator results have one value per analogue sample. Digital waveform files instead hold a value
change at a time. `DigitalTrace` uses the second shape:

```rust
pub struct DigitalChange {
    pub time: f64,
    pub value: LogicWord,
}

pub struct DigitalTrace {
    pub name: String,
    pub width: usize,
    pub changes: Vec<DigitalChange>,
}
```

`DigitalTrace::from_analog` turns an analogue node into changes with hysteresis (below 40% is low,
above 60% is high), so a slow edge does not chatter. `DigitalTrace::bus` merges several one-bit traces
into one word, most significant bit first, by walking all their change times in order. A future file
reader only has to fill `changes`. `format_word` writes a word in hex, binary or decimal, with `X` for
an unknown bit and `Z` when every bit floats.

`DigitalChange` derives `PartialEq` but not `Eq`: it holds an `f64`, and `f64` is not `Eq` because
`NaN != NaN`.

## 3. Picking a pane's shape with a tagged enum

Each pane now says how it is drawn:

```rust
#[derive(Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaneMode {
    #[default]
    Analog,
    Xy { x_signal: String },
    Lanes { #[serde(default)] radix: Radix },
}
```

`#[serde(tag = "kind")]` stores the variant name inside the object (`{"kind": "xy", "x_signal": ...}`),
and `#[serde(default)]` on the field in `PaneSpec` means saved views written before this change still
load as `Analog`. The layout builder dispatches on the mode with one `match`, and each branch fills a
different part of `LayoutPane`: `polylines` for traces, `own_x` plus polylines for X-Y, `lanes` for
logic.

## 4. Sweep families from run labels

A parameter sweep produces one plot per run, labelled like `rload=2.5k`. `parse_sweep_label` reads the
name and the value with its SI suffix. The value goes through a decimal string (`"2.5e3"`) before
`parse`, because multiplying `2.5 * 1e-6` in floating point gives `2.4999999999999998e-6`, which would
show up in labels and sort keys. `sweep_family` only reports a family when at least two runs name the
same parameter, and sorts them by value. Colours run along a gradient between three theme colours, so
nearby values get nearby colours, and a clicked curve is drawn bold while the others fade.

## 5. Hit testing in plot pixels

Dragging notes and cursors needs "what is under the pointer". The answers live in the waveform crate
and work in plot pixels, so the export code and any other front end can use them:

- `note_at(notes, x, y, char_w, line_h)` checks the note text box and its anchor point.
- `nearest_polyline(pane, x, y, max_dist)` measures the distance from the pointer to each line segment.
- `pane_value_at(pane, y_px)` turns a pixel row back into a value on the left axis, linear or log.

Each `LayoutNote` keeps `source`, the index of the note it came from, so the viewer can edit the right
entry in `analysis.notes` even when some notes are not drawn.

The viewer calls its extras handler before the usual one and skips the usual one when the extras used
the input. That keeps a note drag from also starting a box zoom.

## 6. Editing text in place, and drafts that survive typing

Double-clicking a note puts a `TextEdit` over it with `ui.put(rect, ...)` and asks for focus by id.
When the field loses focus the text is saved through `PlotNote::set_text`, which trims it and refuses
empty text; Escape drops the edit.

The notes list in the side panel edits text too. Saving on every keystroke would not work there,
because trimming would eat a space as it is typed. Instead the draft is kept in egui's temporary
memory under an id per row, and saved when the field loses focus:

```rust
let draft_id = ui.id().with(("note_draft", idx));
let mut text = ui
    .data(|d| d.get_temp::<String>(draft_id))
    .unwrap_or_else(|| note.text.clone());
```

## 7. Live traces

`append_samples(plot, rows)` adds rows to a plot in place. Each row holds one value per signal, X
first in the plot's order; X must not go backwards. Past the per-signal limit, every second sample is
dropped, so a long run keeps its whole span at a coarser step. The engine wraps this in
`begin_live_results`, `append_live_results` and `end_live_results`, and the viewer keeps the zoom while
`sim_live()` is true. No simulator sends partial results yet, so nothing calls these during a run
today; they are ready for that and for a file that grows while it is open.

## 8. Things to remember

- Store logic as change lists; convert analogue data into them once.
- Use a tagged serde enum with a default for a mode that saved data must keep.
- Parse decimal text through a string when float maths would add noise.
- Keep hit tests in the data crate, in plot pixels.
