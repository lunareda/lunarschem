# ADR 0025: A standalone layout viewer crate and the layout check panels

Status: Accepted (2026-12-14). Issue 2 of the release plan (`plan/release-readiness.md`).

## Context
M11 made DRC, LVS and extraction engine commands (ADR 0020), but the app window could not run
them, and there was no way to see a layout. The release on 29 December 2026 keeps both the check
panels and a layout viewer. The user wants the viewer built inside FerroSchem as its own crate,
the way Fero Wave started, and moved to the FerroLayout repository once it is stable.

## Decision
1. **Own crate.** The viewer is `crates/layout-view-egui` (package
   `ferroschem-layout-view-egui`). It may depend on `egui` and `ferroschem-layout-view` only;
   `cargo xtask layers` rejects any other FerroSchem crate. FerroSchem talks to it through
   `LayoutView`, `LayoutViewState`, `LayoutViewStyle` and `layer_list`.
2. **Wording.** Until the move, the release says the layout viewer ships inside FerroSchem and a
   standalone FerroLayout comes later.
3. **Checks in three steps.** The four stepped checks (`verify.drc.klayout`, `verify.drc.magic`,
   `verify.lvs.run`, `verify.pex.extract`) split into prepare, run and finish, so an app runs the
   tool on a worker thread. `execute` still runs all three in a row.
4. **Stopping.** The native tool host can be made stoppable with a flag per run; a stopped run
   reports `VerifyError::Stopped` and its late result is dropped by run id.
5. **Honesty.** A run that is stopped, out of time, missing a program or not complete is never
   shown as clean or matching.
6. **Overlay.** `verify.pex.decks` gives the testbench as drawn and with the extracted cell; the
   app runs the two as labelled runs and overlays them in Fero Wave.
7. **Web.** The web build shows the panels and opens `.gds` files in the viewer, but runs no
   checks; it says the checks need the desktop app.

## Consequences
The viewer can move to its own repository with no code changes in it. FerroSchem gains two panels
(Layout Checks, floating by default, and Layout, a full tab). Magic `.mag` files open on the
desktop only, because they name other files on disk.
