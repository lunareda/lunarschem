# ADR 0040: The app asks before it quits with unsaved work

Status: Proposed (2026-12-23). Follows up [ADR 0035](./0035-unsaved-work-recovery-and-saved-history.md),
whose recovery record it keeps, and changes what [ADR 0036](./0036-in-app-updates.md) does before an
update is installed.

## Context
Quitting the desktop app asked nothing. The work was kept in the recovery record and offered at the next
start, so nothing was lost, but nobody was told that it was still in no file. The Quit item of the macOS
menu was the system's own, which ends the app without asking it.

## Decision
1. **One question for all of it.** Closing the main window, Quit in the macOS menu and its Cmd+Q lead to
   one question that names every unsaved schematic, symbol and layout: Save, Cancel or Quit Without
   Saving. With nothing unsaved the app quits at once. The Quit item is the app's own, so that it can ask.
   Closing a schematic window of its own is not quitting: the document goes back to the main window.
2. **Save settles one document after the other** (`crates/ui-egui/src/app/quitting.rs`): a new one asks for
   a file name, and a layout that another program changed asks "File Changed". A cancelled dialog, a
   refused or failed save, or a change made meanwhile withdraws the quit. What was saved until then
   stays saved. The app quits only when nothing is unsaved.
3. **Quit Without Saving gives the work up.** Its recovery record is deleted, as when a tab is closed
   without saving. It would be odd to be offered work again that one has just refused to keep.
   FerroLayout does the same.
4. **Recovery stays as it was for every other end:** a crash, a power cut, and the ends the app is not
   asked about (below). Only the answer in point 3 deletes a record.
5. **An update asks first, then installs.** Files are swapped only after the answer. Cancel puts the
   update back to "ready", so that Restart Now works again.
6. **The host decides nothing.** The UI crate holds the state; the app calls `request_quit` and closes when
   `settle_quit` answers.

## Consequences
- **The Dock's Quit, logging out, restarting and shutting down on macOS do not ask.** The system tells the
  app through a delegate object that belongs to the window library, which has no hook for it. Adding one
  needs `unsafe` code, which both apps forbid. The work is in the recovery record then, and is offered at
  the next start.
- On Windows and Linux, ending the session may stop the app without closing its window. Recovery
  covers that too.
