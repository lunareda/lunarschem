# ADR 0012: Pinned panels and separate OS windows

Status: accepted (2026-12-12). Extends ADR 0011.

## Context
There is one panel of each kind and it follows the active document, so two circuits cannot be compared.
Users with several monitors also want panels outside the main window.

## Decision
1. **The seven main panels stay single** and keep following the active document.
2. **Pinned panels** are extra copies of the document-bound panels (Waveforms, Netlist, ERC, Simulation
   Setup). Each belongs to one document, shows its name in the title, and closes with it. They float or
   have their own OS window; they do not dock and have no top-bar tab.
3. A pinned Waveforms or Netlist panel has **its own view state** (traces, zoom, format), copied when it is
   created. Results and the netlist itself come from the document. ERC and Simulation Setup share the
   document's state.
4. A pinned panel is drawn by making its document active for the duration of the draw, without the side effects
   of a tab switch. Panel bodies therefore need no second code path.
5. **`PanelPlacement::Window`** shows a panel in an OS window through egui immediate viewports. They can borrow
   `FerroSchemUi` directly; deferred viewports would need shared locked state. The cost is that all
   windows repaint together.
6. Where the host cannot open windows (the web build), the placement is not offered, and a panel that has it is
   drawn floating.

7. **A separate window or a tab belongs to its document** (changed 2026-12-12 after the user's trial; replaces point 1
   for windows and tabs). Tabs follow the same rules as the windows described here: one per document and kind,
   placed after their document's tab. For the document-bound panels, "Open in new window" gives the document its own window, which keeps
   showing that document when another one becomes active. Another document gets its own window when its
   results arrive or the user asks for it. Docked and floating panels still follow the active document.
   This window shows the document's own view state, so canvas probes appear in it; only pinned copies have
   a separate one. Script Console and Assistant are not bound to a document and keep a single window.

## Consequences
- Window ids come from the panel instance, not from constants in `PanelSpec`.
- The saved layout of phase 2 can hold main panels only: pinned panels refer to open documents.
- Schematic canvases in their own windows can later reuse points 4 and 5.
