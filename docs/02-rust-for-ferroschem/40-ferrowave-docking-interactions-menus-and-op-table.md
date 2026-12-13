# Chapter 40 — FerroWave Docking, Interactions, Context Menus & DC `.op` Table

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

> **Milestone:** M8 — Teaching Phase 4B.2 (`crates/ui-egui`)  
> **Key files:** [`waveform/state.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave-egui/src/state/mod.rs), [`waveform/spec.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave-egui/src/spec/mod.rs), [`waveform/interact.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave-egui/src/interact/mod.rs), [`waveform/paint.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave-egui/src/paint/mod.rs), [`waveform/menus.rs`](https://github.com/ferro-eda/ferrowave/blob/v0.1.0/crates/ferrowave-egui/src/menus/mod.rs), [`waveform/dialog.rs`](../../crates/ui-egui/src/waveform/dialog.rs), [`waveform/op_table.rs`](../../crates/ui-egui/src/waveform/op_table.rs), [`waveform/drawer.rs`](../../crates/ui-egui/src/waveform/drawer.rs), [`waveform/viewer.rs`](../../crates/ui-egui/src/waveform/viewer.rs)

---

## 1. Concept & Mental Model

A schematic waveform viewer must stay out of the engineer's way while offering dense, predictable controls:

1. **Flexible workspace layouts (`SplitRight` default + `SplitBottom` + `Floating` + `Waveforms` Tab):**
   - Schematics and time/frequency plots are both wide, so `SplitRight` (`SidePanel::right`) gives the plot tall vertical room beside the schematic while the shared right dock collapses the Inspector (`sync_dock_inspector`) and restores it when the dock empties.
   - `Floating` runs at `Order::Foreground` after Browser/Inspector so it floats cleanly above side cards.
   - A dedicated **Waveforms** tab group (`top.tab.waveforms`, `Shift+W`) in the Top App Bar lets users flip to full-screen waveforms and back to the schematic (`prefer_tab_probing`) where probing adds traces quietly with a toast and `(+N)` unread counter.
2. **Why docked & floating panels previously fought user resizing:**
   - Feeding `resp.response.rect.height()` back into `.default_height(...)` or subtracting an estimated `footer_h + 10.0` from `ui.available_height()` creates a frame-by-frame feedback loop with `egui`'s panel/window auto-sizer. Letting `egui::SidePanel`/`TopBottomPanel`/`Window` own their dragged size and passing `ui.available_rect_before_wrap().height()` straight to the plot body eliminates snap-back and click-shrinkage completely.
3. **2D Box Zoom + Zoom Undo + Direct Cursors:**
   - Primary-drag performs 2D box zoom (`X + Y` on the started pane) backed by a 32-entry `ZoomSnapshot` stack (`Undo Zoom` / `Backspace`), while Middle-drag / `Alt`+drag / 2-finger scroll pan and Scroll / `Shift+Scroll` zoom X or Y around the cursor.
   - Clicking a legend chip attaches Cursor A (`Shift+Click` -> Cursor B); clicking a pane when cursors are active jumps the nearest cursor; dragging within `±10px` slides a cursor smoothly.
4. **Zone-aware right-click menus & DC `.op` Table:**
   - Right-clicking detects which region (`TraceChip`, `LeftYAxis`, `RightYAxis`, `XAxis`, `Pane`) was clicked and opens targeted styling/scale/limit/expression menus.
   - Single-point `.op` plots auto-render as a searchable **Node Voltages / Branch & Device Currents / Power** table where clicking a voltage highlights the net on the schematic (with a `"Plot Lines"` toggle to view scalar reference lines).

---

## 2. Key Rust Patterns Used

### A. Single Path for Layout Changes (`change_panels`)
Every layout switch (ribbon, header switcher, dock tab, top tab, `Shift+W`, web bridge) goes through `FerroSchemUi::change_panels`. It compares `waveform_mode()` before and after, runs `WaveformUiState::enter_mode` (`prefer_tab_probing`, unread counter, sidebar default) and then syncs the Inspector with the right dock. `WaveformViewMode` is computed from `PanelLayout` and never stored.

### B. Mapping Rendered Panes Back to UI Configs (`PaneMapping`)
Because one `WaveformPaneConfig` in `Stacked` Bode mode expands into two `LayoutPane`s (Magnitude + Phase), `build_active_plot_spec_with_map` emits a parallel `Vec<PaneMapping>` linking every rendered `LayoutPane` index back to its `ui_pane_idx`, axis role, and `trace_indices` for 2D box zoom and right-click menus.

### C. Cohesive Submodule Split
Splitting `waveform_state`, `waveform_spec`, `waveform_interact`, `waveform_paint`, `waveform_menus`, `waveform_dialog`, `waveform_op_table`, `waveform_drawer`, and `waveform_viewer` keeps every file between ~180 and ~635 lines.

---

## 3. Verification
- Tier 2 headless tests in [`crates/ui-egui/tests/sim_waveform_ui.rs`](../../crates/ui-egui/tests/sim_waveform_ui.rs) verify `SplitRight` default + Inspector auto-collapse/restore, `SplitBottom`, `Floating`, `FullPage`, resize/click stability across repeated frames, `top.tab.waveforms` + `prefer_tab_probing`, Bode `Overlay` + `Stacked`, 2D zoom snapshots, pane delete/reorder, `HighContrastDark` theme + trace expressions, and the DC `.op` table toggle.
