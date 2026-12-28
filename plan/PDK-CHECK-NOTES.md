# PDK check notes (source for the testing page on the docs site)

Running record from 2026-12-27. Every result and finding goes here first, then to the page.
App under test: LunarSchem main with LunarLayout v0.5.1 (released pin).
Raw results: `target/pdk-checks/batches/<name>/` (results.json, direct.json, progress.log).
The question for release: does the app ever give a wrong answer?

## Counts per library (app results)

| PDK / library | Magic DRC | KLayout DRC | LVS | Extraction |
|---|---|---|---|---|
| GF180 fd_sc_mcu7t5v0 (916 checks) | 229 clean | 229 violations (chip density rules) | 220 match, 1 mismatch (endcap), 8 no devices | 220 netlist, 9 no devices |
| GF180 fd_sc_mcu9t5v0 (916) | same as 7t5v0 | same | same | same |
| GF180 as_sc_mcu7t3v3 (340) | 85 clean | 85 violations | 80 match, 5 no devices | 80 netlist, 5 no devices |
| GF180 fd_pr (69) | 1 clean, 20 violations, 3 empty | 21 violations | n/a | 21 netlist, 3 empty |
| GF180 ocd_io (338) | 104 clean, 3 violations | 6 clean, 101 violations | 11 match, 2 mismatch, 4 other | 74 netlist, 33 no devices |
| GF180 fd_io (2901) | 920 clean, 42 violations | 1 clean, 961 violations | 6 match, 7 mismatch, 2 no devices | 121 netlist, 840 no devices, 1 none written |
| GF180 fd_ip_sram (7159) | 2170 clean, 210 violations, 5 empty | 2385 violations | 4 mismatch | 947 netlist, 1433 no devices, 5 empty |
| GF180 ocd_ip_sram (7220) | 2108 clean, 257 violations | 2364 violations | 24 match, 102 mismatch | 952 netlist, 1413 no devices |
| SKY130 IO, four quarters | 907 clean, 1632 violations, 4 altered, 2 empty | 2173 clean, 370 violations | 67 match, 224 mismatch, 1 no devices | 1648 netlist, 891 no devices, 4 altered, 2 empty |
| IHP sg13g2_stdcell (336) | 84 clean | 84 clean | 80 match, 4 no devices | 80 netlist, 4 no devices |
| IHP sg13g2_stdcell_hv (336) | 84 violations | 83 clean, 1 violations | 79 match, 5 no devices | 79 netlist, 5 no devices |
| IHP sg13g2_ez130_8t (875, shapes on layer 235/4 skipped) | 4 clean, 216 violations | 1 clean, 219 violations | 215 mismatch | 214 netlist, 6 no devices |
| IHP sg13g2_pr (168) | 42 clean, 13 violations, 1 empty | 48 clean, 7 violations, 1 KLayout error | n/a | 26 netlist, 28 no devices, 1 empty, 1 none written |
| IHP sg13g2_io (186) | 36 clean, 11 violations | 47 clean | 44 mismatch, 1 no devices | 37 netlist, 10 no devices |

SKY130 IO quarter 1 ran before the last LVS fix: rerun. SKY130 sc_hd, sc_hvl, ml_xx_hd, fd_pr,
sram_macros ran before later fixes: rerun. IHP SRAM macros: not run.

## App against the tools run directly (samples; same verdict / compared)

| PDK | Libraries | Magic DRC | KLayout DRC | LVS | Extraction |
|---|---|---|---|---|---|
| GF180 | standard cells | 60/60 | 60/60 | 60/60 | 60/60 |
| GF180 | fd_pr | 20/20 | 17/17 | n/a | 12/20 |
| GF180 | IO | 40/40 | 40/40 | 1/2 | 40/40 |
| GF180 | memories | 40/40 | 40/40 | 1/1 | 40/40 |
| IHP | sc, sc_hv | 40/40 | 40/40 | 39/39 or 40/40 (check) | 40/40 |
| SKY130 | IO | 100/100 | 100/100 | 11/12 | 100/100 |
| SKY130 | sc (old run) | 40/40 | 40/40 | 40/40 | 40/40 |
| SKY130 | fd_pr (old run) | 40/40 | 40/40 | n/a | 32/40 |
| SKY130 | sram (old run) | 17/25 | 25/25 | 6/6 | 25/25 |

## Differences and findings

- Bipolar (GF180, 8) and RF (SKY130, 8) device cells: plain Magic treats the device cell as one
  part (`string device primitive`) and writes no netlist; the app lists it.
