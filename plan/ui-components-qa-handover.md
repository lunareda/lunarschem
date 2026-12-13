# UI components branch: live browser QA handover

Branch `refactor/ui-components`. Batches 1 to 6c tested `fb84127`; batches 7a to 7e retested `1e9aa1b`, which holds
the fixes of `6d08b1d`; batch 8 tested phase 10 at `f3ca12c`; batch 9
retested the menus at `31f4b5f`; batches 10a to 10g tested the new features at `54febfd`; batches 11a to 11d retested
the fixes at `16659fe`; batches 13a and 13b retested 11, 26 and 28 to 31 at `f700431`. **Start with "Result of the second retest".** The only code change made by the testing is the web
test hook (see the end).

## Result of the second retest (2026-12-13, `16659fe`)
**No known bug is open.** All 21 pending bugs were seen fixed in the browser: 2, 3, 4, 6, 7, 8, 9, 10, 12, 13, 14, 15, 16,
17, 18, 19, 20, 21, 22, 23, 25. Two limits: 15 was seen taking the other corner, not the longer path round a part;
the notice that names the child sheets saved (23) was not seen. **11** was seen fixed at `f700431`: in a 1148x560 window
the right part scrolls and the page list stays.

Bugs found while testing the new features (startup layout, status bar, waveform extras):

| # | Severity | Bug | State |
|---|---|---|---|
| 26 | low | Startup > Custom: the toolbar choice had no label | fixed in `55faec5`, seen in the browser |
| 27 | medium | A horizontal cursor could not be dragged; the plot zoomed | fixed in `b09a8ad`, seen in the browser |
| 28 | low | A dragged note jumped so its point sat at the pointer | fixed in `e95e600`, seen in the browser |
| 29 | high | A bus of lanes shown as traces or X-Y broke the plot, with no menu to recover | fixed in `e95e600`, seen in the browser |
| 30 | medium | "Ungroup Bus" could not be reached | fixed in `e95e600`, seen in the browser |
| 31 | low | The empty pane hint was drawn over logic lanes | fixed in `e95e600`, seen in the browser |

Not seen in the browser: the rest of 18 in `55faec5`, which drops every `/proc` line from the failure message.

Seen working: Clean, Remember last layout and Custom startup, the status bar, X-Y panes and back, temperature corners as
a family with one colour per run, picking a run, horizontal cursors and notes kept after a reload, logic lanes, buses.

To check by hand: the desktop app and the Mac system menu bar, the browser's save dialog, copying CSV, the snap modes,
Shift+Arrow on the plot.

## Pending after the first retest (2026-12-13, `31f4b5f`)
**All 21 below were fixed on 2026-12-13 after `31f4b5f`, in four commits that each name their bug numbers: palette and
menus (12, 10, 13, 3, 2, 4, 25, 7, 9), waveform and simulation (22, 18, 19, 20, 21), saving and wiring (23, 15) and
panels and messages (16, 17, 11, 14, 6, 8).** Notes for the retest: 15 now routes a new wire round a
part's body so it never runs over the part's other pin (regression test `tests/wire_routing.rs`); 11 is fixed in the
floating Preferences card, where the page list stays put and only the detail column scrolls, not on the Home page; 14
closes the newest error with Esc only once nothing else on screen wants Esc (a selection is cleared first); 6 makes the
card surfaces opaque; 8 draws small turned text with the font instead of stroke glyphs.

Fixed: **1** (the Edit menu scrolls to its end), **5** (menus are about 260 px wide) and **24** (a menu opened after a
shorter one has its full height; fixed in `31f4b5f`). **11** no longer
shows at 1148x643 because the Typography page fits; the list still shares the page's scroll area, so check it in a
smaller window.

Recommended order for what is left; details are in the table under "Bugs found":
1. Command palette height: **12**. Probably the same cause as 24 had: an area lays out inside last frame's size. 24 was
   fixed with `min_scrolled_height` in `components/menu.rs`.
