# 38. Interactive Waveform Viewer, Async Simulation Hosts & Canvas Probing

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

In **M8 Phase 4**, we closed the interactive **edit → simulate → probe → inspect** loop inside `L4 ferroschem-ui-egui`, backed by `L0 ferroschem-waveform` (`PlotLayout`) and `L1 ferroschem-sim` (`AnalysisConfig`), and wired non-blockingly into `apps/ferroschem-desktop` (`DesktopSimHost`) while keeping `apps/ferroschem-web` clean for `.raw` import/export and upcoming Phase 5 Web Workers.

---

## 1. Non-Blocking `PlatformRequest::RunSimulation` vs. Synchronous `sim.run`

CLI and MCP callers run `Session::execute("sim.run", ...)` synchronously and block until `ngspice` finishes. An interactive `egui` frame loop cannot block for hundreds of milliseconds or seconds without freezing the UI, and in a browser (`wasm32`) `ngspice-wasm` runs inside a Web Worker asynchronously.

Instead of spawning threads inside `L4 ui-egui`, `FerroSchemUi::trigger_run_sim()` does:
1. Calls `Session::execute("sim.config.set", ...)` and `Session::execute("sim.prepare", ...)` synchronously (fast, pure-Rust deck generation + safety validation).
2. Allocates a monotonic `run_id` and records `active_run_id = Some(run_id)` + `SimRunStatus::Running` on the active tab.
3. Pushes `PlatformRequest::RunSimulation { run_id, tab_id, deck, timeout_ms, working_dir }`.

On Desktop (`apps/ferroschem-desktop/src/sim_host.rs`), `DesktopSimHost::dispatch_run` spawns a worker thread running `NativeNgspiceBackend::default().run(&req)`, sends the raw `.raw` bytes and log back over `mpsc::Sender`, and calls `ctx.request_repaint()`. On the next frame, `DesktopSimHost::pump` drops any `run_id` recorded in `cancelled_runs` and delivers valid results via `FerroSchemUi::deliver_sim_result`, which routes to either the active tab or a parked `WorkspaceTab` and calls `Session::execute("sim.load_raw", ...)`.

**Rust takeaway:** Putting `run_id` + `tab_id` correlation tokens inside `PlatformRequest` prevents race conditions when users switch tabs, re-run, or click `Stop` while a previous `ngspice` process is still running.

---

## 2. One Reusable Widget, Three Layouts (`DockedBottom`, `Floating`, `FullPage`)

`crates/ui-egui/src/waveform/viewer.rs` renders one shared `show_waveform_contents` inside three distinct `egui` containers:
- **`DockedBottom`:** `egui::TopBottomPanel::bottom("waveform_docked_panel").resizable(true)` rendered *before* `CentralPanel`, so the schematic canvas automatically shrinks above it without overlapping `show_bottom_nav_pill`.
- **`Floating`:** `egui::Window::new("FerroWave — Waveform Viewer")` floating over the canvas.
- **`FullPage`:** `egui::CentralPanel` replacing the schematic canvas below `TopAppBar` for deep multi-pane inspection.

Inside `crates/ui-egui/src/waveform/paint.rs`, `paint_waveform_canvas` delegates all layout, min-max decimation, nice linear/log-10 axis ticks, and automatic complex Bode Magnitude (`dB`) + Phase (`deg`) splitting to `ferroschem_waveform::build_plot_layout`, then paints the resulting `PlotLayout` into `egui::Painter`. Pointer handlers map screen X back into linear or `log10` domain coordinates (`domain_x_at_screen`) for cursor-anchored scroll zoom, horizontal drag pan, `Shift+drag` box zoom, and draggable A/B cursors.

---

## 3. Canvas Probing (`Probe [P]`) & DC Operating-Point Badges

- **`ActiveTool::Probe` (`[P]`):** `crates/ui-egui/src/canvas/mod.rs` resolves `HitTarget::Wire` (via `connectivity.wire_to_net`) and `HitTarget::Instance` (via `connectivity.ports` or nearest `connectivity.pin_to_net` pin) into a net name. Hovering paints every wire on that net with a glowing probe highlight and a `V(<net>)` badge (`paint_probed_net_highlight`); clicking toggles `V(<net>)` when the Waveforms plot is on screen. When it is not (closed, behind another dock tab, a collapsed card, a background tab, or waiting for results), the click only ever adds: a trace already plotted is kept and its pane becomes the active one. Differential, current and power probes follow the same rule; the viewer's Signals list always toggles. `Shift+Click` adds a new stacked pane.
- **DC Operating-Point Badges (`LayerRole::SimAnnotation`):** `compute_op_badges` queries `Session::execute("sim.op.summary", ...)` (cached by `session.revision()`), matches `node_voltages` against `connectivity.nets`, filters unnamed `#netN` nodes by default, formats voltages with `ferroschem_waveform::format_si(v, "V", 3)`, and prefixes `~` when `session.is_sim_stale()` is `true`. Visibility follows both the `Simulate` ribbon `OP` toggle and the `Browser` `Sim Back-Annotation` layer toggle.