- Open wart: that netlist names the wrapper `.subckt` like the PDK model, which would clash in
  simulation. Only when the device cell is extracted by itself.
- SKY130 IO `top_hvclamp` LVS: app matches after a flattened retry and says so; the direct script
  compares cell by cell only.
- GF180 ocd_io fill/break cells (4): "Netgen's result is not understood" should read "no devices".
- GF180 `top_routing_cor`: no netlist from .mag or GDSII; believed wiring only (not confirmed).
- Empty cells: GF180 eFuse_0 (properties only), five SRAM CON_/nplus_ cells (one or a few shapes on
  marker layers 32/33). Genuine.
- KLayout on lone cells: chip-level density rules (M1.4 to M5.4, MT.3, PL.8, DF.*) cannot be met by one
  cell. Not checked: whether flagged cells have other violations as well.
- LVS mismatches are NOT investigated yet (GF180 ocd_ip_sram: 97 of 102 have equal device counts).
- Script faults found and fixed in direct.py (not committed): read another library's same-named
  sub-cells; missed netlists whose name starts with a digit.
- App faults fixed today (in v0.5.1): parts dropped from extraction (metal capacitors), false DRC
  violations on small cells, transistors lost from GDSII (112 of 138 on gpio_odrvrv2), LVS with
  GDSII (flattened retry), PDK flatten list emptying a cell, concurrent-run file locking.
- Stopped app left its check tool running: fixed, not committed, not in v0.5.1.

- App fault found by the direct comparison (IHP `lvsres`): a drawn metal resistor was counted as wire
  resistance, so the app said "no devices were found". Fixed in ferrolayout (checks/pex.rs), with a
  test; not committed, not in v0.5.1.
- IHP `sealring_complete` KLayout: deck needs a newer Ruby than the Mac's (`filter_map`); run in Docker.
- IHP ez130_8t: every LVS with a verdict is a mismatch, and the direct tools agree (19/19). Not investigated.

- SKY130 .mag against GDSII netlists, six standard cells differ in pins only (same devices and nets):
  from GDSII, `xor3_4` has no VGND/VPWR pins and `dfbbp_1` no RESET_B pin; `probe_p_8` and
  `probec_p_8` (hd and hvl) name the pins on the two sides of a metal resistor differently. Plain Magic
  gives the same pin lists from the same GDSII (checked on xor3_4 and dfbbp_1). Corrected later: the
  labels ARE there; Magic just does not make all of them pins (see the next entry).
- IHP standard cell libraries have no .mag views, so there is nothing to compare for check 2.

- From GDSII, Magic leaves some labelled nets without a pin (IHP ez130 XNOR2X1 gets A and VDD only;
  SKY130 xor3_4 lacks VGND/VPWR, dfbbp_1 RESET_B). Same as plain Magic. User decided: LVS retries with
  every label as a pin when only pins differ, and says so (xor3_4 and dfbbp_1 now match; planted faults
  in them still caught); extraction only warns, naming the labelled nets that are not pins. Fixed in
  ferrolayout, tested, not committed, not in v0.5.1.
- Full PDK suite with all these fixes (patched build): 36 of 36 as expected.
- IHP LVS: ez130 215 mismatches: 210 differ only in pins (VNW/VPW have no label at all, plus the
  above), 4 DFFRQ4 cells have one net more in the layout, 1 has no devices. IO 44 mismatches: 7 have
  no devices, 37 not yet grouped (clamps: 11 devices against 3; diodes: net counts).
- App fault: cells without devices (fillers) were reported "mismatch" or "Netgen's result is not
  understood". Fixed in ferrolayout (checks/lvs.rs) to "no devices to compare"; all 8 IHP cases now
  read so. Not committed, not in v0.5.1.

- Both runs finished. Transistor count: every difference explained. GF180 ocd_io: the gap is the MOS
  capacitors, which the count script left out; with them the numbers agree. SKY130 IO, 8 sio cells: all
  contain `sio_pudrvr_reg_pu`, where 4 gates that the PDK SPICE lists as `nfet_05v0_nvt` l=2 come out
  as an `nfet_01v8_lvt` plus `nfet_05v0_nvt` series pair. Plain Magic does the same from the same
  GDSII: Magic with this PDK, not the app. The extracted netlist is wrong there; say so on the page.
- .mag against GDSII: 8 GF180 property flags, device lines identical in the two checked. Most IO cells
  cannot be compared (their .mag references GDSII-only cells; the app says "not complete").
