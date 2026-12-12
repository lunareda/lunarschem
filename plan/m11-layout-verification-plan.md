# M11 plan: layout files, DRC, LVS and parasitic extraction

Status: **steps 1 to 5 done (2026-12-13).** Results of step 5: [stress report](./m11-stress-report.md).
Branch: `feat/m11-layout-verification`, created from `refactor/ui-components` at `2891085`.
Scope (user, 2026-12-13): steps 1 to 4, then step 5, an end-to-end stress test with the locally installed
tools, the PDKs and open-source designs. Decisions: [ADR 0010](./adr/0010-scripting-pdk-parity-and-signoff-roadmap.md)
section 3 and [ADR 0020](./adr/0020-layout-view-and-verify-crates.md).

## Working next to the UI branch
Another agent works on `refactor/ui-components`.
- Do not edit `crates/ui-egui`, `apps/ferroschem-desktop`, `apps/ferroschem-web` or `plan/ui-components-plan.md`.
- Shared files (`crates/engine/src/lib.rs`, `registry.rs`, `Cargo.toml`, `xtask/src/main.rs`,
  `plan/STATUS.md`) get small additions only. New commands go in files of their own.
- Progress is recorded here; `STATUS.md` holds only a pointer.
- M11 uses ADR numbers from 0020 and Rust handbook chapters from 80.
- Merge `refactor/ui-components` into this branch after each step. M11 reaches `main` after that branch.
- One commit per step, pushed to `origin/feat/m11-layout-verification`; no pull request (user, 2026-12-13).
- Leave the content of `crates/waveform` alone where possible: phase 8 of the UI plan changes it.

## Steps
Each step is worked in Teaching Phases: concept, one small tested slice, walkthrough and check-in.

### Step 1: `crates/layout-view` (L0)
1. GDSII record reader, then the library, cell, shape and reference model.
2. Flattened, bounded display list with layers, and layer names and colours from `.lyp` files.
3. Magic `.mag` reader.
4. KLayout `.lyrdb` reader.
5. `layout.inspect` and `layout.render` commands and their CLI forms.

Proof: cell names, bounding boxes and shape counts equal KLayout's for the GDS files in the three PDKs.

**Done (2026-12-13).** All 430 PDK files and all 774 different files of the downloaded designs give the same
cells, boxes and flat shape counts as KLayout 0.30.14. `layout.load`, `layout.inspect`, `layout.render` and
`layout.close` in the engine, `ferroschem-cli layout inspect|render`. Handbook: `01-eda-and-xschem/06`,
`02-rust-for-ferroschem/70`. Left for later: gzip-compressed GDSII, OASIS, text in PNG pictures.

### Step 2: DRC
`verify.drc.klayout` and `verify.drc.magic`, with one violation model for both tools.

Proof: the rule names and counts equal those of the tool run by hand, on a clean cell and a deliberately broken one.

**Done (2026-12-13).** Both commands and `ferroschem-cli drc`. Both tools find a wire that is too thin, planted
in an inverter of Sky130 and IHP and in a finished tile of each; Magic also for GF180MCU. The rule deck of
GF180MCU needs a newer Ruby than the installed KLayout has, which is reported as a run that did not finish.
Found on the way: Magic's `gds flatten true`, which the PDK's own script uses, empties a top cell with few
shapes, and the result reads as clean. It is now used only for cells well above that limit.

### Step 3: LVS
`verify.lvs.run`: our LVS netlist, the layout netlist (Magic, or the KLayout deck), Netgen, then a parsed
report whose mismatches name the schematic nets and instances.

Proof: a matching design passes. The same design with a swapped pin, a changed width or a removed device
fails and names the right net or instance. A run that did not finish never reads as a match.

**Done (2026-12-13).** `verify.lvs.run` and `ferroschem-cli lvs`, with Magic and Netgen; cells from the PDK's
libraries are added by themselves. Four blocks of an IHP tile and seven of a Sky130 tile match as in their
designers' own runs, up to 288 devices in the top cell. A changed width, a removed device, a wrong type and a
renamed pin in the real comparator are each found, the first and the third by the schematic instance `M8`.
Found and fixed on the way, all in the netlister or the symbol lookup:
- `lvs_ignore=open` (and `spice_ignore=open`, also on wires) was not understood, so parts meant to be left out
  stayed in the netlist.
- `lab_wire.sym` was neither built in nor found in an xschem that is not in `/usr/share`.
- The LVS form of the IHP and GF180 symbols is made for KLayout, not for Netgen.

