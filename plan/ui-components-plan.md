# UI Component Library Plan (`crates/ui-egui`)

Status: **Phases 1, 1.5 and 2 and the small session done (2026-12-12)**. Next: the data loss bug in `STATUS.md`, then schematic windows.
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
- C. A schematic canvas in its own OS window. Separate session; needs Browser and Inspector on the
  panel host first.

### Details for S4 and open checks
- Corner runs in a background document: switching documents during a multi-corner run loads the first
  result without its corner name, shows the run as completed and never runs the remaining corners.
  Older than this refactor; separate fix with its own tests. Also apply probes that were queued while
  the run finished in the background.
- To check on Windows desktop (found by code reading, not tried): egui may turn AltGr+C / X / V into
  copy, cut or paste on layouts that type characters with those combinations.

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
