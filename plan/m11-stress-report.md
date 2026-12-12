# M11 stress test report

Date: 2026-12-13. Branch: `feat/m11-layout-verification`. Plan: [step 5](./m11-layout-verification-plan.md).

Severity: **P0** is a crash, lost data, or a wrong circuit or result without an error. **P1** stops real
work. **P2** is a nuisance. No P0 or P1 from this list is open. The open points are at the end.

## What was run

| Check | Amount | Result |
|---|---|---|
| Netlist against xschem, downloaded designs | 173 schematics, 8 repositories | 152 the same, 21 explained below |
| Netlist against xschem, xschem library and three PDKs | 456 schematics | 421 the same, 35 listed below |
| Saved in both formats, read back, netlisted, and read by xschem | 629 schematics | 610 without a difference, 19 explained below |
| Simulation through FerroSchem against plain ngspice | 19 Sky130 testbenches | 12 run in both: equal to 2e-16 of the signal range. For the 5 where xschem leaves a cell out, plain ngspice ran our netlist. 6 name files on their authors' machines and fail in both. 1 exceeds our size limit |
| The same for GF180 | 10 testbenches, with changes (see Not verified) | all run; equal, at worst 4e-6 of the range on one inner node |
| Layout cells, boxes and shape counts against KLayout | 882 different GDS files | all the same |
| LVS on real blocks, run again after the netlist fixes | 4 IHP, 8 Sky130 | 11 match. `row15x` does not, which is in the design itself. Five planted faults: four found as mismatches, one reported as not complete |
| DRC, run again | one cell of each PDK, good and broken, both tools | every broken cell is found; GF180 with KLayout does not finish |
| Extraction and simulation after layout | IHP comparator, Sky130 ring oscillator | same parts and same period as by hand (22.48 ns before layout, 30.16 ns after) |
| Damaged files: cut, flipped bytes, huge numbers, deep nesting | 61,548 command runs on 123 files | no crash, no hang, no run above 2.5 GB |
| Reference loops, 400 levels, 10^30 instances, endless scripts and files | 12 designs | an error, a warning or a bounded result |
| Magic, KLayout and Netgen killed; Magic and KLayout timed out; layouts cut short | 4 kills, 2 timeouts, 9 bad layouts | never reported as clean or as a match |

The harness was checked with a program that kills itself, and it reports that as a crash.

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

Commits: `e3f78f0` (S6), `0e257b7` (S1 to S5, S7 to S9, S13, S14), `683dde2` (S10 to S12), and the
commit that adds this report (S15 to S20).

## Differences from xschem that remain

Downloaded designs (21): xschem cannot find a cell that FerroSchem finds by its name (14); xschem
leaves `@schname\.raw` as typed and we fill it in (6); the PLL's `CHRG_PUMP_TB` uses an IHP variable
in a Sky130 set-up (1).

Round trip (19): ten testbenches look for their cell in their own folder, and the test had moved them;
seven depend on the folder for the same reason; one prints its own path; one is point 1 below.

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

1. **Two symbols with one name.** FerroSchem takes the one beside the sheet, xschem the one in the
   library path. The IHP pad gallery shows it. The desktop app has the same order, in code of the UI
   branch, so it needs one decision for both.
2. Files with the header `3.4.8RC file_version=1.2` can come from xschem or from us. Their wire labels
   count as labels. 17 of the downloaded files are of this kind.
3. A result above 512 MB is refused with a message (`tb_array255x`, which saves every signal).
4. Notes typed into a schematic file are skipped on reading, so saving the file drops them, as in xschem.
5. On the desktop and the web the sheets in a PDK's `sch/` folder are not searched yet (S19 covers the
   command line).
6. `crates/netlist/src/spice_format.rs` (about 2,400 lines) is far over the size limit and should be split.

## Not verified

- IHP transistor simulation: the PDK's compiled models here are for Linux, and no OpenVAF is installed.
- GF180 DRC with KLayout: the deck needs a newer Ruby. GF180 LVS: the bandgap cannot match through Magic
  and Netgen. KLayout LVS is not connected.
- OASIS and compressed GDS files.
- DRC, LVS and extraction ran on chosen blocks, not on every downloaded layout.
- The GF180 testbenches only start a Python script of their author, which was not run. Copies of the
  circuits were simulated instead, with the local PDK folder and an operating point and transient of our
  own. FerroSchem refuses the originals, because it does not allow `shell` in a simulation.
- Scripts, makefiles and start-up files of the downloaded designs were not run in the original tools.

## Changed tests

- `rejects_malformed_or_unsupported_native_documents` asked for the refusal behind S10. It now checks
  that such a drawing survives saving and opening.
- Three fixtures of the web app got the header that our own writer uses, because of S1.

## Designs

`2AMLogic/sky130-ldo` d54f0ea6, `2AMLogic/sky130-pll` b4a753e, `algofoogle/ttihp26b-analog-junk` 8f442d6,
`algofoogle/ttsky26c-analog-stuff` 7c57a0f, `habemus-papadum/lelo_bandgap_layout_competition` a2cee40,
`iic-jku/ihp-sg13g2-ams-chip-template` 789d094, `jonahsaunders/gf180mcu_jonah_saunders_ip__bandgap` 1ca83aa,
`rajinthanr/pll-2.4ghz-sky130` 84222e4. None of their files is in this repository.