2. Menus: **3**, then **2** and **4** together, **25**, **7**.
3. Waveform cursor drag: **22**.
4. Simulation messages: **18**, then **19** and **20**.
5. Name shown after saving in a subcircuit: **23**.
6. Command palette: **10**, **13**.
7. Arrow icons in the customise list: **9**.
8. Wire elbow through a part: **15**. The user decided (2026-12-13): route the wire around the part, not a warning.
9. Low: **16**, **17**, **14**, **21**, **6**, **8**.

Seen again in the retest: 2, 3, 4, 6, 7, 8, 9, 10, 12, 13, 14, 17, 18, 19, 22, 23. Not tested again, and their code did
not change in a way that matters: 15, 16, 20, 21.

New features tested and working: toolbar fold in three steps and back, Console button hidden on Home, folded Home menu
on one line, Preferences with the same size on every page, plot colours that follow the app theme, the Warm Dark and
Warm Light plot themes, inner padding in text fields (Notes and Preferences fields seen, not every field). Phase 10: the
toolbar card is centred when full, with menus only, folded and beside a docked Browser; it stays inside a 640 px wide
window with the » button; clicks on the canvas below it arrive. The menu row is centred over the icons.

Not proven: that an open menu stays above a floating panel it opens (they did not overlap). To check by hand on a Mac:
the system menu bar of the desktop app.

Screenshots named below are only on the machine that ran the tests.

## Roles (set by the user)
- The main agent does **not** drive the browser. It briefs the tester, reviews its report, and reads its
  screenshots. Batches 1 to 2c used the `browser-tester` subagent; from 3a on, where that agent is not
  available, the local model runs through the `local-agent` skill.
- Do not commit or push without the user's approval.

## Setup
1. `cargo xtask web --release` (only if the code changed; a build of `31f4b5f` plus the
   test hook is in `apps/ferroschem-web/dist`).
2. Serve it if port 8911 is not answering:
   `python3 -m http.server 8911 --bind 127.0.0.1 --directory apps/ferroschem-web/dist`
3. App: `http://127.0.0.1:8911/`. Screenshots: `.agent-shots/batchN/` (ignored by git, this machine only).

## How to brief the tester
The whole UI is one `<canvas>`; there are no DOM controls.
- **Batches:** at most 5 items and about 25 tool calls, the last one kept for the report. It stops mid-work
  when it runs out of steps.
- **Positions:** read `innerWidth`/`innerHeight` at the start of every run and convert
  `css = image_px * innerWidth / image_width`. The window size changed between runs, so never reuse
  positions. No blind clicks.
- **Pointer:** the app moves its pointer on `mousemove` only. Click = `mousemove`, `pointerdown`,
  2 frames, `pointerup`. Wheel needs a `mousemove` over the panel first.
- **Keys:** trusted `press_key` after a click on empty canvas. Synthetic key events are unreliable.
- **Tooltips:** hover without moving for 2 s or more.
- **Hooks:** `window.ferroschem.state()`, `.dispatch(cmd, params)` (setup only), `.lastResult()`.
  Samples: `rc_lowpass`, `divider_fsch`, `rlc_bandpass`, `opamp_inverting`, `nmos_common_source`, `res_sym`.
- **Narrow window:** the tester cannot resize. Open `/manifest.webmanifest` in a new tab and replace its
  body with a 640x740 iframe of `/`; build events with the iframe window's constructors. This works.
- **Helper:** `.agent-shots/qa-helper/` (this machine only) holds `qa.js`, a transient test circuit and the briefs of
  batches 3a to 9. Copy `qa.js` and `qa_tran.sch` into `apps/ferroschem-web/dist/` for a run and remove them
  afterwards. `qa.click('control.id')` clicks at the position from `control_rects` and returns what changed.
- **Screenshots:** the local tester can only write below `~/.claude/local-agent/`; copy them to `.agent-shots/`.
- **Trust:** it is good at clicking and reading state, weak at judging images. `registered_controls` means
  a control was laid out, not that it is visible. It reported three wrong results from this, so read the
  screenshot behind every visual PASS or FAIL.

