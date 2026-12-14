# Plan: FerroSchem in a Phone Browser

Status: **all seven phases built (2026-12-13).** The user checked phases 1 and 5 on a phone and
their findings are fixed; phases 2 to 4, 6 and 7 are not yet checked on a phone. The user said yes
to this plan on 2026-12-13 with the defaults of the open questions at the end, asked for open
full-screen pages to show as tabs (section 3), and asked for the work to go on
`refactor/ui-components`. The pass on a real phone of each size (phase 7) is the user's to do; the
cloud build can only run the headless tests.

## Why
FerroSchem runs on the desktop, natively on every platform, and as a web build on laptops and
tablets. In a phone browser it opens, but it was laid out for a mouse and a wide window: buttons
are small, the top bar runs out of room, the side cards cover the canvas in landscape, and the
canvas has no touch way to pan or open a context menu. This plan says what each part of the UI
becomes on a phone, how the canvas works by touch, and in which order to build it.

## What happens on a phone today (measured on `main` at `146e895`, 2026-12-13)
The web build compiles (`cargo xtask web --release`). A browser could not be downloaded in the
cloud machine used for this plan, so the layout was measured headlessly instead: the real
`FerroSchemUi` was run in an `egui::Context` at 390x844, 360x800, 844x390 and 800x360 points, on
Home and with a sample open, and the panel and control rectangles were read from `last_layout`.
The eframe web runner sets one point to one CSS pixel, so these sizes match a phone held upright
and sideways. Touch behaviour was read from the code. A check on a real phone is still to be done.

| Area | What was seen | Where |
|---|---|---|
| Top bar | At 390 and 360 pt the tab's close button overlaps Run and the new-tab button overlaps the Console button (for example close at x 268-290 and Run at x 267-289). The tab title is squeezed to 34-64 pt. The bar is 38 pt tall. | `shell/mod.rs` (compact below 840, ultra compact below 760), `shell/top_tabs.rs` |
| Toolbar card | Falls to the fitted form below 640 pt (`FITTED_BELOW`), takes 366x88 pt at the top of an upright phone in three rows: the five menus and search, then customise and fold, then only Select, Box select, Zoom in, Zoom out, Fit and an overflow button. Wire and Place are behind the overflow. | `shell/toolbar.rs`, `shell/ribbon.rs` (`MIN_CARD_WIDTH` 640, `NARROW` 480) |
| Side cards | Upright: both collapse to 28 pt edge tabs (good). Sideways: the canvas is 844 pt wide, above the 760 pt `NARROW_CANVAS` limit, so both cards open and cover about 270x190 and 280x160 pt of a canvas only 316 pt tall; the zoom pill overlaps the Browser card. | `shell/auto_collapse.rs`, `components/panel/side.rs` |
| Zoom pill | 309 pt wide at the bottom, buttons 22 pt. | `shell/nav_pill.rs` |
| Tap targets | Every control measured is under 32 pt on its short side, on phones and on desktop alike (buttons 22-24 pt, rows 21 pt). The common guideline for a finger is 44 pt. | `components/button.rs`, `style/typography.rs` |
| Text | Body text 13 pt by default (slider 10 to 15). Readable on a laptop, small on a phone at arm's length. | `style/typography.rs` |
| Home | Upright, the menu folds to a rail and example cards stack in one column (good). Sideways, the 390 pt height cuts the menu: About and Keyboard shortcuts sit below the screen. | `home/mod.rs` |
| Menus | Dropdowns are 250 pt wide and up to half the window tall: they fit, but rows are 21 pt. | `components/menu.rs` |
| Dialogs | Blocking dialogs already shrink to the screen less 48 pt (at least 160 pt). Floating windows have minimum sizes of 340x220 and 200x180 pt, and the waveform dialog is a fixed 370x250 pt, wider than a 360 pt phone. | `components/dialog.rs`, `components/panel/spec.rs`, `waveform/dialog.rs` |
| Canvas by touch | One finger drags a selection box or moves parts, as a mouse would. Panning needs the middle or right button, Alt or Space, none of which a phone has. Pinch zoom probably works, since egui folds a pinch into `zoom_delta()` and the canvas reads it. Two-finger pan is not read (`multi_touch().translation_delta` is unused). The context menu opens only on a right click; a long press does nothing. Wire previews follow the hover point, which a finger only has while it touches. Rotate, flip, delete and cancel are mostly keyboard shortcuts. | `canvas/mod.rs` |
| Waveform viewer | Pinch zooms the X axis. Cursors and notes are moved by small handles; many actions are keys (F, C, A, B, arrows) that only work while the pointer is over the plot. | `waveform/interact.rs`, `waveform/keys.rs` |
| Web page | `100vh` is used for the canvas, which phone browsers measure with the address bar hidden, so the bottom of the app can sit under the bar. No safe-area padding for screen notches. No `touch-action` or callout rules, so a long press can open the browser's own menu or select the page. | `apps/ferroschem-web/index.html` |

