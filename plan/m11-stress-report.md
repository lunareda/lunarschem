# M11 stress test report

Date: 2026-12-13. Branch: `feat/m11-layout-verification`. Plan: [step 5](./m11-layout-verification-plan.md).

**Result.** The whole stress test was run a second time, on Linux, and the three checks skipped on the Mac
were run there too. No P0 or P1 is open. The Linux run found three more faults, all fixed in the same commit
(S21 to S23 below): an included cell's pins could come out in another order depending on the folder the
command was started from, a start-up file that sources itself crashed the command line, and an extraction
with a testbench stopped at a fixed 30 second simulation limit. IHP transistor simulation, GF180 DRC with
KLayout and GF180 LVS of the bandgap now work and agree with the tools run by hand. Apart from those three
faults, where Mac and Linux differ the cause is a newer PDK, a slower machine or a detail of the test.

Severity: **P0** is a crash, lost data, or a wrong circuit or result without an error. **P1** stops real
work. **P2** is a nuisance. The open points are at the end.

## What was run

| Check | Mac | Linux |
|---|---|---|
| Netlist against xschem, downloaded designs (173 schematics, 8 repositories) | 152 the same, 21 explained | 144 the same, 29 explained |
| Netlist against xschem, xschem library and three PDKs (456 schematics) | 421 the same, 35 listed | 404 the same, 52 listed |
| Saved in both formats, read back, netlisted, and read by xschem (629 schematics) | 610 without a difference, 19 explained | 608 without a difference, 21 explained |
| Simulation through FerroSchem against plain ngspice, Sky130 | 19 testbenches: 12 equal to 2e-16 of the range | 51 testbenches: 9 equal (worst 0); 1 above the 512 MB limit; 24 fail in both; 17 have no analysis of their own |
| The same for GF180 (10 testbenches, with changes, see Not verified) | all equal, at worst 4e-6 of the range | all equal, worst 0 |
| The same for IHP (8 testbenches) | not run | 7 equal (worst 0); 1 has no result in plain ngspice to compare |
| Layout cells, boxes and shape counts against KLayout | 882 GDS files, all the same | 1,190 GDS files, all the same |
| LVS with Magic and Netgen on real blocks (4 IHP, 8 Sky130) | 11 match, `row15x` does not (the design) | Sky130 the same; the 4 IHP blocks match in their devices but show property errors (open point 7) |
| LVS planted faults | 4 found, 1 reported as not complete | 4 found, 1 refused with an error |
| GF180 bandgap LVS with the PDK's KLayout deck, run by hand on our netlist | not run | match; a planted fault is a mismatch |
| DRC, one cell of each PDK, good and broken, both tools | every broken cell found; GF180 with KLayout does not finish | every broken cell found; GF180 with KLayout finishes in 48 s |
| Extraction and simulation after layout | same as by hand (22.48 ns before layout, 30.16 ns after) | same as by hand (14.69 ns before, 18.25 ns after, at a larger bias current); IHP comparator extract identical |
| Damaged files: cut, flipped bytes, huge numbers, deep nesting | 61,548 runs on 123 files, no crash, no hang, no run above 2.5 GB | 75,376 runs on 19,056 damaged copies of 123 files: no crash, no hang, longest run 5.8 s, none above the 4 GB memory cap |
| Reference loops, 400 levels, 10^30 instances, endless scripts and files | 12 designs: an error, a warning or a bounded result | 12 designs: one crash (S22, fixed), then an error, a warning or a bounded result |
| Magic, KLayout and Netgen killed; timed out; layouts cut short | 4 kills, 2 timeouts, 9 bad layouts | 9 kills, 4 timeouts, 9 bad layouts (25 runs): never clean or a match |

The harnesses were checked with a program that kills itself, and they report that as a crash.

### Why the Linux numbers differ

- **Netlists, designs.** 26 of the 29 are cells that xschem cannot find because the paths come from the
  designs' own start-up files, which were not run (19 PLL testbenches, 5 with absolute paths of their
  author's machine, 2 others). 2 are unnamed bus nets spelled `net4_14` against `net4[14]`, and 1 is the
  PLL's `CHRG_PUMP_TB`. The Mac's 6 `@schname` differences did not appear.
- **Netlists, library and PDKs.** The Mac's causes, plus examples imported from other schematic formats:
  when an instance of a label symbol has no `lab=`, we use the symbol's default name (`GND`, `+3.3V`) and
  xschem leaves the net unnamed (open point 8), and seven imports name their files relative to the folder
  above, where xschem writes nothing.
- **Round trip.** The same causes as on the Mac. One more is a harness detail: the test passed the sheet's
  folder as a library, which is searched in its subfolders.
- **Simulation.** More Sky130 testbenches were tried. The 24 that fail in both need values or analyses
  that their author's runner supplies (`{vsup}` in `.ic`, for one), or files on their author's machine. The
  17 without an analysis write no result in plain ngspice. Two needed more than the default 30 seconds on
  this machine; `tb_thermo15` is equal with `--timeout`, and `tb_array255x` reaches the 512 MB limit
  (point 3).
