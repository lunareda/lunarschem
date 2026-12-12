# UI Component Library Plan (`crates/ui-egui`)

Status: **Phases 1, 1.5 and 2 and the small session done (2026-12-12)**. Next: the data loss bug in `STATUS.md`, then schematic windows.
Branch scope (user, 2026-12-12): every open item in `STATUS.md` up to and including phase 4, then phase 5
(toolbar redesign). M11 (layout viewer, DRC/LVS/PEX) is out of scope for this branch.
Branch: `refactor/ui-components`.
Input: a scout report and a direct read of all panel containers.

## Goal
One implementation per UI pattern, reused everywhere. When scattered versions merge, the shared
component gets the union of their best features, and every user of it gains those features.

## How React/Angular ideas map to egui

| React / Angular | Here |
|---|---|
| Props / inputs | Builder struct or `const` spec (`PanelSpec`, `SearchBox::new(&mut q).hint(..)`) |
| State | Small plain struct owned by `FerroSchemUi` (`PanelState`), passed as `&mut` |
| Children / content projection | Body closure, or `match PanelId` for panel bodies |
| Events / outputs | Returned value (`PanelEvent`, `DialogOutcome`), applied after drawing |
| Theme context | `&UiTheme` tokens + `typography` helpers |

Components never call `Session::execute` and never know about a specific feature. Panel bodies do.
Borrowing: copy the panel state out, draw, then write back the state and events. This avoids
borrowing `FerroSchemUi` twice. No `dyn` traits are needed.

## Module layout
`crates/ui-egui/src/components/`
- `mod.rs`
- `panel/{spec,state,host,dock,header}.rs`
- `button.rs`, `segmented.rs`, `search_box.rs`, `select.rs`
- `dialog.rs`, `toast.rs`, `escape.rs`
- `list.rs`, `form.rs`, `section.rs`
- `code_view.rs`, `status.rs`

Files stay within 150-650 lines. `theme.rs`, `typography.rs` and `icons.rs` remain the base layer.

## Component 1: PanelHost

Types:
- `PanelId`: Waveforms, ScriptConsole, Netlist, Erc, FindReplace, SimSetup, Assistant, Browser, Inspector
- `PanelPlacement`: Floating, DockLeft, DockRight, DockBottom, FullTab
- `PanelState`: open, collapsed, placement, floating position and size, last non-tab placement
- `PanelSpec`: title, icon, id prefix, default placement, allowed placements, min/default size, collapsible, Esc policy

Best-of-all feature set:

| Feature | Taken from |
|---|---|
| Dock right / bottom, float, open as tab | Waveforms |
| Compact switcher when narrow | Waveforms toolbar |
| Collapse to title card, separate remembered card position | Script Console, Netlist |
| Keep inside canvas | Script Console, Netlist |
| Default position that avoids neighbouring panels | Netlist |
| Auto-collapse Inspector on dock right, then restore | Waveforms |
| Width scales with font size, narrow-screen fallback | Browser, Inspector, Find |
| Header badge slot (Stale, "2 pending", language) | Waveforms, Assistant, ERC |
| Header action slot (Copy, Export, Setup) | Netlist, Assistant |
| New: double-click title to collapse, "Reset layout", saved layout | - |

Allowed placements:

| Panel | Float | Left | Right | Bottom | Tab | Default (unchanged from today) |
|---|---|---|---|---|---|---|
| Waveforms | x | | x | x | x | Right |
| Script Console | x | | x | x | x | Float |
| Netlist | x | | x | x | x | Float |
| ERC | x | | x | x | x | Float, bottom right |
| Sim Setup | x | x | x | x | x | Float, top left |
| Assistant | x | x | x | x | x | Float, right |
| Find & Replace | x | | x | x | | Float, top centre |
| Browser | x | x | x | | | Float, left edge |
| Inspector | x | x | x | | | Float, right edge |

Command palette, component picker and canvas toolbars are overlays, not panels. They reuse the
dialog/overlay and list components instead.

Issues this fixes (found by reading code; confirm live at the start of phase 1):
- ERC and Find are anchored every frame, so they cannot be dragged.
- Floating Waveforms has two close buttons, does not close on Esc, and is not kept inside the canvas.
- Netlist Preview says it is resizable but pins its content width.
- Assistant does not close on Esc.
- The waveform layout switcher exists twice (ribbon and viewer toolbar); both must use one component.

## Other components

