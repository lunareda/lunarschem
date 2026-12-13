# ADR 0022: Size classes and the sheet component

Status: accepted (2026-12-13). Builds on ADR 0011 (UI component library and panel host).

## Context
The web build ran in phone browsers but was laid out for a mouse and a wide window: small targets, a
top bar that ran out of room, side cards over the canvas when held sideways, and floating windows
that did not fit. [The mobile plan](../mobile-browser-layout.md) set out a phone layout; this record
keeps the two decisions the rest of the code now depends on, so later work does not undo them by
accident.

## Decision
1. **Layout and target size are separate questions.**
   - `SizeClass` (`crates/ui-egui/src/style/layout.rs`) decides the layout from the window size in
     points: `Phone` below 600 pt wide or 480 pt tall, `Regular` otherwise. A phone held sideways is
     the phone class with the width larger than the height (`SizeClass::sideways`).
   - `InputMode` decides how big text and targets are, from the input itself: touch from any touch
     event, pointer again on a mouse move or wheel turn with no touch in the same frame. It applies
     in both size classes, so a tablet used by touch keeps the regular layout with bigger targets.
   - Both are read in one place each. No widget measures the window or guesses the input on its own.
     Code laying out a panel that may sit in a pinned OS window uses the main window's phone flag
     (`ui_state.panels.phone()`), not its own window's size.
   - The regular class is unchanged by this work.
2. **One `Sheet` component draws every sheet on a phone** (`components/sheet.rs`), built on
   `Overlay`, so the `ui-components` guard against raw windows still holds.
   - Upright, a sheet rises from the bottom of its bounds and rests at three stops (peek, half,
     full), with a grip to drag between them.
   - On a phone held sideways, the same sheet opens from the right as a side sheet, at most 360 pt
     wide and as tall as its bounds; a drag right on its grip closes it. The sheet decides this
     itself; a caller can override it with `Sheet::side`.
   - The caller passes the bounds: below the top bar, down to the screen's bottom or the top of the
     on-screen keyboard, and sideways out to the screen's right edge over the rail.
   - Only one sheet is open at a time. Forms and floating windows become full-screen pages
     (`components/page.rs`) instead, with a tab strip when several are open.
3. **The phone chrome is laid out by panel order, not by measuring.** The top bar, the page tab
   strip and the dock (a bottom strip upright, a right rail sideways) are egui panels added before
   the canvas, which takes what is left. Floating controls (the selection bar, the Fit button) are
   anchored to the canvas rect of the same frame.

## Consequences
- A new sheet anywhere in the app gets the upright and sideways shapes for free by using `Sheet`.
- A new phone control registers its rect in `ShellLayoutSnapshot`, and tests check relations between
  rects at one upright and one sideways size, not sweeps or pixel values.
- Sideways, the top bar and the page tab strip are 36 pt even in touch mode, below the 44 pt minimum
  used elsewhere, to leave the canvas room on a short screen.
- Headless tests cannot see a browser's own bars or how a thumb reaches the controls; a pass on a real
  phone of each size is still needed after layout changes.