- **LVS, IHP.** The IHP PDK here is newer (open point 7).
- **DRC, GF180.** The newer KLayout deck needs KLayout 0.30, which was built here. The release layout of
  the bandgap has no fill, so it fails the density rule `DCF.1a`; Magic reports 147 slot and top metal
  rules on it. The broken copy adds `M1.1` in both tools.
- **Extraction.** The testbench here uses a bias of 100 uA, so the periods differ from the Mac's.

## Findings, all fixed

| ID | Severity | Finding | Cause and fix |
|---|---|---|---|
| S1 | P0 | Separate nets shorted (`tb_row15x`, `csdac255`) | xschem writes the old net name into `lab=` on a wire and never reads it. We read it as a label. It is now a note in files saved by xschem |
| S2 | P0 | One unnamed net became 15 on `R[14:0]` | The width came from the largest pin. xschem takes the smallest |
| S3 | P0 | Pins of an included cell in the wrong order | The port order now comes from the included file |
| S4 | P0 | Pins in the wrong order with `sim_pinnumber` (IHP ESD clamps) | The attribute was ignored |
| S5 | P0 | Pins named `p1`, `p2` in the port list (Sky130 `mips_cpu`) | Of a repeated key the last value won. xschem takes the first |
| S6 | P0 | Two instances with their own `schematic=` shared one cell | Each now gets its own cell (fixed in step 4) |
| S7 | P0 | A sheet placed as a symbol had no pins | Its ports are its pins, in the order of the symbol beside it |
| S8 | P0 | Inductor couplings (`K1 L1 L2 0.9`) were left out | Parts without pins were skipped |
| S9 | P0 | Made-up ports on cells without pins; `only_toplevel` sources inside cells; lost lines of formats that go over several lines; lost `@...` text in code blocks and values | Netlister rules brought in line with xschem |
| S10 | P0 | A saved native file could not be opened again | The reader refused a polygon of one point that the writer had written |
| S11 | P0 | xschem reported every part missing after we saved a file of its first version | Such files leave `.sym` off, and the version we write does not. Names are completed |
| S12 | P1 | No schematic below a folder could be opened | Its start-up file holds `file mkdir`. That now does nothing, and a start-up file that was only found gives a warning |
| S13 | P1 | Files with typed notes could not be opened; computed labels and symbol names failed; `bat(0v)` stopped the netlist | Read as xschem reads them |
| S14 | P1 | A missing sheet or symbol was not reported on the command line | Warnings go to stderr |
| S15 | P1 | An 82 MB result, and one with 5,532 signals, were refused | The limits are 512 MB and 65,536 signals. `--no-currents` saves space |
| S16 | P0 | A model name was lost (`adc_bridge`, `dac_bridge`) | xschem allows `key= value` in a template. We read an empty value |
| S17 | P0 | The cell of a symbol without pins had ports that no instance connects | The ports came from the sheet. Such a cell now has none |
| S18 | P0 | Every element of a vector instance got the whole list of values (`C = ?1 1p,2p`) | `?N` was not understood. Each element now gets its own value |
| S19 | P0 | IHP standard cells were called but never defined, without a warning | Their type is computed by a Tcl procedure and their sheets are in `sch/` beside `sym/`. Both now work on the command line, and a missing sheet is reported |
| S20 | P1 | Formulas for the simulator lost their braces; the names of extra pins were written as values (IHP, Xyce examples) | `ev` and `ev7` return what xschem returns, and `extra` on a symbol is only a list of pins |
| S21 | P0 | The pins of an included cell came out in another order when the command was started in another folder (`tb_symbol_include`) | The included file was read relative to the working folder. It is now found as xschem finds it: in the library folders, then beside the sheet |
| S22 | P0 | A start-up file that sources itself crashed the command line with a stack overflow | Scripts nested by `source` or `eval` now stop at the nesting limit with an error. A start-up file found beside the sheet gives a warning and is not used |
| S23 | P1 | An extraction with a testbench stopped at 30 seconds, whatever `--timeout` said | `--timeout` now limits each simulation run too, up to the simulator's own limit of 300 seconds |

Commits: `e3f78f0` (S6), `0e257b7` (S1 to S5, S7 to S9, S13, S14), `683dde2` (S10 to S12), the
commit that adds this report (S15 to S20), and the commit that adds the Linux run (S21 to S23).

## Differences from xschem that remain

Downloaded designs (21): xschem cannot find a cell that FerroSchem finds by its name (14); xschem
leaves `@schname\.raw` as typed and we fill it in (6); the PLL's `CHRG_PUMP_TB` uses an IHP variable
in a Sky130 set-up (1).

Round trip (19): ten testbenches look for their cell in their own folder, and the test had moved them;
seven depend on the folder for the same reason; one prints its own path; one is point 1 below, now
decided.

Library and PDK examples (35), by cause:
- Same circuit, written differently: xschem writes the numbers into a cell with its own `schematic=`
  name, and we pass them as parameters; unused cells are left out; unnamed nets are numbered in another
  order; a file path is another spelling of the same file.
