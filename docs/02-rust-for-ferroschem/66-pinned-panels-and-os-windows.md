# Chapter 66: Pinned Panels and OS Windows

The decisions are in [ADR 0012](../../plan/adr/0012-pinned-panels-and-os-windows.md). This chapter
explains how the code carries them out and which Rust ideas make it work.

## 1. Mental model

Waveforms, Netlist, ERC and Simulation Setup each show **one document**. Such a panel can be:

| What | Which document | State it shows | Where |
|---|---|---|---|
| The shared panel | the active one | that document's | docked or floating |
| The document's own | always the same | that document's | an OS window **or** a tab after the document's |
| A pinned copy | always the same | its own traces, zoom, format | floating or an OS window |

A document has its own panel of a kind in one place: window, tab, or the shared panel. Script
Console and Assistant are not bound to a document and stay single.

`Window` and `Tab` on a shared panel are only the *preference*. `change_panels` turns a shared panel
left open with either into the active document's own (`move_to_document_panels`), so every way of
asking for a panel goes through one rule. Switching documents creates nothing.

In code, the document's own panel and a copy are both a `PinnedPanel`; `is_copy()` tells them apart
(`app/document_panels.rs`, `app/pinned.rs`). While the active document has its own, `PanelLayout`
is told the kind is *covered* and hides the shared one.

Closing a document's window or tab closes the panel for **that document only**. The shared panel stays
for the others, and `Cover` (`components/panel/cover.rs`) remembers not to show it to this one until it
asks again. Closing the shared panel itself closes it for all. For this reason there are two ways to
take a panel away: `close_pinned` (the user closed it) and `remove_pinned` (it is only moving).

`with_document_of` swaps in just the document, for undo and save in a panel window; `with_pinned`
also lends the panel's own view, for drawing. A copy's title ends in `(copy)`.

A tab needs no new drawing code: only one is visible, and selecting it makes its document active, so
it is drawn like any full tab. Only a window has to show a document that is not active.

## 2. Swapping a document in for one draw

Panel bodies are plain functions that read the live fields of `FerroSchemUi`: `session`,
`netlist_preview`, `waveform_ui` and so on. A window or copy of another document needs the
*same code* to see *that document*. Three ways to do it:

| Approach | Cost |
|---|---|
| Pass a `&mut Document` to every body | Every body and helper changes signature |
| Clone the session for the panel | Two copies that drift apart |
| **Swap the fields, draw, swap back** | One helper |

`with_pinned` (`crates/ui-egui/src/app/pinned.rs`) does the third:

```rust
self.swap_tabs(index);          // document of the panel is now "live"
self.lend_view(key);            // a copy also lends its own zoom, traces, format
let out = draw(self);           // the ordinary panel body
self.end_loan();                // put both back
```

**Why the borrow checker likes it.** A borrow of `self.tabs[i].session` held while calling
`body(&mut self)` is two mutable paths to the same data, which does not compile. A swap
(`std::mem::replace`, `std::mem::swap`) *moves* values instead of borrowing them: after it, the body
holds the only `&mut FerroSchemUi`, and nothing else points inside. Moving a `Session` copies a few
pointers, not the document.

The price is a rule the compiler cannot check: what is taken out must be put back. That is why the
loan is one function, `Loan` records what to return, and `adopt_drawn_document` is the only way out
early (a body that jumps to an object ends the loan and really switches tabs).

## 3. Immediate and deferred viewports

egui calls an OS window a *viewport*, and offers two kinds:

- **Deferred**: the window repaints on its own. Its closure is `Send + Sync + 'static`, so the app
  state would have to sit in `Arc<Mutex<_>>`.
- **Immediate**: the closure is an ordinary `FnMut` run in the middle of the main window's frame.
  It may borrow `&mut FerroSchemUi`.

We use immediate viewports (`crates/ui-egui/src/shell/windows_ui.rs`). The cost is that all windows
repaint together, which also means that one `request_repaint` updates every one of them.

Three things to remember:

1. **One `Context`, several windows.** Inside the closure the same `ctx` answers for the new window:
   input, `screen_rect`, focus, popups, widget rectangles. Code that takes `ctx` needs no change.
2. **Draw it every frame.** A window that is not drawn in a frame is closed by egui.
3. **The builder is a diff.** eframe sends a command for each `ViewportBuilder` value that changes.
   We keep the size and position a window was *created* with in `open_windows`; passing the current
   ones back would fight the user while they drag.

A panel window handles its own keys (`handle_window_keys`): Ctrl/Cmd+W, Esc, undo, redo and save.
Undo, redo and save act on the document the window shows. A Waveforms window also has the plot keys
(F, Backspace). Canvas tool keys stay with the main window.

Each document's window geometry is remembered in `document_geometry`; a new document's window takes
the last size of the kind, offset from the last one. A remembered position is reused as it is. eframe tells us the size of one monitor only, so
a position cannot be checked against the whole desktop. Choosing "Open in new window" again places
the window afresh. The error toast follows keyboard focus: `focused_window` records which panel
window has it, and that window shows the toast in place of the main one.

A minimized window is still drawn every frame (or egui would close it). Where the platform reports
it, it counts as out of sight: `minimized_windows` makes a probe only add its trace and leave a
notice. macOS does not report it (egui-winit 0.31.1 reads `minimized` there only when the window is
created), so there a probe still toggles, and the main window's toast says what it did. New results
are also announced whenever the Waveforms window is not focused. Nothing but the user brings a
window back.

## 4. Hosts without windows

The web build cannot open windows: `ctx.embed_viewports()` is `true`. Rather than test for that in
many places, `PanelLayout::placement` turns `Window` into `Floating` there. The stored choice is
kept; only the drawing differs. Tabs work on the web as on the desktop. Ask `placement(id)`, not `get(id).placement`, when it matters where
a panel is on screen.

## 5. Testing without a display

`crates/ui-egui/tests/panel_windows.rs` installs its own renderer with
`Context::set_immediate_viewport_renderer`. It runs each window with a `RawInput` of its own, so a
test can click, type and close windows headlessly. Rectangles of a window are in that window's
coordinates and are kept apart, in `last_layout.windows`.

## 6. Schematic windows

A whole document can move to a window of its own (ADR 0016). It is drawn the same way, by a loan
(`with_canvas_window` in `app/canvas_windows.rs`), with one addition: the canvas tools are not kept
per document, so each window owns a `CanvasTools` that is swapped with the live fields around the
draw (`mem::swap` field by field). The swap also covers the scene cache: its key holds the
document's revision, and two documents can be at the same revision. `shell/canvas_windows_ui.rs`
draws the window from the same pieces as the main window (`show_canvas`, `show_floating_ribbon`,
`show_bottom_nav_pill`, `fit_canvas`), so there is no second canvas code path. Requests for panels go
through `panel_from_canvas_window`: a document's own panel opens as its window, and anything that
would act on the main window's document is refused with a note. Tests:
`crates/ui-egui/tests/canvas_windows.rs`, on the stand-in renderer in `tests/dock_support/os_windows.rs`.