## Bugs found
| # | Severity | Bug | Evidence |
|---|---|---|---|
| 1 | High | Edit menu is taller than the window and does not scroll. At 740 px height "Rubberband" is cut in half and "Snap to Grid" is off screen. At 851 px it covers the menu titles and the History bar. | `batch2c/03-edit-menu-narrow.png`, `batch2/04-menu-edit.png`; `dropdown` in `crates/ui-egui/src/components/menu.rs` has no height limit or scroll area |
| 2 | Medium | F10 with the pointer resting on a menu title opens that menu, not the first one, and Left/Right cannot leave it. One run, matches the code: hover overrides the keyboard every frame. | `show_menu_row` in `crates/ui-egui/src/shell/ribbon.rs` (about line 181). Likely fix: switch on hover only when the pointer moved |
| 3 | Medium | Simulate menu: the waveform placement buttons are stacked in a column without labels; they look meant to be a row. | `batch2/06-menu-simulate.png`; `PlacementSwitcher` call in `shell/ribbon_menus.rs` (about line 175) |
| 4 | Low | With one menu open, clicking another title closes everything: hover opens the new menu, then the click toggles it shut. Seen once, matches the code. | Same code as bug 2 |
| 5 | Low | Menus are about 600 px wide for short labels, so shortcuts sit far from their names. | `batch2/03-menu-view.png`; `ribbon_menus.rs:33` uses `available_width()` |
| 6 | Low | Canvas text shows through menus, toolbar and panels when zoomed in. | `batch2/04-menu-edit.png` |
| 7 | Low | Label repeats itself: "Rubberband: RB: Ortho". | `batch2/04-menu-edit.png` |
| 8 | Low | Name and value text on sideways parts is squashed and unreadable in the example previews. Clear at 158% and above on the canvas; small canvas zooms not checked. | `batch1/02-gate-examples-page.png` |
| 9 | Medium | Customise list: the buttons that move a group earlier or later show empty squares instead of arrows. | `batch3a/02-resistor-off.png`; `▲` and `▼` typed as text in `shell/ribbon_menus.rs:250,254`, not in the bundled fonts |
| 10 | Medium | The command palette does not find "fit". It lists engine commands only, so Fit, Zoom, Grid and the drawing tools are missing, while commands meant for agents ("Load Document", "List Instances") are listed. Running "Load Document" only gives the raw error "invalid parameters: missing string parameter `text`". | `batch3a/06-palette-fit.png`, `batch3a2/03-load-document.png`; `query_commands` in `shell/command_palette.rs` |
| 11 | Low | Preferences: the category list scrolls away with the page instead of staying put (Typography, 743 px high window). | `batch3a/09-prefs-typography.png` |
| 12 | Medium | After a search that left few results, the command palette stays only about two rows tall: as soon as the search is cleared, and when opened again. The whole list is in it. | `batch3b/10-palette-cleared.png` against `09-palette-first.png`; `batch3a2/02-recent.png`, `04-tooltip-over-palette.png`; compare the first opening in `batch3a/05-palette.png`. Likely the remembered size of the overlay area |
| 13 | Low | A toolbar tooltip stays on top of the command palette opened with S until the pointer moves. | `batch3a2/04-tooltip-over-palette.png` |
| 14 | Low | An error message stays until its x is clicked; Esc does not close it. Seen with the palette error. | `batch3a2/05-tooltip-after-move.png` |
| 15 | Medium | Wiring from the top pin of a vertical resistor to a part below it picks a vertical-first elbow that runs through the resistor and over its other pin. Both pins join one net, so the resistor is shorted without a warning. Probably older than this branch. | `batch4a/03-wired.png`: two nets listed where three are expected |
| 16 | Low | With panels docked on both sides, Preferences switches to its narrow layout, which has no "Restore Defaults" button. It sizes itself to the space between the docks, not the window. | `batch4c/01-prefs-docked.png`, `02-prefs-scrolled.png`; the `else` branch of `two_pane` in `home/prefs.rs`, bounds in `shell/preferences_panel.rs` |
| 17 | Low | An Inspector opened again beside a panel docked on the right is folded again after a reload. Seen twice. | `batch4c/05-after-reload.png`; `sync_side_docks` in `shell/auto_collapse.rs` starts a fresh record after a restore and collapses the card |
| 18 | Medium | When a simulation fails, the red message shows only simulator noise ("/proc/meminfo: No such file or directory", "No compatibility mode selected") and cuts off before the real error ("TSTEP is invalid"). The tooltip on "Failed" holds the whole raw log, about 35 lines, with the reason in the middle. | `batch5a/07-failed.png` |
| 19 | Low | While a run is going, the waveform viewer says "No simulation waveforms loaded" and still offers "Run Sim". After Stop nothing says that the run was stopped. | `batch5a/05-running.png`, `06-stopped.png` |
| 20 | Low | Simulation Setup as a floating card shows one line of the log at 643 px window height, so the log is hard to read there. | `batch5a/04-setup-log.png` |
| 21 | Low | Spectrum: a harmonic that is absent is listed at a wrong frequency (square wave at 100 kHz: H2 220 kHz, H4 420 kHz, H6 620 kHz). The value is leakage from the window function, about -58 dBc. In the side panel "dBc" wraps onto its own line. | `batch5c/03-spectrum.png`; `peak_near` in `crates/waveform/src/spectrum.rs` returns the edge of its search range |
| 22 | Medium | Dragging a waveform cursor with a quick pull zooms the plot instead of moving the cursor. A slow drag works. Seen twice and proven with a slow and a fast drag from the same line. | `batch5d/02-slow-drag.png`, `03-fast-drag.png`; `process_waveform_interactions` in `crates/ui-egui/src/waveform/interact.rs` tests the pointer's place when the drag is recognised, which may be more than 10 px past the press. Likely fix: use egui's `press_origin`, also for the start of the zoom box |
| 23 | Medium | After Save inside a subcircuit the tab and the sheet shown take the top file's name, although the child is still on screen. The files written are right. From the code, Make Symbol, ERC and the netlist also read this name, so Make Symbol there would suggest the parent's name (not tried). The message names only the top file, not the child's. | `batch6c/01-after-save.png`: "Path: x1", tab `qa_top.sch`; `mark_tab_saved` in `crates/ui-egui/src/app/saving.rs` sets the shown sheet's `document_name` |
| 24 | High | A toolbar menu opened after a shorter one is cut to the shorter one's height, with no scrollbar in sight. Edit after Inspect shows 5 of about 26 rows; Simulate after Inspect loses its Analysis list and waveform buttons. Simulate after Edit is complete. Scrolling with the wheel works. New in `6d08b1d`. | `batch7d/02-simulate-after-inspect.png`, `03-edit-after-inspect.png`; every menu shares the id `toolbar_menu_dropdown` (`shell/ribbon.rs`), an egui `Area` remembers its last size, and the new `ScrollArea` in `components/menu.rs` fits itself into it. Bug 12 looks like the same cause in `components/overlay.rs`. |
| 25 | Low | Moving through a menu with the arrow keys, the highlight is not drawn on greyed-out rows, so the cursor seems lost. The menu does scroll along. | `batch7a/04-keys-down.png`; `menu_row` in `shell/ribbon_menus.rs` paints it only when `state.is_ok()` |

