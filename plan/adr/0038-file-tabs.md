# ADR 0038: Layouts and waveform files open in tabs of their own

Status: Accepted (owner, 2026-12-22).

## Context
The app held one layout path for all documents and one waveform dataset per document. Opening a
second GDS or `.raw` file replaced the first. The layout path was app-wide while the loaded layout
was per session, so with two schematics open, a check started from one could run on the layout of the
other.

## Decision
1. **File tabs beside document tabs** (`app/file_tabs.rs`). They stand in the same row, after the
   documents, but are not documents: the active schematic stays the active session while a file tab
   is in front. Saving, recovery and agents therefore never meet a blank sheet behind a file.
2. **A layout tab owns the layout and its results** (`layout_checks/open_layouts.rs`). One layout is
   current: the one in front, else that of the document shown. The active session is handed the
   current layout, so the panel, commands and agents work on what is on screen. A result goes to the
   layout its run started on.
3. **Which layout goes with which schematic:** the one opened or chosen for it, else the one with the
   same file name, same folder first. A layout nobody claims goes to the schematic shown, if that has
   none. A document without a layout gets none: nothing falls back to another schematic's.
   LVS names both sides and lets the user pick.
4. **A layout an agent loads or closes** (`layout.load`, `layout.close`) opens or closes its tab. The
   engine reports it with `Session::take_layout_change`.
5. **A waveform tab has a session of its own**, lent to the viewer while it is drawn, as pinned panels
   are. "Import waveforms" still loads a file into the schematic, for probing, and overlay still
   compares runs in one plot.
6. **The Layout panel shows the current layout beside the schematic.** It is no longer a tab, which
   would show the same layout twice.
7. **Some panels work beside any tab.** Layout Checks, the workspace files, the Script Console and
   Digital are drawn beside a file or panel tab, docked or floating (`PanelSpec::beside_tabs`), and
   keep that tab in front when they open, move or show a violation. The other panels are about the
   schematic: they stay with it, and opening one goes there. A phone shows one page at a time.

## Consequences
- The same path opened again is read again in its tab and keeps its results. A browser knows no
  paths, so there the same name replaces the contents and drops the results.
- At most 32 file tabs are opened by the user. They are not restored at the next start.
- A testbench simulates with an extraction made beside another schematic by picking that layout.