| Component | Replaces | Merged features |
|---|---|---|
| `Button` (primary/secondary/danger/ghost, icon, selected, disabled) | 3 icon helpers + ad-hoc `ui.button` | Tooltip, disabled tint, selected state and pointer cursor on all |
| `Segmented` / `Tabs` | `selectable_label` loops (netlist, script, sim, drawer, palette, ribbon) | Accent marker, keyboard arrows, badge count |
| `SearchBox` | 8 filter boxes | Icon, clear button, pending focus, Enter event, Esc clears then closes |
| `Select` + `LayerPicker` | 8 combo boxes, 3 layer lists | One layer list |
| `Dialog` / `ConfirmDialog` | Unsaved-changes modal, axis dialog | Enter/Esc, inline error, danger button, dimmed backdrop |
| `ToastStack` | Error toast, probe toast | Severity, dismiss, timeout, wrapping, stacking |
| `SelectList` | Picker, palette, ERC, find, signals, pins | Arrow keys, Enter, scroll to selection, badge, trailing slot |
| `FormRow` / `DraftField` | Inspector rows, symbol rows, sim/corner/bridge/axis grids | Commit on blur, inline error, aligned labels, font-scaled widths |
| `Section` | Hand-made collapsibles | Header, chevron, action slot |
| `CodeView` (read-only + editable) | Netlist body, script editor, sim log, sim deck | Gutter with wrapped lines, highlighting, copy, export |
| `Badge`, `StatusDot`, `EmptyState`, `InlineMessage` | Ad-hoc badges, stale/error labels | Theme status colours only |
| `EscapeStack` | `if` chain in `actions.rs` | Topmost closes first, tool cancel order preserved |

## Phases
Normal phases: the user waived Teaching Phases for this refactor (2026-12-12).
Each phase: brief -> coder -> tester -> reviewer -> live browser check. Each keeps the app fully
working and can be committed on its own. Coder briefs may split a phase into smaller steps.

1. **Panel system.** First: worktree backup, reference screenshots (dark/light, 1440x900 and
   640x740), confirm the issues above, ADR 0011. Then: `components/` module, status colour tokens,
   `Button`, `PanelHost` (float, move, resize, collapse, dock, shared dock tabs, full tab) and
   `EscapeStack`. Migrate Script Console, Netlist, Waveforms, ERC, Find, Sim Setup, Assistant.
2. **Side panels and overlays.** Browser and Inspector on `PanelHost` (highest risk: canvas fit
   depends on their size), `Dialog`, `ToastStack`, overlay base for palette and picker, saved panel
   layout (`prefs.json` / IndexedDB).
3. **Content widgets.** `Segmented`, `SearchBox`, `Select`, `LayerPicker`, `SelectList`, `FormRow`,
   `Section`, `CodeView`, badges and empty states, applied everywhere including Home.
4. **Guard and docs.** `cargo xtask ui-components` fails on raw `Window::new`, `Area::new` or
   hard-coded UI colours outside `components/` and an explicit canvas/plot allow-list. Full
   regression pass and handbook chapter.