To ask the user:
- After a reload Home opens on Start, not the last section. This may be intended.
- Waveform views are kept per file path, so notes and measurements on a sample or a design that was never saved
  are lost on a reload without a word. Is that intended?

## Results so far
- **Batch 1, start page: done, no failures.** Startup, top bar on Home, all eight sections, menu fold, tool
  status line, opening an example, pin and unpin, tab back to the document, scrolling, reload.
- **Batch 2, toolbar: done except the open items below.** Passed: menus open and close, Esc, F10 and arrows
  with the pointer elsewhere, Wire context strip, enabled tooltips, fold and expand, symbol toolbar,
  640 px wide layout. The Wire tool once turned on by itself; two tries did not repeat it, so it was
  probably a stray click.
- **Batch 3a:** gear list opens and closes, Resistor leaves and returns, disabled tooltip gives the reason,
  palette icons, shortcuts and categories, Preferences in all four categories, Esc and click outside: passed.
  Second run (`batch3a2`): running a palette command, the Recent heading, the overflow list at 640 px: passed.

- **Batch 3b: done, all passed** except bug 12 seen again. Theme from the top bar with the canvas following,
  palette picked on its own, following switched back on, Compact, base size up to 15 pt, all kept after a reload.

- **Batch 4a: done, passed.** Empty-document hint, placing two resistors, wiring, undo and redo, copy and paste
  with a new name (R3). See bug 15 for the wire path.