Limits: the GF180MCU extraction of Magic names the bandgap's bipolar transistors after another size and does
not find its n-well resistor, so that design cannot match through this route. Its designer used KLayout's LVS,
which is not connected yet.

### Step 4: Parasitic extraction
`verify.pex.extract` (C, then R and C), and a simulation of the same testbench before and after layout,
with both results in one overlay through the existing multi-dataset support.

Done (2026-12-13). A Sky130 ring oscillator of a downloaded chip design runs at a period of 22.48 ns before
and 30.16 ns after layout; the same extraction and simulation by hand gives the same numbers. Pins are joined
by name. The simulation showed three older faults, now fixed:
- `schematic=` on an instance did not make a cell of its own, so an instance meant to use the extracted
  netlist silently used the schematic one.
- `netlist tb.sch` from its own folder did not find the neighbouring symbols.
- With several PDKs installed, an empty ngspice start-up file of one hid the file of the PDK in use.

Limit on this machine: the IHP PDK ships its compiled models for Linux, so IHP circuits with transistors
cannot be simulated here. Extraction works.

### Step 5: Stress test (break, debug, fix, repeat)
Runs through `ferroschem-cli`, so it needs no UI. For every design:
1. Open each schematic, write it back and compare.
2. Netlist it with FerroSchem and with xschem, and compare.
3. Simulate the testbenches that come with it, from both netlists, and compare the results.
4. Read each layout and compare cells, boxes and shape counts with KLayout.
5. Run DRC, LVS and extraction, and compare with the same tool run by hand.
6. Damage the inputs: cut files short, flip bytes, build reference loops and very deep hierarchies,
   remove a device, kill or time out a tool.

Each finding gets an ID, a severity, the command that shows it, a root cause and a fix in
`plan/m11-stress-report.md`. A crash or a wrong "match" is P0. A design that fails in the original tools
too is recorded as such and not counted against FerroSchem. The loop ends when no P0 or P1 is open and a
full pass over every design finds nothing new at those levels. Regression tests follow the limits in `AGENTS.md`.

First candidates, from a GitHub search on 2026-12-13 (file counts only; none opened or run yet):

| Design | PDK | Schematics | Layouts (`.mag` / `.gds`) | Licence |
|---|---|---|---|---|
| `habemus-papadum/lelo_bandgap_layout_competition` | to check | 122 | 1542 / 286 | none stated |
| `2AMLogic/sky130-pll` | Sky130 | 60 | 0 / 356 | Apache-2.0 |
| `2AMLogic/sky130-ldo` | Sky130 | 23 | 0 / 548 | Apache-2.0 |
| `rajinthanr/pll-2.4ghz-sky130` | Sky130 | 18 | 0 / 1 | MIT |
| `algofoogle/ttsky26c-analog-stuff` | Sky130 | 14 | 17 / 3 | Apache-2.0 |
| `iic-jku/ihp-sg13g2-ams-chip-template` | IHP SG13G2 | 10 | 0 / 16 | to check |
| `algofoogle/ttihp26b-analog-junk` | IHP SG13G2 | 7 | 10 / 4 | Apache-2.0 |
| `jonahsaunders/gf180mcu_jonah_saunders_ip__bandgap` | GF180MCU | 15 | 0 / 3 | Apache-2.0 |

Downloaded designs stay in the gitignored `reference/real_circuits/`, whatever their licence, and are never
committed. They are untrusted: their scripts, makefiles and start-up files (`.magicrc`, `.spiceinit`) are
not run. Tools start with the PDK's own set-up file in an empty temporary folder.

## Local tools (checked 2026-12-13)
Magic 8.3.709, KLayout 0.30.14, Netgen 1.5.334; ngspice and xschem are installed. The PDK bundle lists
Magic 8.3.589 and KLayout 0.30.5, so a tool version difference is a possible cause of a mismatch.

| PDK | Magic | Netgen set-up | KLayout DRC | KLayout LVS |
|---|---|---|---|---|
| Sky130A | yes | yes | yes | yes |
| IHP SG13G2 | yes | yes | yes | yes |
| GF180MCU D | yes | yes | yes | yes |

All were run except the KLayout LVS decks. The GF180MCU DRC deck does not finish in KLayout.

## Not in this plan
The layout viewer, the DRC and LVS panels and click-to-probe in the UI. They follow once
`refactor/ui-components` is merged. Steps 2 and 3 already return the nets, instances and positions they need.

## Next slice
The user decides open points 1 and 2 of the [stress report](./m11-stress-report.md). Then the layout UI,
once `refactor/ui-components` is merged.