5. **Toolbar redesign.** The top ribbon becomes a floating card with dropdown menus and a static,
   customisable quick bar. Full spec in [Phase 5](#phase-5-toolbar-redesign-menus-and-a-quick-bar) below.
   After phase 4, so it is built on the finished content widgets and the guard.

### Small session, after phase 1 (approved 2026-12-12)
In this order:
- S1. Group the files of `crates/ui-egui/src` into feature folders. Moves only, as its own commit.
- S2. Opening a document never replaces another one: switch to its tab if it is already open, else use
  a new tab; only an untouched blank "Untitled" tab is reused. Same rule for examples, recents, files.
- S3. Selected items use normal text colour on the highlight, with a contrast test for all themes.
- S4. The corner-run fix below.
- S5. One tab group in the top bar: documents, then panel tabs, then `+`. Panel tabs exist only while the
  panel is opened as a tab, and all of them can be closed (Waveforms was always shown with results).

### Phase 1.5: several panels and separate windows (approved 2026-12-12)
- A. Desktop: "Open in new window" shows a panel in its own OS window. On the web it stays floating.
- B. Several panels of one kind. Docked and floating panels follow the active document. Tabs and windows
  of Waveforms, Netlist, ERC and Simulation Setup belong to their document, and so do pinned copies. Closing a document closes its pinned
  panels, after the usual unsaved-changes prompt.
- Before phase 2, because phase 2 saves the panel layout and this changes what is saved.

### After phase 2: schematic windows (approved 2026-12-12)
- C. A schematic canvas in its own OS window. Done (2026-12-12, [ADR 0016](./adr/0016-schematic-windows.md)):
  a document moves to a window with the canvas, ribbon and bottom toolbar. Browser and Inspector stay in
  the main window for now.

### Details for S4 and open checks
- Corner runs in a background document: switching documents during a multi-corner run loads the first
  result without its corner name, shows the run as completed and never runs the remaining corners.
  Older than this refactor; separate fix with its own tests. Also apply probes that were queued while
  the run finished in the background.
- To check on Windows desktop (found by code reading, not tried): egui may turn AltGr+C / X / V into
  copy, cut or paste on layouts that type characters with those combinations.

## Phase 5: Toolbar redesign, menus and a quick bar (agreed with the user 2026-12-12)
Status: planned, starts after phase 4. This section is the full brief; it needs nothing else from the chat. Code read for this section: `shell/ribbon.rs`, `shell/toolbar.rs`,
`shell/nav_pill.rs`, `app/shortcuts.rs`, `app/types.rs` (`RibbonTab`), `components/menu.rs`.

### Today
- `show_floating_ribbon` draws one pill (`theme.pill_frame()`) at the top left of the canvas: a
  `Schematic`/`Symbol` label (`show_mode`, a label only), then `View | Edit | Inspect | Simulate` as a
  mode switch (`show_tabs`, `ui_state.ribbon_tab: RibbonTab`), then that tab's groups, then `Search [S]`.
- The tools change with the tab: View (Fit, Grid, Pins); Edit (Select, Box, Wire, Components, Place,
  Copy, Cut, Paste, Dup, Move, rubberband mode, Snap, grid spacing, symbol drawing tools); Inspect
  (path, net count, Netlist, Make Symbol, Highlight, Clear, Find, ERC, Ascend); Simulate (Run/Stop,
  analysis mode, Setup & Log, Probe, Waveforms layout, OP, Import .raw).
- Code switches the tab for the user (`ribbon_tab = Edit` on paste, place and new documents in
  `app/tabs.rs`, `canvas/clipboard.rs`, `app/actions.rs`; `Simulate` on run).
- Rotate (`R`), mirror (`X`/`Y`, `Shift+F`) and delete exist only as keys. There is no Pan tool (middle
  mouse / `Alt` drag), no Bus tool, and ground, supply, ports and net labels are placed through
  Components or Place with `devices/gnd.sym`, `vdd.sym`, `ipin`/`opin`/`iopin.sym`, `lab_pin.sym`.
- `shell/toolbar.rs` already fits groups to a narrow canvas (extras, then labels, then groups by rank).

### Goals
- One floating card that looks like the Browser and Inspector cards and collapses like them.
- Every tool reachable from a menu; the most used ones one click away, always in the same place.
- The user chooses the quick-bar tools and can hide the quick bar.
- Usable by keyboard, with names and shortcuts on every icon.

### Layout
- **Row 1, menus:** `Schematic` (`Symbol` in a symbol document), `View`, `Edit`, `Inspect`, `Simulate`,
  then `Search [S]` and the customise (gear) and collapse buttons on the right. Menus are no longer a
  mode switch: each opens a dropdown of its tools, with icon, name and shortcut.
- **Row 2, quick bar:** static, dense icon buttons in groups with thin dividers and a small group label.
  Default set, from tools that exist or are cheap to add (new marked *):
  - View: Select, Box select, Pan*, Zoom in, Zoom out, Fit
  - Parts: Resistor*, Capacitor*, Inductor*, Diode*, NMOS*, PMOS*, NPN*, Part search (Components)
  - Power: Ground*, Supply*, Port*
  - Wire: Wire, Net label*, Bus*
  - Modify: Rotate*, Mirror*, Duplicate, Delete*
  - Simulate: Probe, Run/Stop
  Starred tools are one-click presets of existing actions (`set_tool(Place)` with `place_tool.symbol`
  set to the built-in symbol, `rotate_active_op_or_selection`, `flip_active_op_or_selection`,
  `delete_selection`), except Pan and Bus (open questions). New icons are needed for the parts, power,
  label, bus, pan and gear; `RotateCw`, `FlipH`, `Trash`, `Probe`, `Play` already exist.
- **Menus are the full set** (quick bar tools included):
  - Schematic: Make Symbol, Make Symbol (power top/bottom), Descend/Ascend, export SPICE/Verilog/VHDL.
    In a symbol document: Pin, Line, Rect, Arc, Polygon, Text.
  - View: Fit, zoom, Grid, Pins, grid spacing, panels (Browser, Inspector, Netlist, Waveforms, Console).
  - Edit: tools, parts, power, wire, clipboard, Move, Rotate, Mirror, Delete, rubberband mode, Snap.
  - Inspect: Netlist, Highlight, Clear highlights, Find & Replace, ERC, path and net count readout.
  - Simulate: Run/Stop, analysis mode, Setup & Log, Probe, Waveforms layout, OP badges, Import .raw.
- **Readouts and tool options** (wire elbow, place symbol and rotation, grid spacing, ERC count) move to
  a thin context strip under the quick bar that shows only while they apply (open question 4).
- The bottom navigation pill stays as it is.

### Behaviour
- Clicking a menu opens its dropdown; hovering across the row moves between open menus. Esc closes the
  menu only (`components/menu.rs` already does this).
- Picking a tool runs it and closes the menu. Selected tools show the selected state in the menu and on
  the quick bar; disabled tools are greyed with the reason in the tooltip (as Netlist does now).
- Nothing switches the toolbar for the user any more: the `ribbon_tab = ...` lines go away.
- Three states: full, menus only (quick bar hidden), collapsed to a small card at the top edge like the
  side panels' edge tabs. The canvas fit keeps using `layout.ribbon_rect`.
- Narrow canvas: the quick bar uses the `toolbar.rs` fitting; groups that do not fit go into a `»`
  overflow menu instead of disappearing. Menus never drop.

### Configuration and persistence
- One tool table, `shell/tools.rs`: `ToolId` (stable string key such as `place.resistor`), label, icon,
  shortcut, menu, group, `enabled`, `selected`, `run`. Menus, quick bar, overflow and the customise list
  all draw from it, so a tool is defined once. Rects keep the existing `ribbon.*` ids for tools that have
  one (tests and the web bridge use them); new tools register `toolbar.<tool_id>`, menus `toolbar.menu.<name>`.
- The gear opens a popover: tick tools on or off per group, move groups up or down, "Hide quick bar",
  "Restore defaults".
- Stored as `ToolbarPrefs { version, quick_bar: Vec<String>, quick_bar_shown, collapsed }` next to
  `SavedLayout` in desktop `prefs.json` and web `prefs_v1`, written with the same 0.75 s debounce.
  Read like `SavedLayout`: never fails, unknown tool ids are dropped, an empty or bad list gives the
  defaults, a new version gives the defaults.

### Accessibility
- Every icon has a tooltip `Name [Shortcut]` through `UiButton::tooltip`; group labels are text, not icons.
- Keyboard: `F10` or `Alt` focuses the menu row, arrows move between menus and items, Enter runs, Esc
  closes. egui menus need help for this; check early (step 3).
- Theme tokens only, normal text on the selection highlight (S3 rule), hit targets at least 24 pt.

### Steps
1. ADR 0015 (it changes "canvas toolbars are overlays" in this plan), reference screenshots dark/light at
   1440x900 and 640x740.
2. `shell/tools.rs` table built from the current ribbon functions, no visible change. Test: every
   quick-bar default and every tool is reachable from a menu.
3. Menu row: replace `show_tabs` and `RibbonTab` with menu dropdowns from the table; remove the
   automatic tab switching; update tests that click `ribbon.tab.*`. Keyboard navigation here.
4. Quick bar: static groups with dividers and labels, the starred presets, overflow menu, context strip.
5. Floating card frame and the three states, matching the side panel cards.
6. Customise popover and `ToolbarPrefs` persistence. Test: a damaged stored config gives defaults.
7. Live check on desktop and web, `STATUS.md`, handbook chapter.

Tests stay within the `AGENTS.md` budget: steps 2 and 6 add one each; looks are checked by screenshot.

### Open questions
1. Should the `Schematic` menu hold document tools (above) or replace the `File` menu in the top bar?
2. Pan: a real hand tool, or keep middle mouse / `Alt` drag and leave it off the quick bar?
3. Bus: a new tool (wire with a bus label), or out of scope for now?
4. Context strip under the quick bar, or tool options only inside the menus?
5. Does Reset Layout also reset the quick bar?
6. One quick bar for schematics and symbols, or one each (symbols need Pin, Line, Rect, Arc, Text)?
7. Show `Simulate` for symbol documents (hidden today)?

## Compatibility rules
- Control ids used by tests and the web bridge stay the same. New ids follow `<panel>.placement.<mode>`.
- Existing web bridge commands keep working, and one generic `set_panel_placement` is added.
- State moves to one place. Tests that read old fields are updated directly, with no duplicate state.
- A docked panel resizes the canvas; a floating one does not. Canvas fit tests must cover both.

## Risks

| Risk | Mitigation |
|---|---|
| Waveform mode is per document today, Script Console is global | Shared layout (decision 2 below), with tab-switch tests |
| Resize snap-back (previously fixed for Waveforms) | egui owns docked sizes; regression test |
| Esc order regressions | Table-driven test of current order before replacing it |
| Canvas re-fit jumps when docking | Fit tests per placement |
| Saved layout from a larger screen or damaged file | Validate finite numbers, clamp to canvas, fall back to defaults |

## Decisions (approved by the user, 2026-12-12)
1. Several panels docked on the same side share it as tabs.
2. Panel layout is shared by all open documents, while content stays per document.