- **Batch 4b: done.** Docking left and right, two panels sharing a dock with tabs, floating, dragging and
  collapsing: passed. The first run reported Reset Layout as broken, but the button was scrolled out of sight and
  the click missed it. Tested again in `batch4c`: Reset Layout works, placement and the position of a moved
  panel are kept after a reload; see bugs 16 and 17.

- **Batch 5a: done, passed.** Run from the top bar, "Done in ..." status, its tooltip and click, Stop during a
  long run, "Failed" for a bad analysis. See bugs 18 to 20. The samples hold no transient analysis, so batch 5
  uses a copy of `rc_lowpass` with `.tran 20n 100u`.

- **Batch 5c: done, passed.** Rise time of an RC stage (2.139 us, right), spectrum of a square wave (637 mV
  fundamental, THD 42.9 %, both right up to the 10th harmonic), a note on the plot, the previous run as dashed
  copies, export menu. CSV is copied to the clipboard, not saved; the clipboard itself was not checked. Notes and
  measurements were gone after a reload, but the test hook had loaded the design without a path, and views are
  kept per path. Tested again in `batch5e` with a file opened the normal way: the tab, the note and the
  measurement all come back.

- **Batch 5b and 5d: done.** Passed: signal list and adding a trace, cursors with readout, Cursors tab, arrow keys,
  snap list, overview strip, trace menu and colour. Bug 22 is the one failure. Other failures in 5b were clicks on
  old positions (the cursor readout moves everything down) and were cleared in 5d. Not proven: the effect of a
  snap mode, and Shift with an arrow key (10 samples), because the test tool lets Shift go within the same frame.

- **Batch 6, 6b and 6c: done, passed** except bug 23. The question on closing a changed tab with Cancel, Save and
  Discard; going into a subcircuit and up; Save inside it writes `qa_child.sch` and `qa_top.sch` with the right
  parts; an edit in the child keeps the tab changed after going up, and the question appears. After Save in that
  question the tab stays open by design, because a browser cannot confirm a download.

- **Batches 7a to 7e (retest of `1e9aa1b`) , 8 (phase 10, `f3ca12c`) and 9 (menus, `31f4b5f`): done.** Results are in "Pending after the first retest".

## Still to test
- **Not proven by these runs:** the CSV text on the clipboard, what each cursor snap mode does, Shift with an
  arrow key over the plot, the browser's own save dialog (the test helper replaces it with a recorded download).
- **By hand, not possible in a browser:** the desktop app: panels and schematic windows in their own OS
  windows, Ctrl/Cmd+C, X, V, recent files and previews.

## Web test hook
The user agreed to report control positions. `apps/ferroschem-web/src/bridge.rs` now adds `control_rects`
(id to x, y, width, height in CSS pixels) to `window.ferroschem.state()`. **Uncommitted, for the user's review.**
About a third of the controls register no position (palette rows, inspector buttons, some waveform buttons).
