# ADR 0013: Browser and Inspector on the panel host

Status: accepted (2026-12-12). Extends ADR 0011.

## Context
The Browser and the Inspector had windows of their own and a bool each for "collapsed". As panels they
gain moving, resizing and docking, but they are part of the editor, not tools opened for a task.

## Decision
1. **They cannot be closed** (`PanelSpec::closable`). There is no close button, `PanelLayout` refuses to
   close them, and Esc neither closes nor collapses them; they are never "the front floating panel", so
   Esc still reaches the panel behind or the selection. No menu is needed to bring them back: a docked
   one offers Collapse, which returns it to its floating card.
2. **Fit-to-view follows the card, not the panel kind.** A floating, expanded side card reserves room on
   whichever side of the canvas it stands at; in the middle, collapsed or docked it reserves none.
   Moving a card never moves the user's view.
3. **One auto-collapse rule for both sides.** A dock in use collapses the floating card standing on its
   side (Browser on the left, Inspector on the right) and restores it afterwards; the user's own toggle
   wins. A docked side panel, and a card the user moved away from that side, are left alone.
4. Both are **side cards** (`PanelSpec::side`): width from the UI font, height from the content, body
   scrolled by the host. Pinning, OS windows, the bottom dock and full tabs are not offered.
5. **A collapsed side card is an edge tab**: a slim vertical tab flush against the nearer side of the canvas
   (the dock's side when collapsed from a dock), at the card's default top. It cannot be moved, reserves no
   room for fit-to-view, stacks with another tab on that side (Browser first) and drops its title on a low canvas.

## Consequences
- `browser_collapsed` and `inspector_collapsed` are gone; `PanelLayout` is the only owner.
- A card's height settles one frame after its content changes.
- Content wider than a resized or docked card is clipped.
