# ADR 0014: Saved panel layout

Status: accepted (2026-12-12). Extends ADR 0011, 0012 and 0013.

## Context
The layout of the main panels was lost on every restart, and dock sizes lived only in egui memory. A stored
layout is also input: it can be damaged, edited by hand, or come from a larger screen.

## Decision
1. **One type for both hosts**, `SavedLayout` (`components/panel/saved.rs`), with its own version, inside
   desktop `prefs.json` and web `prefs_v1`. Panels are stored by their spec id prefix, never by index.
2. **Saved:** per main panel, open, collapsed, placement, floating position and size, collapsed card position,
   the edge of a side card; dock sizes and active dock tabs.
3. **Not saved:** pinned copies, OS windows and full tabs, which belong to a document (ADR 0012). Such a panel
   is stored closed with its last docked or floating placement. No panel content, results, prompts or keys.
4. **The user's choice, not a temporary state:** a side card collapsed by a dock or a narrow canvas is stored
   as the user left it.
5. **Reading never fails.** A bad value costs that value only; another version gives the defaults. Positions are
   clamped when drawn, and the stored ones are kept until the user moves the panel.
6. **Restoring has no side effects**: no simulation, host process or focus. A restored Assistant does not read
   its key until the user turns to it, and stays closed while AI features are off.
7. **Writing:** 0.75 s after the last change and never while a pointer button is down; also on exit. Desktop
   writes a temporary file and renames it over the old one.
8. **Reset Layout** (Home > Preferences `prefs.reset_layout`, command palette `ui.layout.reset`) restores main
   panels and docks only. The engine owns no layout: its `ui.layout.reset` command leaves a `HostRequest`
   (`crates/engine/src/host.rs`) that the app takes on its next frame, so agents can ask for it too.

## Consequences
- A new panel needs no format change; a change of meaning needs a new version, which drops stored layouts.
- A browser does not let a closing page finish a write, so the web build also writes when the page loses focus;
  a change made within 0.75 s of closing the tab can still be lost.
- A host without a layout (CLI, MCP server) leaves the request unread; each kind is kept once.
