# Chapter 91: Layout Check Panels and a Standalone Layout Viewer

Code: `crates/engine/src/verification/check_run.rs`, `crates/engine/src/verification/pex.rs`
(`verify.pex.decks`), `crates/verify/src/tools/native.rs` (`NativeToolHost::stoppable`),
`crates/layout-view-egui/`, `crates/ui-egui/src/layout_checks/`,
`apps/ferroschem-desktop/src/hosts/layout_host.rs`, `xtask/src/main.rs` (`STANDALONE`).
Decision: [ADR 0025](../../plan/adr/0025-layout-viewer-crate-and-check-panels.md).
Tests: `crates/ui-egui/tests/layout_checks.rs`, `crates/layout-view-egui/src/{tess,view}.rs`,
`crates/engine/src/verification/verify/tests.rs`.

Chapter 80 read layout files and M11 ran DRC, LVS and extraction as engine commands, so the CLI,
scripts and agents could already check a layout. This chapter puts the same checks in the app
window: a Layout Checks panel with a page per check, and a Layout panel that draws the layout with
the DRC markers on it. Three problems shape the code: a check can take minutes, a result must never
look cleaner than it is, and the viewer has to leave FerroSchem one day for FerroLayout.

## 1. A command in three steps

`Session::execute("verify.drc.magic", ..)` waits for Magic. In an egui app that wait would freeze
every frame. The tool step needs nothing of the session, though, so the command is split:

1. `Session::verify_prepare(id, params) -> VerifyRun` reads the parameters, finds the PDK, loads
   the layout and, for LVS, writes the schematic's netlist. It runs on the UI thread and is quick.
2. `VerifyRun::run(self) -> VerifyDone` starts the tool and reads its report. It owns everything it
   needs (`Job`, `CheckKind`), so it is `Send` and runs on a worker thread.
3. `Session::verify_finish(done)` keeps the markers, log and extracted netlist in the session and
   returns the same JSON `execute` returns.

`execute` calls the three in a row (`verify_in_steps`), so the CLI and agents see no change, and
the engine tests cover both routes at once. The pattern is the same one the Digital panel uses for
HDL runs (chapter 86): a `PlatformRequest::RunLayoutCheck` carries the prepared run to the host, a
worker runs it, and `FerroSchemUi::deliver_layout_check(run_id, tab_id, done)` hands it back. A
`run_id` that is no longer the running one is dropped, so a stopped run cannot come back as a
result.

The run travels inside `PreparedCheck(Arc<Mutex<Option<VerifyRun>>>)`. `PlatformRequest` derives
`PartialEq` and `Debug`, which a `VerifyRun` cannot; the wrapper compares by `Arc::ptr_eq` and the
host `take()`s the run out once.

## 2. Stopping a tool

`NativeToolHost::stoppable(flag)` returns a host that polls an `Arc<AtomicBool>` while the child
runs; when it is set the host kills the child and returns `VerifyError::Stopped`. The desktop host
keeps one flag per `run_id`, so Stop in the panel sets the flag, the panel shows "Stopped" at
once, and the late result is ignored by the `run_id` check above.

## 3. Honest results

The panel shows a check as clean or matching only when the tool said so and checked everything.
`Verdict::from_status` and the readers in `layout_checks/state.rs` turn every other case into
`Verdict::Incomplete` with the words "Did not finish", and `CheckFailure` gives a missing program,
a run out of time and any other failure their own sentences. A pass that still lists violations,
an extraction with problems, a stop or a missing tool never reaches the green line. The web build
has no programs, so its Run button says the checks need the desktop app instead of failing late.

A DRC marker row knows where it is in micrometres of the top cell (`at_um`, added by the engine).
Clicking it opens the Layout panel zoomed on that spot. An LVS difference names the instance or
net on the schematic sheet that was open when the check ran; clicking it goes to that sheet and
selects it.

## 4. Before and after extraction

After a complete extraction, "Simulate Before and After" runs the open testbench twice. The new
command `verify.pex.decks` returns both decks, the one as drawn and the one with the extracted
subcircuit spliced in (`splice_extracted`, pins joined by name), from the extraction the session
already holds. The UI queues them as two runs labelled `schematic` and `layout`, the same way PVT
corners run (chapter 59), so FerroWave overlays them with corner colours and the app keeps
drawing. `verify.pex.simulate` stays for the CLI, which may wait.

## 5. A viewer that can leave

The viewer lives in its own crate, `crates/layout-view-egui`, which depends on `egui` and
`ferroschem-layout-view` and nothing else of FerroSchem. `cargo xtask layers` enforces that with a
`STANDALONE` table: any other `ferroschem-*` dependency fails the check. FerroSchem feeds it the
session's loaded layout and paints it with theme colours; when the viewer moves to the FerroLayout
repository the crate moves as it is.

Drawing a layout is mostly a cache. `layout-view` already builds a display list culled to the
view and to a minimum size on screen. `tess.rs` turns polygons into triangles once (ear clipping
up to 400 points, an outline above that) and keeps them per layer, relative to an origin, so the
per-frame work is a transform of `f32` vertices near zero, where `f32` is still precise for a chip
measured in database units. Above 80 000 shapes the view draws what it has and says "Zoom in to
see every shape" instead of stalling.

`LayoutViewState` keeps the camera, hidden layers and the cache; `zoom_to_um` is how a DRC marker
row moves the view. Drag pans, the wheel and a pinch zoom about the pointer, and a double click
fits. Markers are drawn at least 8 pixels across so a tiny violation can still be found.

## 6. Tests

Four headless tests drive the panel with a fake `ToolHost`: without programs the panel asks for
nothing and says so; a DRC run lists its violation and its marker opens the drawn layout; a stopped
run and a missing program are never given a verdict; and an extraction offers the overlay but
explains, rather than runs, a testbench that does not place the extracted cell. The engine test of
extraction also checks `verify.pex.decks`, and the viewer crate tests triangulation and fitting.