## Main decisions

### 1. Size classes and input mode are two separate things
A **size class** decides the layout; an **input mode** decides how big things are and how gestures
work. A tablet with a keyboard and trackpad keeps today's sizes; a tablet used with fingers gets
bigger targets but keeps today's layout.

Size class, from the window in points (CSS pixels), recomputed every frame:

| Class | Rule | Layout |
|---|---|---|
| Phone | width below 600, or height below 480 | The phone layout in this plan. |
| Regular | everything else | Today's layout, unchanged (laptop, tablet, desktop). |

The height rule is what catches a phone held sideways (360 to 430 pt tall), which today gets the
tablet layout. 600 pt keeps small tablets upright (about 744 to 820 pt wide) in the regular class.

Input mode: **touch** from the first touch event until a mouse move without a touch (egui reports
touches as `Event::Touch`), **pointer** otherwise. The web build starts in touch mode when the
browser reports a coarse pointer. Touch mode raises tap targets and fonts (below) in both classes.

Both live in one place, a `Layout` value next to `UiMetrics` in `style/`, so no widget reads the
window size on its own. The existing narrow-window rules (`FITTED_BELOW`, `NARROW_CANVAS`, the
top bar's compact forms) stay for the regular class.

### 2. Minimum sizes in touch mode
- **Tap targets:** 44x44 pt hit area for every button, row, tab and handle; the drawn part can be
  smaller (an icon of 20-24 pt) as long as the hit area is 44 pt and does not overlap a neighbour.
  At least 8 pt between separate targets.
- **Rows** in lists, menus and sheets: 48 pt.
- **Text:** body 15 pt by default in touch mode (the slider's range grows to 12-18 pt); labels and
  captions no smaller than 12 pt; text fields 16 pt, because phone browsers zoom the page into a
  smaller field when the keyboard opens.
- **Canvas picking:** a tap hits anything within 12 pt on screen, nearest first; pins and wire ends
  win over bodies, so a wire can start from a pin without zooming in.
- **Drag handles** (waveform cursors, notes, sheet grips): 44 pt hit area, drawn at least 6 pt thick.

### 3. The phone layout
The canvas fills the screen. Controls sit at the bottom, where a thumb reaches, and everything
else opens as a sheet over the canvas and closes again.

- **Top bar, 44 pt:** Home (or Back inside a subcircuit), the document's name (a tap opens a tab
  sheet listing open documents, with New and Close), the save state as a dot beside the name, Run
  when simulation is set up, and a More button that holds File, theme, Console, assistant and
  Preferences. Nothing overlaps: what does not fit goes into More, by rank.
- **Toolbar card → bottom tool dock:** one row of five 48 pt slots at the bottom: Select, Wire,
  Place part, Undo, and Tools. Tools opens a sheet with command search at the top and the five
  menus (Document, View, Edit, Inspect, Simulate) as sections below, filled from the same menu data
  as the desktop card (`shell/ribbon_menus.rs`), so a new command shows up in both. Customising and
  folding the toolbar stay desktop and tablet only.
- **Selection bar:** when something is selected, a row above the dock shows Rotate, Flip, Move,
  Copy, Delete and Properties. While drawing a wire or placing a part it shows that tool's own
  actions (below). It replaces the keyboard shortcuts a phone lacks.
- **Zoom pill → one Fit button:** a round 44 pt button above the dock's right end. Zoom is by
  pinch; zoom in, zoom out and the grid settings move into Tools > View.
- **Side cards → bottom sheets:** Browser and Inspector open as sheets that rise from the bottom
  with three stops (a peek strip, half screen, full screen) and a grip to drag between them. The
  edge tabs go. Properties on the selection bar, or a double tap on a part, opens the Inspector.
  ERC results and Find/Replace open as sheets too, so the canvas stays in view while the user
  steps through their results. Only one sheet is open at a time.
- **Menus and context menus → action sheets:** a full-width list of 48 pt rows rising from the
  bottom, with a Cancel row. One new component, `components/sheet.rs`, draws every sheet, built on
  `Overlay` so the `ui-components` guard still holds.
- **Dialogs:** short questions (save changes, confirm delete) stay centred dialogs, at full width
  less 16 pt with stacked buttons. Anything with a form (Preferences, simulation setup, export,
  netlist preview, component picker, property editors with many fields) opens as a **full-screen
  page** with a title row, a Back button and the main action on the right.
- **Floating windows → full-screen pages:** schematic windows, the script console, the netlist
  preview, the waveform viewer and the assistant (which needs the keyboard) each take the whole
  screen when opened, with Back to the canvas. Several windows side by side stay a desktop and
  tablet feature.
- **Several pages open → page tabs (user, 2026-12-13):** when more than one full-screen page is
  open, say the waveform viewer and the console, a strip of tabs under the top bar names each open
  page, with the canvas as the first tab. A tap switches pages, a swipe along the strip scrolls it,
  and each tab has a close button with a 44 pt hit area. The pages keep their state while hidden.
  Bottom sheets stay one at a time and open over whichever page is showing.
- **Status bar:** off in the phone class; the save dot in the top bar carries its main message.
- **Toasts:** full width at the top, under the top bar, so they never cover the dock.
- **Home:** one column. The menu becomes a row of tabs under the top bar (Recent, Examples,
  Preferences, More) instead of a side rail; example and recent cards keep their thumbnail at full
  width and a shorter caption.
- **Sideways phone:** the same rules, turned for the short screen: the top bar shrinks to 36 pt,
  the dock becomes a vertical rail of the same five slots on the right edge, the selection bar
  runs down beside it, and sheets open from the right as side sheets up to 360 pt wide instead of
  from the bottom.

### 4. Touch gestures on the canvas
| Gesture | Select tool | While drawing a wire | While placing a part |
|---|---|---|---|
| Tap | select the nearest item (12 pt reach); tap empty space to clear the selection | add a corner at the snapped point, or finish on a pin or wire | — |
| Double tap | open the Inspector for the item; on empty space, zoom in a step at that point | finish the wire here | place here |
| Long press (about 0.5 s) | context menu as an action sheet for the item, or for the canvas (paste, select all, fit) | — | — |
| Long press, then drag | selection box | — | — |
| One-finger drag on empty space | pan | pan | pan |
| One-finger drag on a selected item | move the selection (snapped) | — | move the part under the finger |
| Two fingers | pinch to zoom and drag to pan at the same time, about the centre of the fingers | same | same |

egui already reports a long press as `Response::long_touched()` and a pinch through
`InputState::multi_touch()`, so these are read in `canvas/mod.rs` next to today's mouse handling,
gated on touch mode. A stylus works like a finger at first (open question 8). A gesture never
starts two actions: once two fingers are down, the one-finger action under way is cancelled and
undone.

### 5. Drawing wires and placing parts by touch
**Wires (tap to tap, with a lens):** pick Wire on the dock. A finger hides the point it touches, so
while the finger is down a small round lens is drawn about 60 pt above it, showing the canvas
magnified with the snapped point and any pin it will join. Lifting the finger sets that point:
the first lift starts the wire, each next lift adds a corner, using today's Manhattan route
preview (`crates/engine/src/editing/wire_route.rs`) between them. Landing on a pin or a wire finishes it; so does a
double tap or Done on the selection bar. The selection bar while drawing shows Undo corner, Flip
route (which way the corner turns), Done and Cancel. Pan and zoom still work with two fingers in
the middle of a wire.

**Parts (pick, then drag a ghost):** Place part opens the component picker as a full-screen page
with search and recently used parts first. Picking one goes back to the canvas with the part as a
ghost at the centre of the view. Dragging the ghost moves it, snapped; Rotate and Flip on the
selection bar turn it; Place drops it and keeps a new ghost of the same part for the next one;
Done ends. Wires and labels already near a pin show the same join marks as on the desktop.

**Moving, copying, deleting:** drag a selected item to move it; Copy, Paste (from the canvas long
press) and Delete are on the selection bar and context sheet. Every edit is one undo step, as
today; Undo is always on the dock.

**Text and properties:** editing a field brings up the phone keyboard. The web page listens to the
browser's visual viewport and tells the app how much of the screen the keyboard covers, so the
open sheet or page scrolls its field above the keyboard instead of under it. Enter moves to the
next field; Done closes the keyboard.

### 6. The web page around the app
- `height: 100dvh` (with `100vh` as a fallback) so the app fits between the browser's bars, and
  a redraw when it changes or the phone is turned.
- `viewport-fit=cover` and the `env(safe-area-inset-*)` values passed into the app as margins, so
  no control sits under a screen notch or the home indicator.
- `touch-action: none` on the canvas element only, so pinch and pan reach FerroSchem and not the
  browser's page zoom; `overscroll-behavior: none` to stop pull-to-refresh; no long-press callout
  or text selection on the canvas.
- The manifest allows both orientations; installed as an app it opens full screen.

### 7. The waveform viewer on a phone
Opens as a full-screen page. One pane shows at a time, with a switcher of pane names at the top;
the signal tree, the cursor table, measurements, notes and the spectrum each open as a sheet from
a small row of buttons (Signals, Cursors, Measure, More). Pinch zooms the X axis, two fingers pan,
a tap places cursor A, a second tap B, and cursors and notes drag by 44 pt handles. A long press
on a trace opens its menu as an action sheet (colour, move to pane, remove). Keyboard actions
(fit, undo zoom, nudge) get buttons in the More sheet. X-Y plots, logic lanes and sweep families
show as they do today; editing notes by text follows section 5.

### 8. What stays desktop and tablet only (shown on a phone as "available on a larger screen")
- Several floating windows side by side, docking, and customising the toolbar.
- The symbol editor's drawing tools (a phone can open and view a symbol, and edit its properties).
- Writing scripts in the script console (running a saved script and reading its output works).
- The Python runner, native file dialogs and the native menu bar (already desktop only).
- The status bar and the Keyboard shortcuts page.
- The read-only layout viewer from M11 opens for viewing; its tool panels stay larger-screen only.

## Built in phase 1 (2026-12-13, on `refactor/ui-components`)
- `crates/ui-egui/src/style/layout.rs`: `SizeClass` (phone below 600 pt wide or 480 pt tall) and
  `InputMode` (touch from any touch event, pointer again on a mouse move or wheel turn without
  one), set every frame in `app/frame.rs` and kept in the context for widgets to read.
- Touch mode: body text 2 pt bigger (15 pt at the default size, at most 17 pt), labels at least
  12 pt, a 44 pt top bar, wider gaps and an 11 pt reach around every widget, so egui's closest
  widget hit test gives a 22 pt button taps over about 44 pt. Not saved with the preferences.
- Phone top bar: Theme, the assistant, the console and Preferences move into one More menu
  (`shell/top_more.rs`), and Save stays in the File menu, so the tabs and New Tab keep their room;
  at 360 pt nothing overlaps.
- A phone-class window collapses both side cards, also when held sideways.
- Web page: `100dvh` height, notch and home-indicator padding, `touch-action: none` on the canvas,
  no long-press callout, text selection or pull-to-refresh, both orientations in the manifest,
  and touch mode from the first frame when the browser's main pointer is a finger.
- After the user's first check on a phone (2026-12-13): the open files and pages sit in one
  dropdown on a phone's top bar (`show_tab_menu` in `shell/top_tabs.rs`). Its button names what
  is on screen and how many tabs are open; the list has one row per document, its own pages
  indented under it, each with its close button, and closes after a pick. The More menu lists the
  themes in the menu itself, since the Theme submenu opened under the menu and could not be used,
  and the menu scrolls when a sideways phone is too short for it.
- Not done in phase 1 and planned later: the 44 pt hit area for icons drawn inside custom
  widgets (toolbar card, zoom pill), canvas gestures (phase 2) and everything after.

## Built in phase 2 (2026-12-13, on `refactor/ui-components`)
- `crates/ui-egui/src/canvas/touch.rs`, used in touch mode only. Two fingers pinch to zoom and drag
  to pan at once, about the fingers' centre; when the second finger lands, a one-finger move, box
  or pan under way is dropped with no edit left behind, and that press does nothing else until
  every finger is lifted.
- One finger dragged on empty canvas pans with the Select tool, whatever the pointer preference
  for an empty drag, and also pans while drawing a wire, placing a part or pasting. On a selected
  item it moves the selection, as before. A tap selects within 12 pt.
- Long press (egui's touch long press, about 0.8 s) selects the item under the finger. Lifted in
  place, it opens the canvas menu at the finger (`shell/canvas_menu.rs`): Properties, Rotate,
  Mirror, Duplicate, Copy, Cut and Delete on an item; Select All, Paste and Fit on empty canvas,
  using the toolbar's own commands. Dragged on, it draws a selection box. The menu opens when the
  finger lifts rather than while held, so the same press can still become a box. Phase 3 turned
  it into an action sheet on a phone.
- Double tap: on an item, opens the Inspector; on empty canvas, zooms in a step at that point;
  while drawing a wire, ends it.
- A phone used by touch keeps only Fit on the bottom pill, since two fingers zoom.
- Unchanged by touch for now: the probe tool and the symbol editor's drawing tools.
- Tests: `crates/ui-egui/tests/touch_canvas.rs`.

## Built in phase 3 (2026-12-13, on `refactor/ui-components`)
- `components/sheet.rs`: a sheet along the bottom of the screen, drawn on `Overlay` (which gained a
  bottom placement), with a grip, a title and a close button. It rests at three heights (a peek
  strip of 160 pt, half, and full less 12 pt); dragging the grip moves it and lets go at the
  nearest height, dragging it below the peek strip closes it, and a tap on the grip opens it fully
  or back to half. A sheet can dim the screen behind and close on a tap there.
- In the phone size class (`shell/phone.rs`), the toolbar card, the zoom pill, the status bar and
  the side cards with their edge tabs are not drawn. Instead:
  - A bottom tool dock, 60 pt, below the canvas: Select, Wire, Place, Undo and Tools.
  - Tools opens a full-height sheet with command search and the toolbar's five menus as sections,
    from the same tool table as the card (`menu_row_sized` in `shell/ribbon_menus.rs`, rows 40 pt).
    The settings rows of the View and Simulate menus (grid step, analysis mode) are not in it yet.
  - A selection bar over the bottom of the canvas when something is selected: Rotate, Mirror,
    Move, Copy, Delete and Properties. While drawing a wire: Done and Cancel. While placing,
    pasting or moving: Rotate, Mirror and Cancel. It scrolls sideways when the screen is too
    narrow, and waits while a sheet is open.
  - A round 44 pt Fit button at the canvas's bottom right, above the selection bar when it shows.
  - Browser and Inspector open as sheets, one at a time: opening one puts the other away, and
    opening Tools puts both away. Properties, a double tap on a part and the Tools sheet open them.
  - The long-press canvas menu is an action sheet with 44 pt rows.
- After the user's second phone check, the open-tabs dropdown is sized to its rows (160 to 300 pt
  wide, at most three quarters of the screen) and tall enough to show every tab, scrolling only
  when there are more than half a screen of them.
- A window below 600 pt wide or 480 pt tall gets this layout with a mouse too; zoom is then by the
  wheel, by pinch on a trackpad, or from Tools > View.
- Not done yet: the 44 pt top bar with its tab sheet (the dropdown stays), ERC and Find/Replace as
  sheets, a peek strip that shows a short summary, and sideways phones' right-hand rail (phase 7).
- Tests: `crates/ui-egui/tests/phone_chrome.rs`, the action sheet in `tests/touch_canvas.rs`, the
  tab list in `tests/ui_regressions.rs`.

## Built in phase 4 (2026-12-13, on `refactor/ui-components`)
- The user asked for the dock's Place to be a Part button: it opens the part picker as a page
  over the whole screen (`show_phone_picker` in `library/component_picker.rs`, on a full-height
  sheet). The page has a search box that waits for a tap (so the keyboard does not cover the
  list at once), a row of filter chips (All, Recent, Favorites, the categories and libraries),
  recently used parts first, then every part, one 52 pt row each with its category and library
  and a star for favourites. A tap on a row arms Place with that part, with its default
  properties, and goes back to the canvas. The desktop picker's preview and pre-placement
  fields are not on the phone page; properties are edited in the Inspector once placed.
- Placing by touch (`handle_place_ghost` in `canvas/touch.rs`): the part waits as a ghost at the
  centre of the view. A drag that starts within 48 pt of it moves it, snapped, without panning;
  a drag elsewhere pans; a tap elsewhere moves the ghost there. The selection bar while placing
  shows Part (pick another part), Rotate, Mirror, Place and Cancel. Place drops the part where
  the ghost is and puts the next ghost of the same part four grid steps to the right. With a
  mouse at phone sizes, a click still places at once.
- Wires by touch (`handle_wire_press`, `paint_lens`): a wire point is set when a finger lifts
  about where it came down (within 8 pt), however long it was held; a slide pans and sets
  nothing. While the finger is held still, a 116 pt lens 60 pt above it (below it near the top
  of the canvas) shows the canvas 2.5 times larger around the snapped point, with the route
  from the last point and the snap mark for a pin or a wire. Landing on a pin or a wire ends
  the wire, as before; so do Done and a double tap. A long press no longer does anything else
  in the wire tool. Not done: Undo corner and Flip route on the bar.
- Typing on a phone: the web page asks the browser to shrink the page for the keyboard where it
  can (`interactive-widget=resizes-content` in the viewport tag), keeps the page from scrolling
  to the typed-in field, and gives the field the app types through 16 px text, so the browser
  does not zoom the page in when a field is tapped. Where the browser lays the keyboard over the
  page instead, the web app reads how much it covers from the visual viewport each frame
  (`keyboard_inset_css_px` in `apps/ferroschem-web/src/pwa.rs`, into
  `FerroSchemUi::keyboard_inset`); sheets and the part page then end at the top of the
  keyboard, and the field being typed in scrolls to the middle of its sheet
  (`keep_focused_field_in_view` in `shell/phone.rs`). The app's own text stays at 15 pt in
  touch mode; Enter ends the edit and closes the keyboard (moving on to the next field is not
  done).
- Tests: the part page, the ghost and Place, and the wire by taps with the lens in
  `tests/touch_canvas.rs`; sheets above the keyboard in `tests/phone_chrome.rs`.

## Built in phase 6 (2026-12-13, on `refactor/ui-components`)
- The waveform viewer on a phone (`waveform/phone.rs`; the phone flag follows the main window,
  so a small pinned window on a desktop keeps the mouse layout). One pane shows at a time: a
  row of pane names picks it (the pane picked is the viewer's target pane), and the others keep
  their trace colours. An export still draws every pane.
- In place of the toolbar and the side drawer, a row of four 52 pt buttons opens sheets:
  Signals (the signal tree), Cursors (the cursor table), Measure, and More. More holds what the
  keyboard and the toolbar's menus do: fit, undo zoom, log X, add an expression or a pane, the
  cursors on or off, which cursor moves, step it back or forward, snap, Stats, Spectrum and
  Notes (each its own sheet), keep a run to compare, the grid, legend and overview strip, and
  export. Rows are 44 pt tall.
- Gestures (`process_phone_touch` in `waveform/interact.rs`): two fingers pinch to zoom X about
  their centre and pan X together; one finger pans X, or moves a cursor when it starts within
  22 pt of the cursor's line (a 44 pt handle); a tap places cursor A, the next tap cursor B, and
  so on, switching the cursors on first if they were off; a tap on a legend chip attaches the
  next cursor to that trace. Lifting two fingers places nothing. Notes drag by a 44 pt handle
  around their text or point. Double tap no longer fits, as two taps place A and B; Fit is in More.
- A long press opens the menu as an action sheet. On a trace's legend chip: 44 pt colour
  swatches, the theme colour, attach cursor A or B, hide or show, edit the expression or label,
  move to a new pane or another pane by name, and remove. Elsewhere: the pane or axis menu in a
  sheet.
- The axis and expression dialog opens as a full-height sheet above the keyboard, its fields as
  wide as the screen, with the same Apply, Auto and Cancel.
- From the user's phase 5 check on an iPhone: the page tabs and their close marks now share one
  row, each page's close mark inside its tab's rounded box, all centred on the strip; the strip
  only scrolls to show the open page when it is out of view, so Canvas is no longer pushed off
  the left edge.
- X-Y plots, logic lanes and sweep families show as they do on a larger screen. A note placed on
  a phone is anchored to the pane shown, by its place in what the phone draws.
- Tests: `tests/phone_waveforms.rs` (one pane and the switcher, the sheets and More, taps for A
  and B and a cursor drag, pinch and pan, the long-press sheet, the dialog as a sheet) and the
  tab strip's row in `tests/phone_chrome.rs`.

## Built in phase 5 (2026-12-13, on `refactor/ui-components`)
- In the phone size class the panels are drawn where a phone has room for them, whatever the
  user chose on a larger screen, which is kept and comes back on one (`phone_placement` in
  `components/panel/state.rs`; `PanelLayout::placement` gives the phone's, `preferred_placement`
  the user's). Browser, Inspector, ERC and Find are bottom sheets, one at a time, so the canvas
  stays in view while the user steps through ERC results or matches; the ERC sheet keeps the
  header's Re-run. The console, the netlist preview, simulation setup, the assistant and the
  waveform viewer are pages: the whole screen below the top bar, with Back, the panel's icon and
  title, the header tools that fit and a close button in one 44 pt row (`show_page_panel` in
  `components/panel/dock.rs`, the row in the new `components/page.rs`). Back shows the canvas
  and leaves the page open; close closes it. A page ends at the top of an on-screen keyboard.
- Page tabs (`shell/phone_pages.rs`): while any page is open, a 44 pt strip under the top bar
  shows Canvas first and then each open page, each with a close button 44 pt tall. A tap
  switches; the strip scrolls sideways when the pages do not fit; hidden pages keep their state.
  The strip shows with one page open too, so the way back to it is in view from the canvas.
- Preferences open as a page with Back (`show_preferences_page` in
  `shell/preferences_panel.rs`), with the categories stacked above their settings.
- Home in one column: on a phone the side menu becomes a row of tabs under the top bar (Start,
  Recent, Examples, Preferences, and More with Libraries, Environment, Keyboard shortcuts and
  About). The quick actions on Start stack one to a row below 420 pt; example and recent cards
  were already one to a row at full width.
- Messages (toasts) run full width along the top of the canvas or page on a phone, clear of the
  dock and the selection bar.
- Nothing to do for the other dialogs: export saves a file through the browser with no dialog;
  short questions (save changes, confirm) already fit a phone as centred dialogs; schematic
  windows of their own are a desktop feature and the web app never opens them; the part picker
  became a page in phase 4. The waveform viewer's own dialogs became sheets in phase 6.
- Tests: pages with the strip, ERC as a sheet, Preferences as a page and Home's tabs in
  `tests/phone_chrome.rs`.

## Built in phase 7 (2026-12-13, on `refactor/ui-components`)
- `SizeClass::sideways` (`style/layout.rs`): a phone wider than it is tall. Sideways, the top bar and
  the page tab strip are 36 pt at most, also in touch mode.
- The dock becomes a rail (`phone_rail`, a right `SidePanel` 64 pt wide) with the same five slots
  stacked, drawn by the same `dock_slots` function as the bottom dock.
- The selection bar becomes a column at the canvas's right edge, beside the rail, scrolling down when
  it does not fit; the Fit button moves to its left.
- `Overlay` gained a right placement, and `Sheet` opens from the right on a sideways phone: one size,
  at most 360 pt wide and as tall as its bounds, reaching over the rail to the screen's edge. A drag
  right on the grip past 40% of its width closes it. Every sheet (Browser, Inspector, ERC, Find,
  Tools, the part picker, the canvas menu and the waveform viewer's sheets) gets it with no change
  where it is used; `Sheet::side` can override the choice.
- Handbook chapter 76, [Size Classes, Sheets and a Phone Layout](../docs/02-rust-for-ferroschem/76-size-classes-sheets-and-a-phone-layout.md),
  and [ADR 0022](./adr/0022-size-classes-and-the-sheet-component.md).
- Tests in `crates/ui-egui/tests/phone_chrome.rs` at 844 × 390: the rail beside the canvas with its
  slots stacked, a shorter top bar than upright, the selection column beside the rail, and sheets
  opening from the right and closing on a drag right.
- Not done: a pass on a real phone of each size, which needs the user's phones.
- After the user's iPhone check of phase 7 (2026-12-13): on a phone's Home, with a document open,
  the Home button becomes a Back arrow to it; the tools line on Home is cut short with an
  ellipsis instead of running under its Environment button; the open-tabs button paints its
  arrow, since the app's font has no triangle and showed an empty box; the waveform viewer draws
  its axis labels inside the plot on a phone, so the plot fills the page (exports keep them
  outside, `PlotSpec::labels_inside`); the operating point table puts its filter on a row of its
  own on a narrow page; and a long press takes 0.5 s in touch mode instead of egui's 0.8 s.

## Phases
Each phase is usable on its own and leaves the regular layout as it is. Rough order:

1. **Foundations:** the web page fixes (section 6); the size class and input mode in `style/`;
   touch-mode sizes for tap targets and fonts; fix the top bar so nothing overlaps at 360 pt, and
   use the phone class to keep side cards collapsed on a sideways phone. Small, and it makes the
   app usable for viewing straight away.
2. **Canvas touch:** one-finger pan, pinch with two-finger pan, tap with 12 pt reach, long press
   context menu, double tap, and the Fit button.
3. **Phone chrome:** `components/sheet.rs`; the 44 pt top bar with More and the tab sheet; the
   bottom tool dock and the Tools sheet from the shared menu data; the selection bar; Browser and
   Inspector as sheets; action sheets for menus.
4. **Editing by touch:** wire drawing with the lens; part placement with the picker page and the
   ghost; property editing with the keyboard handling.
5. **Pages:** dialogs and floating windows as full-screen pages (Preferences, simulation setup,
   export, netlist preview, console, schematic windows); Home in one column with tabs.
6. **Waveform viewer on a phone** (section 7).
7. **Sideways phones and finish:** the right-hand rail and side sheets; a pass on a real phone of
   each size; a handbook chapter in `docs/02-rust-for-ferroschem/` and an ADR for the size classes
   and the sheet component.

Tests follow `CLAUDE.md`: no sweeps over window sizes and no pixel checks. A few behaviour tests in
the existing files: the phone class shows the dock and no toolbar card; a one-finger drag on empty
canvas pans and does not select in touch mode; a long press opens the context sheet; a two-finger
gesture cancels a started one-finger move without an edit left behind; a wire drawn by taps joins
the pin it ends on.

## Open questions (the user accepted every default, 2026-12-13)
1. **Full editing on phones, or viewing first?** Default: full editing, built in the order above,
   so viewing a design works after phases 1 and 2.
2. **One finger on empty canvas: pan or selection box?** Default: pan; the selection box is a
   long press then drag.
3. **Drawing wires: tap to tap with a lens, or press, drag and lift for each segment?** Default:
   tap to tap with the lens.
4. **Tools at the bottom (dock) or a smaller card at the top?** Default: the bottom dock.
5. **Sideways phone: a right-hand rail, or the same bottom dock as upright?** Default: the rail.
6. **Bigger targets and fonts on tablets used by touch too?** Default: yes, touch mode applies in
   both size classes.
7. **Smallest phone width to support?** Default: 360 pt.
8. **A stylus: like a finger, or like a mouse with hover?** Default: like a finger for now.
9. **Script console and symbol drawing on phones: view and run only?** Default: yes, as in
   section 8.
10. **Phone breakpoint at 600 pt wide or 480 pt tall?** Default: yes, as in section 1.
