# Overnight QA, 2026-12-19/20: desktop test issues and a SKY130 design flow

Done on branch `fix/desktop-test-issues`, merged to `main` on 2026-12-20 and deleted. GitHub
issues were left open, and none were filed.

## Issues fixed (one commit each, all checks green)

| Issue | Commit | What changed |
|---|---|---|
| #22 macOS abort when a file dialog opens | 432ee5c | Native dialogs are asynchronous sheets, with no nested run loop |
| #9 #10 #13 ngspice folders, PDK root, ngspice per run | 422b720 | Folders found next to ngspice; PDK root read from the login shell or home; ngspice resolved at each run |
| #14 PDK corner symbols opened as directives | 03ab70a | Only netlist_commands texts that carry `value` open the directive editor |
| #17 pin currents of PDK subcircuit transistors | a7333ca | `i(M1:D)` maps to the saved `@m.xm1.msky130...[id]` vector |
| #11 New Workspace dialog | fee5c43 | Optional subfolder, inline errors, Enter works; accessibility tools can fill and focus text fields |
| #21 Probe after a simulation | 33d1ea0 | Preference, on by default; only from Select, on the tab that ran |
| #19 corner colour label, cursor strip | 7af98d9 | "Color by: Signal / Corner"; the strip stops at three traces ("+N more in Cursors") |
| #12 hide parameter labels | 7056f46 | View > Parameter Labels; right-click > Hide Texts writes xschem's `hide_texts=true` |
| #8 Dock icon too large | e4d5c6f | macOS icons drawn on the 824/1024 grid (`icon-macos-256.png`, `.icns`) |

## Fixed in FerroWave (shipped as `v0.4.1`)

`ferro-eda/ferrowave`, committed to its `main` and tagged `v0.4.1` on 2026-12-20; FerroSchem's
five `ferrowave*` pins point at that tag:

- #20: the Cursors tab lists every overlaid corner (it read the active plot only).
- #19: `1/ΔX` is shown only over a time axis (the tab showed a unitless value on DC sweeps).
- #18: the legend wraps onto more rows, and long names are shortened in the middle with the full
  name on hover; a unit test covers it.

All FerroWave checks pass (fmt, clippy `-D warnings`, tests, layers, ui-components, headers,
brand-check). Before the tag, a desktop binary built against the local checkout (command-line
`--config patch`, nothing committed) was used for the live checks.

## Not done

- #15 compact display of large helper symbols (corner.sym): a real compact view needs instance
  hit boxes, selection and snap outlines to follow the view (about eight places use
  `symbol_body_bounds` directly: overlay, snap, probe, placement). Drawing a small chip inside the
  old body box would leave the space unusable, so it was left for a design pass.
- #16 PDK guides to use ciel: nothing in this repository mentions volare (`plan/setup-guides`
  does not exist here); the change belongs in the docs site.
- #2 #5 #6: roadmap and docs items, as proposed.

## SKY130 design flow (CLI and engine, then the desktop app)

Workspace: `~/ferroschem-qa-2026-12-19/sky130-flow` (`ferroschem-cli new --pdk sky130A`).

1. `tb_nfet.sch`: nfet_01v8 W=1 L=0.15, Id–Vgs sweep at Vds 1.8 V across tt/ff/ss.
   Id at Vgs=Vds=1.8 V: tt 501 µA, ff 577 µA, ss 425 µA.
2. `inv.sch`: inverter sized as `sky130_fd_sc_hd__inv_1` (nfet 0.65/0.15, pfet_hvt 1/0.15);
   `inv.sym` made from it.
3. `ring5.sch`: five `inv.sym` in a ring, its own `ring5.sym`; `tb_ring.sch` on top
   (three-level hierarchy). ERC clean; netlist pin order follows the symbols. Transient 5 ns
   oscillates at every corner, ff fastest and ss slowest (`tb_ring_out.png`).
4. DRC of `inv_1`: Magic 5 violations, all tap and latch-up rules that a lone standard cell
   breaks by design (nwell.4, LU.2, LU.3); KLayout clean (256 rules).
5. LVS `inv.sch` against `inv_1`: Netgen "Circuits match uniquely"; with the nfet width changed it
   reports `w: layout 0.65, schematic 0.7`. KLayout: match, and mismatch for the changed width.

### Bugs found by the flow, fixed

- 6c6f364 Corners without a model section ran the same netlist: `--corner ff` (or a corner added by
  name in the panel) simulated tt under the name ff. Such a set is now refused with the fix in
  the message (`--corner ff::ff`).
- 3afd7d4 `exec --new` inside a workspace ignored its libraries, so a workspace cell could be
  placed but not wired ("symbol not loaded").
- fe3e09f KLayout LVS stopped when the schematic cell and the layout cell had different names
  (`inv` against `sky130_fd_sc_hd__inv_1`); Netgen already paired them.

### Seen, not FerroSchem

- The PDK's `sky130A.magicrc` sources `/foss/tools/osic-multitool/iic-magic-bindkeys`, which does
  not exist here; Magic warns and carries on.

## Desktop checks with lagent

Desktop binary built against the local FerroWave fixes, opened on `tb_nfet.sch` in the workspace
(control channel used to add the `.dc` directive). Five runs; evidence under
`~/.local/share/lagent/runs/20261220-00*` and `~/ferroschem-qa-2026-12-19/lagent-run*.out`.

- Corner sweep from the GUI works: Simulate > Setup & Log > Preset tt/ff/ss > Run Corners ran
  "Corner 1/3 (tt)" to "3/3 (ss)" and ended "Completed 3 corners in 9647 ms"; the Waveforms panel
  overlays tt, ff and ss.
- #19 seen live: the toolbar shows "Color by: Signal | Corner", Signal selected.
- #18 seen live: nine traces across three corners (long `v(m.xm1.msky130_fd_pr__nfet_01v8#dbody)`
  names) wrap onto four legend rows, none clipped.
- #21 (Probe after the run) and #20 (Cursors tab) not confirmed live: the canvas status line was
  covered by floating panels and the agent ran out of steps or returned an empty reply. Both are
  covered by tests (`sim_waveform_ui`, and the FerroWave unit test for the legend; #20 shares the
  readout used by the cursor strip).

### Needs a check by hand

- After the GUI corner run the canvas zoom read 1%, with the schematic shrunk to a point, and
  pressing Fit through the accessibility tree did not restore it. Not reproduced headlessly (a
  scripted corner run keeps its zoom), and the engine's render of the same session frames the
  schematic normally. The agent had clicked the canvas about ten times by coordinates, including
  a double-click, and Fit also ignored its press before any run. Found and fixed on 2026-12-20
  (`feat/compact-helper-symbols`): Fit used the narrow strip a docked card left free, and fixed
  margins ate it. See `plan/STATUS.md`.

### Tooling notes (lagent, not FerroSchem)

- Background clicks do not focus egui text fields; on macOS the accessibility adapter drops value
  writes (an empty stub in accesskit_macos 0.18.1), so text entry cannot be driven.
- The accessibility capture is cut short, so the canvas status line and panels low in the tree
  are often missing.
- An empty model reply ends the run with an empty report (run 3); it should retry.
- The agent spends steps on zoom and pan when a task does not forbid it.
