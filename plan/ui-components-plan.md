# UI Component Library Plan (`crates/ui-egui`)

Status: **Phases 1 to 7, most of phases 8 and 9, the small session, the data loss bug and schematic windows done (2026-12-12)**. Next: the user's hand check, then what phases 8 and 9 left for later.
Branch scope (user, 2026-12-12): every open item in `STATUS.md` up to and including phase 4, then phase 5
(toolbar redesign), phase 6 (start page), phase 7 (default theme), phase 8 (advanced waveform viewer) and phase 9 (UI polish). M11 (layout viewer, DRC/LVS/PEX) is out of scope for this branch.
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
6. **Start page in the panel style.** Home's menu and cards use the schematic view's panel frame,
   header and colours; the menu folds to an icon rail; a one-line status summary; richer recent cards
   kept across desktop restarts. Full spec in [Phase 6](#phase-6-start-page-in-the-panel-style-agreed-with-the-user-2026-12-12) below.
7. **Default theme.** A tweaked Gruvbox Dark becomes FerroSchem's default UI theme with a matching
   canvas palette; today's blue theme stays as Ferro Blue. Full spec in [Phase 7](#phase-7-default-theme-agreed-with-the-user-2026-12-12) below.
8. **Advanced waveform viewer.** Panel-style toolbar, stronger cursors, a saved measurement table,
   user labels, notes and trace colours, spectrum and X-Y views, sweep families, digital lanes and buses, a saved view and live updates. Full
   spec in [Phase 8](#phase-8-advanced-waveform-viewer-agreed-with-the-user-2026-12-12) below.
9. **UI polish.** Command palette with icons and shortcuts, Preferences from a top bar gear, dropdowns
   in Preferences, Run or Stop and status in the top bar, an optional bottom status bar, an empty-canvas
   hint, and smaller headers with a 13 pt default and font size sliders. Full spec in [Phase 9](#phase-9-ui-polish-agreed-with-the-user-2026-12-12) below.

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
Status: done (2026-12-12), see [ADR 0017](./adr/0017-toolbar-card-with-menus-and-a-quick-bar.md). Open questions took the defaults listed in `STATUS.md` item 7. This section is the full brief; it needs nothing else from the chat. Code read for this section: `shell/ribbon.rs`, `shell/toolbar.rs`,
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

## Phase 6: Start page in the panel style (agreed with the user 2026-12-12)
Status: done (2026-12-12). Open questions took the defaults listed in `STATUS.md` item 8. This section is the full brief; it needs nothing else from the chat.

### Today (`crates/ui-egui/src/home/`)
- `mod.rs` `show_home_page`: a solid `egui::SidePanel` rail (`theme.rail_frame()`, square, fixed to the
  window edge, width `metrics.home_sidebar_width`) with a back row, Start, Recents, Examples, a divider,
  Preferences, Keyboard shortcuts, About; under 720 pt it becomes a top bar (`theme.bar_frame()`). The
  content is a flat `CentralPanel` on `surface_base`.
- Start page order: three action cards (New Blank Schematic, New Blank Symbol, Open File), up to 4
  recent cards with "View all", featured examples (4 of 6 in `samples.rs`) with "Browse all 6", then
  `status.rs` `show_environment_status_panel`: four tall cards (Simulation & Compilers, Scripting &
  Automation, AI Assistant, Storage) plus PDKs & Symbol Libraries.
- Recent cards (`pages.rs` `render_recent_card_grid`, `thumbs.rs`): thumbnail, name, extension badge,
  "Open tab"; the path only on hover. `RecentDocEntry` holds `id` and `name` only; 12 entries.
- Home draws no top bar: `app/mod.rs` calls `show_home_page` instead of `show_workspace`, so the top app
  bar (`shell/mod.rs` `show_top_app_bar`: Home, File menu, Save, Undo/Redo, the tab strip of open
  documents from `shell/top_tabs.rs`, Console, AI Assistant, theme) is missing there.
- Desktop never stores recents (`DesktopPreferences` in `apps/ferroschem-desktop/src/prefs.rs` has no
  field for them); web stores them in IndexedDB (`apps/ferroschem-web/src/storage.rs`). Thumbnails are an
  in-memory cache (`HomeUiState::recent_scene_cache`), lost on restart.

### Goals
- The start page looks like the schematic view: the same panel frame, header, colours and icons.
- Keep today's order and content; make it shorter and more useful.
- Not a canvas: no grid, no dragging, no docking (the floating-on-grid version was rejected).

### Layout
- **Top bar (user, 2026-12-12):** the start page shows the same top app bar as the schematic view, drawn
  by the same `show_top_app_bar`: Home (shown as active), the File menu, the tab strip with the open
  schematics and symbols (a click goes back to that document), New Tab, and the theme dropdown from phase 7.
  Buttons that need a document (Save, Undo, Redo) are disabled on Home. The menu card and the content sit
  under the bar, so Home and the workspace share one frame at the top. The menu card's "Back to the open
  document" entry stays for keyboard users (Esc) but is no longer the only way back.
- **Left menu:** a card (`card_frame`, 8 px corners, 10 px padding, inset from the window edge like the
  Browser) with a shared panel header. Entries: Start, Recents, Examples, Libraries, Environment, divider,
  Preferences, Shortcuts, About. Back to the open document stays at the top.
- **Collapsible to an icon rail**, as on websites: a chevron in the header folds the menu to icons only and
  unfolds it again; every icon has a tooltip with its name; the content widens when folded; the state is
  remembered. Under 720 pt the menu starts folded instead of becoming a top bar.
- **Start page, top to bottom:**
  1. Three action cards: New schematic, New symbol, Open file.
  2. One status line card, e.g. "8 of 9 tools ready · OpenVAF missing", with a chevron that expands the
     tool rows in place and a link to the Environment page. Problems use `theme.warning` / `danger`.
  3. Recent cards: thumbnail, name, folder, last-opened time, extension badge, "Open tab"; pin and remove
     on hover and in a right-click menu; a missing file shows a marker and can be removed or located.
     Pinned entries come first. "View all" goes to Recents.
  4. Examples row with "Browse all".
- **Libraries page:** today's PDKs & Symbol Libraries row, Import Library and PDK variables.
- **Environment page:** today's four status cards, Refresh and the last-checked time.
- **Shortcuts page:** built from the phase 5 tool table (`shell/tools.rs`), so names and keys match the
  toolbar.
- Every section is a card with the shared header: icon, title, optional actions (View all, Refresh).

### Look
Theme tokens only (`style/theme.rs`): page background `surface_base`, cards `card_frame()` with
`surface_card` and `border_subtle`, hover border `border_active`, `text_primary` / `text_muted`, accent
`accent` / `accent_hover`, 16x16 stroke icons. Ferro Dark, Ferro Light, Gruvbox and Solarized all follow.
`theme.rail_frame()` is no longer used by Home; remove it if nothing else uses it.

### Persistence
- `RecentDocEntry` gains `opened_at` (Unix seconds) and `pinned`. Old stored entries without them still load.
- Desktop: recents (at most 12, plus pinned) go into `prefs.json` as `recent`, read like `SavedLayout`:
  a bad entry costs that entry only.
- Thumbnails: on desktop, re-render a recent file lazily when its card first shows, off the UI thread,
  with a size cap; on web keep today's storage. No thumbnail images are written to disk (open question 2).
- Menu folded state: `home_menu_collapsed` in desktop `prefs.json` and web `prefs_v1`.
- Missing file: checked when Home opens and on Refresh, never every frame.

### Steps
1. **Shared card header:** make `components/panel/header.rs` usable outside the panel host as a public
   `CardHeader` (icon, title, actions slot, optional chevron), used by the panel host and by Home. No visible
   change in the workspace.
1b. **Top bar on Home** (`app/mod.rs`, `shell/mod.rs`): draw `show_top_app_bar` before `show_home_page`,
   with Home active and document-only buttons disabled; check that the tab strip, File menu and theme
   dropdown work from Home and that the layout rects (`top.*`) still register.
2. **Menu card and icon rail** (`home/mod.rs`): replace the `SidePanel` rail with a menu card using
   `CardHeader`, the folded icon-only state with tooltips, the narrow-window rule, and persistence of the
   folded state. Add the Libraries and Environment sections to `HomeSection` (`app/types.rs`).
3. **Status line and Environment page** (`home/status.rs`): a summary of `HostEnvironmentStatus` (count of
   ready tools, names of the missing ones) with an expandable row list; move the four cards to the
   Environment page and the libraries row to the Libraries page.
4. **Recent cards** (`home/pages.rs`, `home/thumbs.rs`, `app/mod.rs` `record_recent`): folder and time
   always shown, pin, remove, missing-file marker, pinned first.
5. **Desktop recents across restarts** (`apps/ferroschem-desktop/src/prefs.rs`, `platform_io.rs`):
   store and load recents; lazy thumbnails. Test: a damaged stored recent list loads what is valid.
6. **Cards everywhere:** action, recent, example and section cards on `card_frame` with `CardHeader`;
   Shortcuts from the tool table; `theme.rs` clean-up.
7. Live check desktop and web, dark and light, 1440x900 and 640x740; `STATUS.md`; handbook chapter.

Tests stay within the `AGENTS.md` budget: step 5 adds one, step 4 one for pin/remove order; looks are
checked by screenshot.

### Open questions
1. Should Preferences, Shortcuts and About sit at the bottom of the menu card or in a second small card?
2. Desktop thumbnails: re-render from the file (planned) or store small PNGs next to `prefs.json`?
3. Does Reset Layout also unfold the menu?
4. Locate for a missing file: a file dialog, or only Remove?

## Phase 7: Default theme (agreed with the user 2026-12-12)
Status: done (2026-12-12). Open questions took the defaults listed in `STATUS.md` item 9. This section is the full brief; it needs nothing else from the chat.

### Decisions
- The new default UI theme is a lightly tweaked Gruvbox Dark, presented as FerroSchem's own theme.
  Working name **FerroSchem Dark** (slug `ferroschem_dark`); see open question 1.
- Today's blue `UiThemeId::FerroDark` stays as an option, renamed **Ferro Blue** (slug `ferro_blue`).
- Gruvbox is MIT licensed: keep its licence notice and a credit (see Licence below).

### Today
- `crates/ui-egui/src/style/theme.rs`: `UiThemeId` has `FerroDark` (default, blue), `FerroLight`,
  `Gruvbox`, `Solarized`; `UiTheme::from_id` holds the tokens. `Gruvbox` today: base `#282828`, card
  `#32302f` at 92%, elevated `#3c3836`, border `#504945`, active border `#fabd2f`, text `#ebdbb2`, muted
  `#a89984`, accent `#fe8019`, accent hover `#fabd2f`, success `#b8bb26`, danger `#fb4934`, corners 10/16.
  Its selection fill is only 9% accent (`apply`), the weakest of all themes.
- Canvas palettes are separate (`crates/render/src/palette.rs`, `PalettePreset::{DarkIc, LightCad,
  Paper}`; default `DarkIc`, a cool `#12161c` background with cyan wires). The canvas selection colour is
  hard-coded `#38bdf8` and net highlights use `HIGHLIGHT_PALETTE` (`canvas/overlay.rs`).
- Saved theme: desktop `prefs.json` key `theme` (written even when never changed, so `ferro_dark` is in
  most files), web `prefs_v1`, web bridge `set_theme`; all go through `UiThemeId::from_slug`.
- `ATTRIBUTION.md` has no row for Gruvbox or Solarized, although both themes ship today.

### Design
- **UI tokens:** start from today's `Gruvbox` tokens. Tweaks: a slightly deeper base (`#1d2021`-`#282828`
  range) so floating cards lift off it; card fill a step lighter than the base; `card_rounding` 8 and
  `pill_rounding` 14 to match the other Ferro themes. Exact values are tuned by screenshot.
- **States that must stand out on warm tones:** selection fill raised from 9% until selected rows clearly
  read, while `text_primary` stays at 4.5:1 on it (the existing contrast test in `theme.rs` guards this);
  hover border and focus ring in `accent_hover`; status colours (success, warning, danger, info) checked
  against the card fill.
- **Canvas palette:** a new `PalettePreset` (working name `FerroWarm`) that matches: background the theme
  base, grid one step lighter, wires aqua or blue, symbols green, pins red, text `#ebdbb2`, annotations
  purple / yellow. The canvas selection colour and the 8 net highlight colours move into the palette so each
  palette picks ones that stand out; on the warm palette they must stay distinct from wires and symbols.
- **Canvas follows the app theme (user, 2026-12-12):** today the panels change with the UI theme but the
  canvas does not, and the three palettes do not match any UI theme. From now on every UI theme ships with
  a matching canvas palette, and by default the canvas follows the theme:
  - New default: `FerroWarm` (above). Ferro Blue: today's `DarkIc`, tuned to its tokens. Ferro Light:
    `LightCad`, tuned. Gruvbox (if kept) and Solarized: new palettes from their own colours.
  - Each `UiThemeId` names its palette (`UiThemeId::canvas_palette()` or a field on `UiTheme`, at L4; the
    render crate only gains the presets).
  - The canvas palette picker (`home/prefs.rs`, "Schematic Canvas Palette") becomes an optional override:
    a first choice "Match app theme" (the default), then every palette, with `Paper` kept for printing.
  - State: `palette_preset: PalettePreset` in `FerroSchemUi` becomes a choice of "match theme" or a fixed
    preset; the canvas resolves it each frame, so a theme change repaints the canvas at once. The web
    bridge keeps setting a fixed palette and gains a way to set "match theme".
  - Saved prefs: `palette` gains the value `match_theme`. A stored `dark_ic` (written for everyone who never
    changed it) becomes `match_theme`; `light_cad` and `paper` stay as overrides. Unknown values read as
    `match_theme`.
  - A "Canvas follows app theme" setting, on by default: picking an app theme also changes the canvas.
    Turned off, the canvas palette is chosen separately. It is the same state as "Match app theme" in the
    palette dropdown: turning it off keeps the palette shown at that moment as the override.
- **Pickers become dropdowns (user, 2026-12-12):** the top bar's theme button (`shell/mod.rs`, "Cycle UI
  Theme", `FerroSchemUi::cycle_theme`) changes theme on every click. It becomes a dropdown that lists every
  theme by name, with the current one marked; same in Preferences > Appearance (`home/prefs.rs`, today a row
  of selectable labels for themes and for palettes). The canvas palette gets a dropdown too: "Match app
  theme" first, then every palette. Both use `components/menu.rs` so Esc closes only the open dropdown, and
  phase 3's `Select` where it fits. The button keeps its `top.theme` id. `cycle_theme` stays only as a
  command palette entry, or goes.
- **Light variant:** recommended a warm light pair (Gruvbox Light base) as the new default's light mode;
  today's cool Ferro Light stays (open question 2).

### Migration
- `from_slug("ferro_dark")` maps to the new default, because `ferro_dark` was written for everyone who never
  picked a theme (open question 3). `ferro_blue`, `blue` map to Ferro Blue; `gruvbox` keeps working.
- The web bridge and its tests accept the old and new slugs. A new slug is written on the next save.

### Licence
- `ATTRIBUTION.md`: rows for Gruvbox (MIT, Pavel Pertsev) and, while it ships, Solarized (MIT, Ethan
  Schoonover), with the colour values used.
- Their MIT notices in the repo's third-party licence notices (`NOTICE` or a `LICENSES/` file; follow
  how the font licences are kept).
- About page (`home/settings.rs`, "Open-Source Stack & Attributions"): one credit line each.
- The theme list in the UI shows "FerroSchem Dark", not "Gruvbox", for the new default (brand rule in
  `AGENTS.md`); the credit names Gruvbox.

### Steps
1. `UiThemeId`: add the new default, rename `FerroDark` to `FerroBlue`, slugs and aliases in `from_slug`,
   `label`, `all()` order (new default first). Test: old slugs load the intended theme.
2. Tokens for the new theme in `from_id` and its selection strength in `apply`; screenshots of the
   workspace, floating panels, menus, dialogs and Home in dark.
3. `PalettePreset::FerroWarm` in `crates/render/src/palette.rs`; move canvas selection and highlight colours
   from `canvas/overlay.rs` into `LayerPalette`. SVG/PNG export still works.
3a. Theme and palette dropdowns in the top bar and in Preferences, replacing the cycling button.
3b. Canvas follows the theme: a palette per UI theme, "Match app theme" as the default choice in
   `home/prefs.rs`, desktop `prefs.json` / web `prefs_v1` migration of `palette`, bridge support. Test: a
   stored `dark_ic` loads as "match theme" and `paper` stays an override.
4. Light variant, per the answer to open question 2.
5. Attribution, licence notices and About credits.
6. Live check desktop and web, every theme and palette pair at 1440x900; `STATUS.md`; handbook note.

### Open questions
1. Name: "FerroSchem Dark", "Ferro Dark" (reusing today's name for the new look), or something else?
2. Light mode: a warm light variant of the new default, or keep pairing with today's Ferro Light?
3. Users who chose the blue theme on purpose are also stored as `ferro_dark`: is moving them to the new
   default acceptable?
4. Keep a separate "Gruvbox" entry, now nearly the same as the default, or drop it?

## Phase 8: Advanced waveform viewer (agreed with the user 2026-12-12)
Status: done in part (2026-12-12). Open questions took the defaults listed in `STATUS.md` item 10, which also lists what was left for later (X-Y pane, sweep families, digital lanes and buses, live updates and a few smaller items). This section is the full brief; it needs nothing else from the chat.
Describe features only: no product names in this plan, the code or commit messages (`cargo xtask brand-check`).

### Today (`crates/ui-egui/src/waveform/`, `crates/waveform/`)
- Stacked panes (`WaveformPaneConfig`), left and right Y axes, log X and Y, axis limit and tick dialogs
  (`dialog.rs`), major and minor grid, legend, waveform theme menu (`WaveformThemeChoice`).
- A and B cursors (`cursor_a`, `cursor_b`), attachable to a trace from its context menu, with a compact
  readout (`drawer.rs` `show_compact_cursor_hud`, `measure.rs` `evaluate_cursors`). Hover readout of up to
  six traces (`paint.rs`).
- Box zoom, scroll and pinch zoom on X (Shift for Y), pan, double-click to fit, bounded zoom undo
  (`interact.rs`, `ZoomSnapshot`).
- Expressions (`expr.rs`, `expr_eval.rs`): arithmetic plus `abs`/`mag`, `db`, `ph`, `re`, `im`, `sqrt`,
  `ln`, `d()` and `integ()`.
- Measurements drawer (`drawer.rs` `show_measurements_drawer`): min, max, peak to peak, average and RMS over
  the visible window; for AC traces DC gain, -3 dB point, unity-gain frequency and phase margin
  (`analyze_bode`). Threshold crossings exist in `measure.rs` (`find_crossings`) but are not shown.
- Corner overlays of compatible plots with colour by corner, overlay of an external `.raw`, OP table
  (`op_table.rs`), export SVG, PNG and `.raw`, streaming min-max decimation for large files.
- Gaps: the toolbar (`viewer.rs` `show_waveform_toolbar`) is text buttons ("Fit", "Undo Zoom", "Log X",
  "Cursors", "Panel", "+ Expr", "+ Pane") unlike the rest of the app; cursors give no delta, slope or snap;
  measurements are a fixed list, not saved; no spectrum, X-Y or sweep-family views; digital signals
  (`SignalData::Digital`) get no hover readout or measurements; traces cannot be dragged between panes;
  the view is not saved with the design. A trace's colour can be picked only from a fixed swatch row in
  its context menu (`menus.rs`), and its label renamed in the expression dialog; there are no free text
  notes on the plot.

### Goals
- A viewer good enough for daily analog and mixed-signal work without exporting data elsewhere.
- Same look as the rest of the app: panel frame, icons, menus with shortcuts, theme tokens.
- Everything measurable by hand (cursors) is also available as a saved measurement that updates on rerun.

### Steps
1. **Look and toolbar (also agreed as UI polish, 2026-12-12).** Icon buttons in the phase 5 style, replacing today's text buttons, grouped: View (Fit, Undo zoom, Log X, Grid),
   Cursors, Traces (+ Expression, + Pane), Analyze, Export. Menus list every action with its shortcut;
   new shortcuts for fit, zoom undo, cursors on/off and next/previous trace. Uses `components/menu.rs`.
2. **Cursors.** Readout of each cursor's X and Y per trace, delta X, 1/delta X, delta Y and slope; snap
   modes (free, nearest sample, next peak or valley, next rising or falling crossing of a level) using
   `find_crossings`; horizontal Y cursors; a cursor table in the drawer; arrow keys nudge the active
   cursor by one sample; pinned markers that label a point on a trace and stay until removed.
2b. **Labels and colours (user, 2026-12-12).** Users add their own annotations: a text note placed at a
   point on the plot or attached to a trace at an X value (so it follows the trace when zoomed or after a
   rerun), an arrow or marker with an optional text, and a pane title. Notes can be moved, edited and
   deleted, and drawn in SVG and PNG exports. Each trace's colour can be changed to any colour (a colour
   picker beside today's swatches), from the legend chip or the trace's context menu, together with line
   width and style; "Reset colour" goes back to the theme's colour. Labels, notes and colours are part
   of the saved view (step 7).
3. **Measurement table.** Saved rows, each a measurement on a trace over the whole run or the cursor
   window: rise and fall time (10-90 % by default), delay between two traces at a level, period,
   frequency, duty cycle, overshoot, settling time to a band, slew rate, plus today's stats and AC
   readouts. Rows recompute when the dataset changes (`dataset_revision`), show per corner when overlays
   are on, and can be copied or exported as CSV. Computation lives in `crates/waveform` (`measure.rs`).
4. **Analysis views.** Spectrum of a transient trace (FFT over the cursor window or the whole run, window
   choice, resampling of the uneven timestep onto a uniform grid first) with THD and the harmonic list;
   an X-Y pane mode that plots one trace against another; more expression functions (`exp`, `log10`,
   `min`, `max`, `avg`, `rms` over a window, group delay).
5. **Sweeps and comparison.** Stepped or parametric runs drawn as a family with a colour scale and a
   legend of the swept value; click a curve to pick and highlight it; keep the previous run as a faint
   reference trace to compare against after a change.
6. **Digital and buses.** Logic lanes for digital signals with unknown and high-impedance states shown
   in their own colour, hover readout, edge snapping for cursors; group signals into a bus shown as
   hexadecimal, binary or decimal values.
7. **Navigation and data.** An overview strip of the whole X range with the current view marked;
   drag traces between panes and reorder or resize panes; a signal tree grouped by hierarchy with
   search; CSV export of visible traces; copy the plot as an image; save the viewer layout (panes,
   traces, colours, labels and notes, axes, cursors, measurements) with the design (open question 1).
8. **Live updates.** Traces fill in while a long simulation runs, where the simulator delivers partial
   results; the view keeps its zoom while data arrives.
9. Live check on desktop and web, dark and light themes; `STATUS.md`; handbook chapter.

Tests stay within the `AGENTS.md` budget: one each for the new measurements (against a known waveform),
the FFT on a pure tone, and loading a damaged saved view.

### Open questions
1. Saved view: inside the schematic file, or in a file next to it?
2. Should saved measurements also be written as `.meas` lines in the netlist, so the simulator computes
   them too?
3. Is an eye diagram view in scope for this phase?
4. Should digital lanes and buses (step 6) come before sweeps and comparison (step 5)?

## Phase 9: UI polish (agreed with the user 2026-12-12)
Status: done in part (2026-12-12): 9.1 to 9.4, 9.6 and 9.7 built; 9.5, the optional status bar, is left for
later. Defaults taken for the open questions are listed in `STATUS.md` item 11. This section is the full brief; it needs nothing else from the chat.
Describe features only: no product names in this plan, the code or commit messages (`cargo xtask brand-check`).
The waveform toolbar with icons and menus, also agreed in this round, is
[phase 8 step 1](#phase-8-advanced-waveform-viewer-agreed-with-the-user-2026-12-12) and is not repeated here.

### 9.1 Command palette with icons and shortcuts
- **Today** (`shell/command_palette.rs`): each row reads "Label  [command.id]" with the category beside
  it (`PaletteEntry` holds id, label, category, enabled); no icon, no shortcut, and the internal id is
  shown to the user. The search hint mentions command ids.
- **Change:** each row shows the tool's icon, its name, its shortcut on the right (from the phase 5 tool
  table, `shell/tools.rs`, so palette, menus and Shortcuts page agree) and the category as a muted
  group label. The command id is searchable but shown only in a tooltip. Disabled commands stay listed,
  greyed, with the reason in the tooltip. Recently used commands come first when the query is empty.
- **Steps:** 1. Add icon and shortcut lookup by command id to the tool table. 2. New row layout and
  grouping by category. 3. Recently used list (session only, or saved: open question 2).
- **Open questions:** 1. Show commands that have no tool table entry (scripting-only) or hide them?
  2. Remember recently used commands across restarts?

### 9.2 Preferences from anywhere
- **Today:** Preferences (Appearance, Typography, Navigation, Simulation) lives only on the start page
  (`home/prefs.rs`, `HomeSection::Preferences`).
- **Change:** a gear button in the top bar opens Preferences as a floating panel in the workspace, using
  the panel host (`components/panel/`, a new `PanelId::Preferences`) with the same categories and the same
  body code as the start page, so both stay identical. Changes apply live. On the start page the
  Preferences entry keeps working.
- **Steps:** 1. Move the Preferences body out of `home/` into a shared module drawn by both. 2. Add the
  panel and the gear (`top.preferences`), plus a shortcut and a command palette entry. 3. Save and restore
  its position like other panels.
- **Open questions:** 1. Floating panel or a modal dialog? 2. Shortcut: the common "Ctrl+," or another?

### 9.3 Dropdowns throughout Preferences
- **Today:** font family, base size, code font size and other choices are rows of selectable labels
  (`home/prefs.rs` `render_prefs_typography` and others); theme and palette move to dropdowns in phase 7.
- **Change:** every one-of-many choice with more than three options becomes a dropdown with the current
  value shown, using phase 3's `Select` and `components/menu.rs` (Esc closes only the dropdown). Choices of
  two or three stay as a segmented toggle. Each row uses `FormRow` (label left, control right).
- **Steps:** 1. List every choice in Preferences and decide dropdown or toggle. 2. Convert them.
  3. Live check at small and large base font sizes.
- **Open questions:** 1. Should font dropdowns show each name in its own font?

### 9.4 Simulation Run or Stop and status in the top bar
- **Today:** Run lives in the ribbon's Simulate group (Run [F5]); the run state (`SimRunStatus`: Idle,
  Running, Completed, Failed) is shown in the Simulation panel only, so it is hidden from other views.
- **Change:** a Run button in the top bar that becomes Stop while a run is going, with a small running
  indicator and the analysis name; after a run, a short result badge (done with duration, or failed)
  whose click opens the Simulation log. Disabled with a reason for symbol documents. Corner runs show
  progress as "corner 2 of 5".
- **Steps:** 1. Top bar control bound to the same run and cancel actions as the ribbon (`top.sim`).
  2. Status badge and click-through to the log. 3. Corner progress. 4. Narrow top bar: icon only.
- **Open questions:** 1. Keep Run in the quick bar too, or only in the top bar? 2. Should a failed run
  also raise a toast, or only the badge?

### 9.5 Optional bottom status bar
- **Today:** the bottom navigation pill (`shell/nav_pill.rs`) floats on the canvas with zoom, fit, grid,
  grid step, pointer position and a tool hint. Phase 5 keeps it.
- **Change:** a setting "Status bar instead of the floating pill" (off by default) that docks the same
  items into a thin full-width bar at the bottom of the window, plus simulation state, save state
  (saved or unsaved, autosave) and selection count. Off, the pill stays exactly as today. The canvas fit
  uses the bar's height like it uses `layout.ribbon_rect`.
- **Steps:** 1. Move the pill's contents into shared drawing code. 2. Bar layout and the setting in
  Preferences > Appearance, saved in desktop `prefs.json` and web `prefs_v1`. 3. Canvas fit and narrow
  window rules.
- **Open questions:** 1. Should the status bar become the default later? 2. Which items go in the bar
  only, not the pill?

### 9.6 Empty-canvas hint
- **Today:** a new blank schematic shows only the grid.
- **Change:** while a schematic or symbol has no objects, a faint centred hint with three actions: Place
  part (opens the component picker), Wire, Open example (start page Examples), each with its shortcut.
  It disappears with the first object and never covers a click on the canvas. A setting turns it off.
- **Steps:** 1. Hint card drawn with theme tokens over the empty canvas. 2. Actions bound to existing
  commands. 3. Symbol documents get their own three (Pin, Line, Rect).
- **Open questions:** 1. Show it on every empty document or only the first few times?

### 9.7 Smaller headers, a 13 pt default, a new default font and font size controls (user, 2026-12-12)
- **Today** (`style/typography.rs`): base UI size 14 pt (`DEFAULT_UI_FONT_SIZE`), range 12 to 20, picked
  from preset labels in Preferences > Typography. Every other size is a fixed multiple of the base:
  page heading 1.6x, panel title 1.2x, section heading 1.07x, caption 0.85x with an 11.5 pt floor. Bar
  heights and widths (`UiMetrics::from_ui_size`) follow the base. Desktop stores `ui_font_size` in
  `prefs.json`, web in `prefs_v1`.
- **Change:**
  - Panel titles are too big (user, 2026-12-12: the side panel titles such as Browser and Inspector):
    the panel title scale drops from 1.2x to about 1.12x (tuned by screenshot), for every panel and dialog
    title that uses `panel_title_style`. The top bar text, page headings and section headings stay as
    they are.
  - Default base size 13 pt, plus a "Compact" option at 12 pt that also tightens spacing and bar heights.
  - A slider for the base size from 10 to 15 pt in 0.5 pt steps, with the value shown, replacing the
    presets. The caption floor drops so 10 pt still reads as smaller than labels.
  - **Shared size roles, set once and used everywhere (user, 2026-12-12):** four roles, each "Auto"
    (follows the base size and the scales above) or a size the user sets with its own slider in
    Preferences > Typography. Changing a role changes every place that uses it, across panels, the start
    page, menus, dialogs, the inspector, the component picker and the waveform viewer. Sizes only, no
    colours. "Reset to defaults" goes back to Auto at 13 pt.
    - **Header:** panel and dialog titles (today `panel_title_style`, `TextStyle::Heading` in the panel
      header), waveform plot titles. Start page headings (`page_heading`) follow the header role at a
      fixed ratio, so they stay larger and still change with it.
    - **Sub-header:** section headings (`section_heading_style`), waveform pane titles, group labels in
      menus and the quick bar.
    - **Body:** ordinary text, buttons, menu items, form values (`TextStyle::Body`, `Button`); this is the
      base size.
    - **Label:** captions, form labels, badges, hints, legend chips and axis labels (`TextStyle::Small`,
      `muted_caption`, `caption_size`, `badge_font_size`).
    Code text keeps its own code font size. Text drawn on the schematic canvas is part of the drawing and
    scales with zoom, so it is not a role.
  - Default UI font (user, typed 2026-12-12: "egui font face"): egui's own built-in proportional font,
    today's "Classic egui (Ubuntu)" option (`UiFontFamily::ClassicEgui`, the `Ubuntu-Light` face that
    egui 0.31 ships in `epaint_default_fonts`), replaces Inter (`UiFontFamily::Inter`, today's
    `#[default]`) as the default UI font; the user said it looks better in the app. It moves to the top
    of the list with a plain label such as "egui default (Ubuntu Light)"; Inter, IBM Plex Sans and
    JetBrains Mono stay selectable. The code font stays JetBrains Mono. egui ships only the Light weight,
    so headings drawn in this font have no semibold (`typography.rs` maps its bold family to
    `Ubuntu-Light` too); step 1's screenshot check confirms headers still stand out (open question 5).
  - Licence: the egui default fonts are already in every build but have no row in `ATTRIBUTION.md`. Add
    one for `epaint_default_fonts`: Ubuntu Light (Ubuntu Font Licence 1.0), Hack (MIT plus the Bitstream
    Vera licence), Noto Emoji (SIL OFL 1.1) and the emoji icon font (MIT), and ship the Ubuntu Font
    Licence text with the other font notices; About credits it with the bundled fonts.