- SKY130 IO: 4 sio nhvnative cells are "not complete" from GDSII ("Wire width snapped"), and
  `sio_clamp_Pcap_4x5` writes no netlist. The app reports both honestly.

### LVS mismatches by cause (in progress)

- Each mismatch recompared (flat Netgen) with split nets joined and with transistor bodies ignored
  (/tmp/ls_perf/why_net.py, 519 cells): 228 differ in pins only, 59 are explained by split nets or
  floating bodies (a cell without its own taps), 206 still differ.
- Nets on transistor terminals, Magic against a KLayout trace of the same GDSII
  (/tmp/ls_perf/kl/run.py), mismatched cells without resistors: 335 agree at once, 30 did not. 20 GF180
  SRAM cells: Magic joins grounds through the substrate (normal for Magic; a missing metal ground strap
  is then not seen). IHP and SKY130: 5 are pieces sharing one label, 1 the trace could not read.
  Cells with resistors (most IO cells) are not covered.
- OPEN, WRONG ANSWER: IHP sg13g2_GateDecode from GDSII: Magic shorts input `en` to the supply. A pMOS
  contact whose active is in one cell and `pSD` implant in the neighbour is read as an n-well tap. Plain
  Magic does the same; with every cell merged while reading it is right (18 nets, as KLayout). The app
  merges only cells without text. Also in the IOPadTriOut and IOPadInOut cells that hold it.
  Decided: detect and warn, full fix later (GitHub issue). Warning added (ferrolayout, not committed):
  GDSII is read a second time with all cells merged and texts below the top left out; extraction, and a
  mismatching LVS, say so when transistor nets differ. Sample of about 370 cells: no warning on
  standard cells, SKY130 IO or GF180 IO; GF180 SRAM one (lcol4_512: a real false short, see below). Doubles the time of a GDSII extraction.
  Switch added (on by default, user's decision): "Check GDSII connections" on the Extraction and LVS
  pages, `check_connections` on the commands, `--no-connection-check` in the CLI. Off in the extraction a
  simulation run does, which shows no notes. Checked in the desktop app; not in the browser. LunarSchem
  builds with it only after LunarLayout is tagged and the pin moved.
- IHP IO: the schematics list substrate taps (ptap1) that Magic does not extract, so those cells cannot
  match with Netgen. IHP's KLayout deck also differs on the three tried; its .spice netlist calls
  devices as empty subcircuits, which the app showed as MISMATCH with 0 devices: now "not complete"
  (ferrolayout, tested, not committed).
- LVS of the largest IO cell (top_sio_macro, mismatching) exceeded 15 minutes with the retries.

### Are the unmatched cells the app's doing? (all 206 done)

Each cell extracted by plain Magic four ways (as read, flattened, cells without text merged, both) and
compared with Netgen against the app's netlist and against the schematic (/tmp/ls_perf/isapp/).

- The app's circuit is one of plain Magic's in all 206 (133 without merging, 72 only with the app's
  merging). The earlier direct.py cross-check merges as the app does, so it could not see the next point.
- APP, 5 SKY130 IO cells (gpio_ovtv2_buf_localesd, sio_in_diff_localesd, sio_pudrvr_reg_leak,
  top_pwrdetv2, gpiov2_buf_localesd): merging makes Magic see the drawn `li1.short`/`met1.short` markers
  as resistors, which the schematic does not list. They have both ends on one net or one end open. Plain
  Magic without merging loses them and matches in 3 of the 5. Not changed.
  User's decision (2026-12-27): document these, fix later. To go on the results page.
- IHP, schematic lists ptap1 that Magic does not extract, nothing else differs: 27.
- GF180 SRAM and others, layout has more nets than schematic: 47; KLayout trace of the GDSII agrees
  (36 at once, 11 with substrate connected). Unstrapped leaf cells is the likely reason (seen in some).
- Transistor counts differ, GF180 9 and SKY130 11; layout counts agreed with KLayout earlier.
- SKY130, same devices, more nets: 26; trace agrees for 16, 10 have resistors and were not traced.
- NOT EXPLAINED, 80: SKY130 several device kinds 31 (20 of the wider set have a wpad block in the
  schematic Netgen did not open), resistor counts 18, other 5; GF180 sizes or connections 13; IHP taps
  plus other devices 9 and other 4.
- With the hierarchy kept, as the app's LVS compares: unmerged Magic is closer to the schematic only for
  the 3 that match (GDSII cells), merging is closer for 5. Unexplained with the last cell (top_sio): 81,
  of which 53 differ in connections or devices, 16 only in sizes, 12 only in pins.
- The IHP pads holding GateDecode also carry the false short (plain Magic has it too).

## Checks for wrong answers

1. Transistors in the app's GDSII netlist against KLayout's gate regions, every cell
   (/tmp/ls_perf/count/count.py): running. No difference in the cells finished so far.
2. The app's netlist from .mag against its netlist from GDSII, compared by Netgen: connections and
   all parts (/tmp/ls_perf/two/two.py): running. Parasitic capacitors left out. Cells whose .mag
   view references GDSII-only cells are reported by the app as not complete and cannot be compared.
3. Planted faults (target/pdk-checks/wrong-answer/plant.py, patched build): no fault missed. Magic DRC
   and KLayout DRC: a 0.05 um strip of first metal, 238 cells each. LVS: a transistor made wider, gate
   and drain swapped, or removed, 230 cells each (690 faults). Standard cells of SKY130 (hd, hvl),
   IHP (sc, sc_hv) and GF180 (7t5v0, as_sc). Simple faults only; other fault kinds are not tested.
4. LVS mismatches grouped by cause: in progress.
5. Netlisting and simulation (xschem comparison, 156 of 156 as recorded or better): last, after
   layout fixes; list the recorded exceptions and what the set leaves out.

To do: move the two check scripts into scripts/pdk-checks before their numbers go on the page.

## GF180 SRAM connection warning, settled (2026-12-27)

gf180mcu_ocd_ip_sram `lcol4_512_3v512x8m81` from GDSII: a REAL false short, the warning is right. Magic
puts six two-terminal source/drain nodes (between series transistors) on the ground net; reading with all
cells merged keeps them apart, and a KLayout trace of the flattened layout finds them apart
(/tmp/ls_perf/night/sram/). Plain Magic does the same, so it is not the app. Second confirmed case after
IHP GateDecode, the first in an SRAM. Other column cells and the full macros were not examined.

## Final reruns and cross-check (2026-12-27/28)

34,852 runs, every library, final build (LunarSchem main merged, LunarLayout 0.5.3 code). Per-PDK totals
are on the docs page. Changes against the earlier runs, all to the better:
- LVS of filler, corner, endcap, tap and fill/break cells: "mismatch" or "other" -> "no devices".
- LVS of several SKY130 IO cells: mismatch -> match (predriver, gpio and amux logic cells).
- IHP `lvsres` extraction: "no devices" -> netlist.
- SKY130 sram_macros DRC, 108 cells: "can't overlap those layers" -> clean. KLayout calls all 108 clean;
  plain Magic without `gds flatten true` reports the overlaps, with it none.
- SKY130 SRAM `bank` LVS: the run script's own limit stopped it once; alone it reports the mismatch
  (980 s with the connection check).
- IHP SRAM macros, first run: 30 cells. KLayout DRC clean on all; Magic DRC violations on 19, time limit
  on 11; LVS mismatch on 19, time limit on 11. Smallest cell (64x16_c2): direct tools give the same DRC
  and LVS verdicts. Extraction: app 15,702 devices, hierarchical direct run 15,542; the app's 7341 nmos
  and 5176 pmos equal the PDK CDL. LVS mismatch cause not found (property errors and lvsres models seen).
  **After the 0.1.0 release: find the cause of these 19 mismatches** (the user's decision, 2026-12-28; the docs list them
  as a known issue). Start from the smallest, then compare the other 18 with Magic and Netgen run directly, which was
  not done, and give the 11 at the time limit more time. The names of the 19 are not in these notes: add them, here
  and on the docs page.
- All 206 analysed mismatching cells still mismatch, so the 81 unexplained cells stand.
- App against direct tools, final app results against the direct runs: 1569 of 1594 (25 explained on the
  docs page).

## Issue draft, not posted

Held on the user's word (2026-12-27); to be posted on the public repository after launch.

**GDSII extraction can short or open nets when a device's layers are split across cells**

Magic builds its layers from one cell at a time. If the shapes of a contact or transistor are in
different cells, it can read them wrongly. Example: IHP SG13G2 `sg13g2_GateDecode`. A pMOS contact's
active is in one cell and its `pSD` implant in the neighbouring cell. Magic reads an n-well tap, which
shorts input `en` to the supply. Plain Magic does the same. Reading with all cells merged gives the right
connections.

Current behaviour: LunarLayout warns when a second, merged reading gives a different number of
transistor nets. The netlist itself is unchanged.

Full fix: produce the netlist from a reading that is right in this case, while keeping pin and net names
and without joining nets that only share a label. Retest all GDSII checks, including memory arrays and
large cells.
