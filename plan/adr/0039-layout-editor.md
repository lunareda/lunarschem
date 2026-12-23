# ADR 0039: Layouts are edited with FerroLayout's editor

Status: Proposed (2026-12-22). FerroLayout's side is its ADR 0001.

## Context
FerroSchem showed layouts and checked them; changing one took another program. FerroLayout now has an
editor (`ferrolayout-engine`) and the drawing tools (`ferrolayout-egui`).

## Decision
1. **One editor per open layout** (`verification/layout/edit.rs`). `LoadedLayout` holds FerroLayout's
   `Editor`; its commands are `layout.*` commands of the session. The canvas, the CLI and agents over
   the control port use the same ones. The canvas runs nothing itself: it asks for commands.
2. **A layout has its own undo history,** beside the schematic's. Undo in the top bar, the menus and
   on the keyboard acts on the document in front: a layout in its tab, else the sheet.
3. **Checks run on what is on screen,** saved or not. An unsaved layout is written into the folder of
   the run. The file itself is read again, and used, when nothing was changed.
4. **Batches, scripts and the assistant change layouts too** (2026-12-23; refused until then). All of it is one
   step in the layout's own history, and nothing stays when a command fails.
   - What an assistant wants waits for approval, like a change of the schematic. The proposal is tried on a copy to say
     what it would do ("cell inv: 2 shapes added"), and it notes the open cell and the selection, since commands
     act on those.
   - It is applied only to the layout it was made for. If that was changed meanwhile, it asks as for a stale change
     of the schematic.
   - Opening, closing, undo and redo stay outside batches. An assistant cannot name a file to take cells from, only
     libraries of the PDK (`assistant_param_refusal`), so that it cannot read files the user did not give it.
5. **Edit is a switch, off for an opened file,** so that nothing is moved by accident while looking.
   A new layout starts with it on. Magic layouts are only viewed and checked: their layers have no
   GDSII numbers, so changes could not be saved.
6. **Saving goes through the host** as for a document: a request, the contents once the file is known,
   the answer (`layout_checks/editing.rs`). What is drawn while the file is written stays unsaved. A
   file with unsaved changes is not read again over them, and its tab asks before it closes. A file that
   another program changed since it was read is replaced only after a question (`FileStamp`: its time and
   size, kept with the layout and in the recovery record).
7. **Unsaved layouts are recovered** on the desktop: a GDSII file each beside the recovery record,
   written at most every ten seconds while drawing. **In the browser** each is a record of its own in
   IndexedDB (`apps/ferroschem-web/src/persist/layouts_web.rs`), without its undo history:
   - It is written when drawing pauses, after a second for a small layout and up to nine for the largest, and
     at the latest after fifteen such pauses. Leaving the page writes it at once. Saving it, or closing its tab
     without saving, deletes it.
   - A page holds a browser lock while it runs. Only the layouts of pages that are gone are taken over, so a
     second browser tab neither shows nor deletes the work of the first.
   - A layout above 16 MiB as GDSII, or one that the browser refuses to store, is not kept. The user is
     told once, the status says "Not all kept" instead of "Saved locally", and closing the page still warns. An
     older copy stays, and it is tried again every minute.

8. **The checks are FerroLayout's too** (`ferrolayout-verify`, until now `crates/verify` here; this
   replaces point 2 of ADR 0020). Both apps run the same code and give the same reports. FerroSchem
   tells it where the programs and the PDKs are (`verification/native_tools.rs`), from its one lookup
   for outside tools; that now also finds the PDK folder set in Preferences for the checks.

9. **Schematic and layout are matched by the netlist** (`layout_checks/cross_probe.rs`, with the engine's
   `verification/cross_probe.rs`). FerroLayout's view gets the netlist of the whole document and finds its nets
   and devices in the layout. FerroSchem translates between names in it and the sheet shown, so this also
   works inside subcircuits. The schematic's selection and coloured nets are marked in the layout; a click
   with the Net tool selects in the schematic. A layout tab stays in front then, and "Show in Schematic"
   goes there. `layout.probe`, `layout.devices.place` and `layout.devices.update` take the open schematic when no
   netlist is given. An LVS difference is shown in the layout, on the schematic, or both, whichever knows it.

10. **Cells from PDK libraries and other files** follow FerroLayout's ADR 0002. All layout tabs share one
    `CellLibraries`. The desktop app reads in a thread. The browser gets libraries over `sim-bridge`
    (ADR 0037) and files from its own file picker; without a bridge the list says what is missing.

## Consequences
- Until FerroLayout has a tag with the editor, `Cargo.toml` pins it to a commit of its `main`. To work on
  both at once, patch it to the checkout beside this one in `.cargo/config.toml`, and do not commit that.
- In the browser, saving is a download. Unsaved layouts come back at the next visit. Closing the page asks
  only when one is not stored as it is now.