- **Persistence and migration:** new fields `label_font_size`, `header_font_size`,
  `sub_header_font_size` (body is `ui_font_size`; absent or invalid means Auto) and `compact`, next to `ui_font_size`. A stored
  `ui_font_size` of 14, the old default, becomes 13 once (a prefs version number marks it done); other
  stored sizes are clamped into 10 to 15. In the same one-time step a stored UI font of `inter`, the old
  default, becomes `classic_egui`; any other stored font is kept.
- **Steps:** 1. New scales, the 13 pt default and egui's built-in font as the default UI font in
  `typography.rs`, plus the `ATTRIBUTION.md` row; check every bar, panel header and the
  start page at 10, 13 and 15 pt. 2. `TypographyConfig` gains the three overrides and `compact`;
  `apply` and `UiMetrics` use them. 3. Preferences > Typography: base slider, Compact toggle, three size
  rows with Auto and a slider (phase 9.3 row style). 4. Desktop and web prefs fields and the one-time
  migration. 5. **Replace hard-coded sizes with the roles:** every font size in the UI comes from a role
  helper in `typography.rs` (for example `header_font`, `sub_header_font`, `label_font`), never a literal or
  a private multiple. Known places today: `waveform/paint.rs` (`plot_title_sz`, `plot_pane_title_sz`,
  axis and chip sizes as multiples of body, a literal 11.5), `script/highlight.rs` (a literal 13 for code,
  which moves to the code font size), `components/panel/header.rs` and `host.rs` (`TextStyle::Heading`),
  and the `UiMetrics` caption and badge sizes. A grep for `FontId::proportional(`, `FontId::monospace(`
  and `.size(` outside `typography.rs` and the canvas drawing code should find nothing afterwards; add it
  to the `cargo xtask` checks if cheap. Live check: set each role to its smallest and largest value and
  look at every panel, the start page, menus, dialogs and the waveform viewer.
