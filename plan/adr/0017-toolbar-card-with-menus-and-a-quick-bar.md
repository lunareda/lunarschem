# ADR 0017: The canvas toolbar is a card with menus and a quick bar

Status: accepted (2026-12-12). Phase 5 of [the UI components plan](../ui-components-plan.md). The plan
calls this ADR 0015; that number went to the subcircuit saving fix first.

## Context
The canvas toolbar was a ribbon with tabs (Document, View, Edit, Inspect, Simulate). Only one tab's
buttons showed at a time, the app switched tabs by itself when a tool changed, and a tool lived in exactly
one tab, so the same action had to be found again after every switch. Each tab was its own function, so a
tool's label, icon, shortcut and enabled rule were written in several places.

## Decision
1. **One tool table.** `shell/tools.rs` lists every toolbar tool once: id, label, icon, shortcut, menu,
   group and the documents it applies to. Menus, the quick bar, the overflow list and the customise popover
   all draw from it. `shell/tool_actions.rs` holds what a tool does, its live label, its enabled rule (with
   the reason shown in the tooltip) and whether it reads as selected.
2. **A floating card with three rows.** A menu row (Document, View, Edit, Inspect, Simulate, then search,
   customise and fold), a quick bar of grouped icon buttons, and a context strip for the active tool (wire
   elbow, placement rotation, drawing options, the sheet path, the highlight count, the ERC readout). The
   card can fold to a single expand button. This replaces "canvas toolbars are overlays with tabs".
3. **Menus never switch by themselves.** Picking a tool no longer changes what the toolbar shows.
4. **The quick bar is the user's.** Tools and group order are chosen in the customise popover and kept as
   `ToolbarPrefs` inside the saved layout under the `toolbar` key, so both hosts persist it with the panels.
   Reading never fails: unknown ids are dropped, an empty list gives the defaults. Reset Layout leaves the
   quick bar alone; "Restore defaults" in the popover resets it.
5. **Narrow canvases.** Groups that do not fit move to an overflow menu; the menu row and context strip wrap
   only under 480 pt.
6. **Keyboard.** F10 opens the first menu; arrows move between menus and items, Enter runs, Esc closes.
7. **Ids.** Tools keep their `ribbon.*` control ids; new ones use `toolbar.<id>`, menus `toolbar.menu.<name>`.

## Consequences
Tests open a menu before clicking a tool that is not on the quick bar. A tool added to the table shows up
in its menu, the overflow list and the customise popover with no other change.
