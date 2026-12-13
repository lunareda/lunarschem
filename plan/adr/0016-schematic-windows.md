# ADR 0016: Schematic windows

Status: accepted (2026-12-12). Builds on ADR 0012 (pinned panels and OS windows).

## Context
The plan's "after phase 2" item C asks for a schematic canvas in an OS window of its own, so that two
documents can be edited side by side on two monitors. Panels already open in OS windows by lending a
document's state to the live fields of `FerroSchemUi` for one draw (ADR 0012). The canvas, unlike a panel,
also uses tool state that is not kept per document (active tool, wire start, paste ghost, drag, marquee),
and a scene cache keyed by the document's revision, which another document can share.

## Decision
1. **A document, not a view, moves to a window.** "Move to New Window" (tab context menu, File menu,
   `FerroSchemUi::move_tab_to_window`) shows the document only in its own window. Its tab stays in the
   main strip, marked, and clicking it brings the window to the front; `switch_tab` refuses it. The main
   window always keeps a document: moving the last one is refused, and closing the last one brings a
   windowed document back.
2. **Drawn by a loan, with its own tools.** The window lends its tab like a pinned panel (`with_tab`) and
   swaps in its own `CanvasTools`: the tools above, the hover, the scene cache, the fit state, the ribbon
   tab and the last layout. A wire started in one window never shows in another.
3. **What the window holds:** a slim bar (the document, Save, Undo, Redo, Back to Main Window), the canvas
   with the ribbon and the bottom toolbar, and the document's messages (`ToastFilter::Document`). Keys are the
   document's and the canvas's (`handle_canvas_window_keys`); Ctrl/Cmd+W closes the window.
4. **Closing the window puts the document back** in the main window and shows it there. Nothing is closed
   or saved by closing a window.
5. **Panels asked for from a window:** a panel that shows one document (Netlist, ERC, Sim Setup, Waveforms)
   opens as that document's own window. Panels of the main window (Browser, Inspector, Find, Console,
   Assistant), the command search and the component picker are refused with a note, because they would act
   on the main window's document.
6. **Web:** there are no OS windows, so the menu items are disabled and the call is refused.

## Consequences
- Two documents can be edited side by side; each window saves and undoes its own document.
- Left for later: the Browser and Inspector inside a schematic window (they need a dock host per window),
  the command search and component picker there, and remembering schematic windows across restarts.