- **Open questions:**
  1. Slider ranges for the individual sizes: labels 10 to 15, sub-headers 11 to 18, headers 12 to 22?
  2. Should the code font size get the same slider (11 to 18 today)?
  3. Does Compact also shrink icons, or only text and spacing?
  4. Saved prefs cannot tell a user who picked Inter from one who kept the default: move everyone on
     Inter to the new default (planned), or only new installs?
  5. With egui's single Light weight, are headers distinct enough, or should the app bundle the
     matching Ubuntu Medium (same licence) for headings? **Answered (user, 2026-12-12): bundle Ubuntu
     Medium for bold headings.**

### Order and tests
Do 9.1 to 9.7 in order; each is one or two commits. Tests stay within the `AGENTS.md` budget: one for the
Preferences body drawn in both places with the same values, one for the status bar setting round trip,
one for the font size migration (old default 14 becomes 13, other values clamped).
Final live check on desktop and web, dark and light; `STATUS.md`; handbook chapter.

## Phase 10: Window layout (asked for by the user 2026-12-13, not built yet)

Status: built 2026-12-13 (see STATUS item 12 and chapter 73); the heading keeps its name so links stay valid.

### 10.1 The toolbar card centred (user, 2026-12-13)
The bar to centre is the floating toolbar card: its menu row (Schematic, View, Edit, Inspect,
Simulate, then search, settings and the fold button), the quick bar and the context strip. The
top app bar above it stays exactly as it is today: Home, File, Save, Undo and Redo and the tabs on
the left, and the theme, assistant, Console, Run status and save status buttons on the right. The
user said those buttons "can stay as it is"; in the code they share the top app bar with Home, File
and the tabs (`shell/mod.rs`), so phase 10 leaves that whole bar alone.

Width (user, 2026-12-13): a minimum only, no fixed maximum. The card sizes itself to its contents
and stays centred in the canvas. It can grow up to the full canvas width less an edge margin; only
once it fills that space does the quick bar move tools into its overflow menu, as it does today.
On a canvas narrower than the minimum, it fills the canvas less the margin. Defaults, to tune by
hand: minimum 640 pt, edge margin 12 pt at the sides and the same 12 pt gap above the card.

Search and settings stay in the centred card (user, 2026-12-13). The fold button keeps working
through its three steps (full card, menus only, folded), and each smaller form shrinks around its
own content and stays centred.

### 10.2 Native menu bar on the Mac desktop app
On macOS, put File, Edit, View, Inspect, Simulate and the rest in the system menu bar through a
native menu crate (for example `muda`), built from the same tool table as the toolbar menus, with
shortcuts and enabled states kept in step each frame. The in-window top bar can then drop its File
menu there and be slimmer. Linux, Windows and the web build keep the in-window menus. Open
questions: does the toolbar card keep its menu row on the Mac, or only the quick bar? Where do
recent files go (a File > Open Recent submenu)?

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