- A vector instance on a no-connect marker (the Sky130 adders): xschem ties the outputs together, we
  keep them apart on purpose.
- Two labels on one net: both tools report it, and the nets are joined differently.
- Not supported, with a warning: bus widths that are computed (`IN[expr(@width - 1):0]`, `A[max:0]`),
  `$netlist_dir`, and Tcl procedures or variables that a design defines for itself.
- Not supported, **without a warning**: symbols made by a generator script with `@lab` or `@value` as
  its argument (`test_generators`), and `bus_replacement_char`, which is read but not applied.
- Three Sky130 import examples hold formulas that xschem leaves as text (`@nf`) and we calculate.
- The IHP pad gallery is open point 1.

## Open points

1. ~~Two symbols with one name.~~ Decided on 2026-12-13: FerroSchem now looks in the library folders
   first and then beside the sheet, as xschem does, on the command line and in the desktop app
   ([ADR 0021](./adr/0021-xschem-file-lookup-order.md)). The desktop saves each child sheet to the file it
   was loaded from, so the new order cannot send a save to another file.
2. ~~Files with the header `3.4.8RC file_version=1.2`.~~ Decided on 2026-12-13: their wire labels stay as
   written. The code already did this; a test now covers it.
3. A result above 512 MB is refused with a message (`tb_array255x`, which saves every signal).
4. Notes typed into a schematic file are skipped on reading, so saving the file drops them, as in xschem.
5. On the web the sheets in a PDK's `sch/` folder are not searched yet. The command line (S19) and the
   desktop share one search and both do.
6. `crates/netlist/src/spice_format.rs` (about 2,400 lines) is far over the size limit and should be split.
7. ~~IHP LVS on the newer PDK.~~ Fixed on 2026-12-13. The symbols of PDK `e73adb4` add `mm_ok` to the
   simulation form of each device, and Netgen's IHP set-up did not leave it out. Ours now does. The symbols'
   LVS form was tried and is no way out: it is made for KLayout, and `r2r_dac` then mismatches. With the
   newer set-up and the one installed on the Mac, the four IHP blocks match, and a wrong length and a wrong
   net planted in each of the four are all found.
8. An instance of a label symbol without `lab=` takes the symbol's default name with us; xschem leaves the
   net unnamed. Seen only in imports from another schematic format.
9. (P2) `sim` on the command line warns that native Verilog-A models need the desktop or the local bridge,
   but runs them anyway.
10. (P2) A vector instance of 10^30 elements is written as one instance with its bracketed name, without a
    warning.

## Not verified

- GF180 LVS of the bandgap through Magic and Netgen: Magic does not extract its n-well resistor, so it
  cannot match (108 against 109 devices, on both machines). Since 2026-12-13 `lvs --tool klayout` runs the
  PDK's KLayout deck: the bandgap matches (113 devices), and a wrong resistor length, a wrong net and a
  missing transistor are mismatches. The same way matches 5 IHP cells and 5 Sky130 cells. `row15x`
  differs as with Netgen. `csdac255` matches only with Netgen: the Sky130 deck has another name for its MIM
  capacitor and compares `row15x` on its own.
- The IHP testbenches include a `.save` file that their PDK does not ship; that line was removed in the
  copies.
- OASIS and compressed GDS files.
- DRC, LVS and extraction ran on chosen blocks, not on every downloaded layout.
- The GF180 testbenches only start a Python script of their author, which was not run. Copies of the
  circuits were simulated instead, with the local PDK folder and an operating point and transient of our
  own. FerroSchem refuses the originals, because it does not allow `shell` in a simulation.
- Scripts, makefiles and start-up files of the downloaded designs were not run in the original tools.

## Linux machine

4 cores, 15 GB. xschem 3.4.8RC (`6742dd7`), Magic 8.3.709, Netgen 1.5.334, KLayout 0.30.14 (with Ruby
3.2.3; 0.28.16 for the older GF180 deck), ngspice 44.2, OpenVAF-Reloaded. PDKs: open_pdks `354ca96`
(Sky130A, GF180mcuD), IHP `e73adb4`, GF180 KLayout decks `f36c789` (DRC and LVS) and `84d7b62`. The designs
are at the commits listed below, as on the Mac.

## Changed tests

- `rejects_malformed_or_unsupported_native_documents` asked for the refusal behind S10. It now checks
  that such a drawing survives saving and opening.
- Three fixtures of the web app got the header that our own writer uses, because of S1.

## Designs

`2AMLogic/sky130-ldo` d54f0ea6, `2AMLogic/sky130-pll` b4a753e, `algofoogle/ttihp26b-analog-junk` 8f442d6,
`algofoogle/ttsky26c-analog-stuff` 7c57a0f, `habemus-papadum/lelo_bandgap_layout_competition` a2cee40,
`iic-jku/ihp-sg13g2-ams-chip-template` 789d094, `jonahsaunders/gf180mcu_jonah_saunders_ip__bandgap` 1ca83aa,
`rajinthanr/pll-2.4ghz-sky130` 84222e4. None of their files is in this repository.
