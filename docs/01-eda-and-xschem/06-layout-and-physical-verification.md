# 06: Layout and Physical Verification

A schematic says *what* is connected. A **layout** says *where* every piece of metal, polysilicon and
diffusion goes on the chip. The factory makes only the layout, so it has to be checked against the
schematic and against the factory's rules.

## 1. What a layout file holds

- **Shapes on layers.** A transistor is not an object in the file; it appears where a polysilicon shape
  crosses a diffusion shape.
- **Cells and references.** A cell holds shapes and references to other cells. A memory draws one bit cell
  and refers to it a million times, as an *array*.
- **Database units.** Coordinates are whole numbers. The file says how long one unit is, usually 1 nm.

| Format | Written by | Layers | One file holds |
|---|---|---|---|
| GDSII (`.gds`) | every layout tool, and what the factory gets | numbers, `68/20` | all cells |
| Magic (`.mag`) | Magic | names, `metal1` | one cell; others are found by name |
| KLayout properties (`.lyp`) | PDKs | gives `68/20` the name `met1.drawing` and a colour | no shapes |

Magic measures in *lambda*, a length the technology sets (0.01 um for Sky130, 0.05 um for GF180MCU).
Magic's layers are also not the factory's: one Magic layer such as `ndiff` becomes several GDSII layers.
That is why the same inverter shows different layer lists in the two formats, but the same size.

Try it:

```sh
ferroschem-cli layout inspect $PDK_ROOT/sky130A/libs.ref/sky130_fd_sc_hd/gds/sky130_fd_sc_hd.gds \
  --cell sky130_fd_sc_hd__inv_2 --pdk sky130A
ferroschem-cli layout render <same file> --cell sky130_fd_sc_hd__dfxtp_1 --pdk sky130A -o flop.png
```

## 2. Design rule checks (DRC)

The factory guarantees a chip only when the drawing keeps to its *design rules*: a metal wire has a minimum
width, two wires a minimum distance, a contact a minimum overlap. A rule has a short name such as `met1.1`,
which is also how the PDK's manual lists it.

```sh
ferroschem-cli drc inv.gds --pdk sky130A                          # KLayout, the default for GDSII
ferroschem-cli drc inv.mag --pdk sky130A --tool magic --render drc.png
```

Two tools, because they do not check the same things. KLayout runs the PDK's rule deck on the GDSII file.
Magic works on its own layers and also reports latch-up and floating wells. A standard cell on its own
breaks `LU.2`, `LU.3` and `nwell.4` in Magic: its well is tied to the supply by separate tap cells, so
those three go away in a finished block.

**Three results, not two.** A check can be clean, find violations, or *not finish*. FerroSchem never turns the
third into the first. These look like a clean result when a tool is run by hand:

| What happened | What the tool shows |
|---|---|
| A cell named in the layout has no file | Magic makes an empty cell and checks that |
| The file was cut short while copying | Magic checks the part it could read |
| The Sky130 KLayout deck is run without options | most rule groups are off |
| `gds flatten true` and a top cell with only a few shapes | Magic empties the top cell and finds nothing |
| The PDK's deck needs a newer Ruby than KLayout has | no report is written |

The exit code says which it was: 0 clean, 2 violations, 1 not finished.

## 3. Layout versus schematic (LVS)

DRC says the drawing can be made. LVS says it is the *right* drawing:

```
schematic ── FerroSchem netlist ──┐
                                  ├── Netgen compares ── match / mismatch / not complete
layout ───── Magic extraction ────┘
```

**Extraction** works out the circuit from the shapes: where polysilicon crosses diffusion there is a
transistor, and metal that touches is one net. Nets and devices get made-up names unless the layout has a
label, so the two netlists can only be compared by their *structure*.

```sh
ferroschem-cli lvs comparator.mag comparator.sch --pdk ihp-sg13g2
ferroschem-cli lvs chip.gds comparator.sch        # takes the cell named like the schematic
ferroschem-cli lvs inv.gds inv.spice              # or compare with any SPICE file
```

Reading a mismatch, from easy to hard:

| Kind | Example | Usual cause |
|---|---|---|
| `property` | `instance M8 (w: layout 1.2e-6, schematic 2.4e-6)` | a size changed on one side only |
| `pin` | `layout in_p, schematic (none)` | a missing or misspelt label |
| `device` | `layout sg13_lv_pmos:16, schematic (none)` | a part that was forgotten |
| `net` | `layout A, schematic Y` | a wrong connection. One mistake often shows up as several nets, so start with the one that has the fewest connections |

**"Circuits match uniquely." is not enough.** Netgen prints that line also when a width is wrong, says so on
the next line, and always ends with exit code 0. FerroSchem accepts a match only when every line of the
result is a known good one, both top cells were compared, there are devices, and no cell was a *black box*
(compared by its pins only because its contents are missing).

**The second way: the PDK's KLayout deck.** KLayout can do both halves by itself:

```sh
ferroschem-cli lvs chip.gds amp.sch --tool klayout      # needs a GDSII file
```

Use it when Magic does not know a device. The n-well resistor of GF180MCU is one, so a bandgap that uses it
can only match here. The report has the same four kinds of difference. A match needs three witnesses that
agree: the exit code, the deck's closing words, and every pair in KLayout's report, because most decks end
with exit code 0 after a mismatch too. Good to know:

- KLayout's netlist reader stops at a voltage source, so FerroSchem turns 0 V current probes into plain wires.
- A cell whose wires only join in the cell above it counts as different. Netgen takes such a cell apart.
- The Sky130 deck has another name for the MIM capacitor than the symbols, so use Netgen for those cells.
- `--deck-option name=value` sets a variable of the deck. For GF180MCU the metal stack follows from the PDK's
  name (`gf180mcuD`).

How the report is read is a small lesson in Rust: `crates/verify/src/tools/lvsdb.rs` walks over a text of
many megabytes once, and skips the shapes instead of building a tree of them.

**Parts that are not in the layout.** Estimated wire capacitors and 0-ohm links belong to the simulation only.
Give them `lvs_ignore=open` (leave out) or `lvs_ignore=short` (join the pins).

## 4. Parasitic extraction (PEX)

A schematic's wires are ideal. Real ones have capacitance to everything near them, and resistance along
their length. Extraction adds both to the netlist found in the layout, so the same testbench can be run again:

```sh
ferroschem-cli pex ringosc.mag -o ringosc_pex.spice                  # capacitors only
ferroschem-cli pex ringosc.mag --resistance                          # and resistors
ferroschem-cli pex ringosc.mag --testbench tb.sch --tran 10p,120n \
    --signals "v(out)" --plot before_after.svg                       # simulate both
```

A 21-stage Sky130 ring oscillator from an open chip design, 46 transistors and 114 wire capacitors:

| | Period |
|---|---|
| schematic | 22.5 ns |
| layout | 30.2 ns |

The layout passes DRC and LVS and is still a third slower. That is what this step is for.

**How the testbench is changed.** The cell's subcircuit keeps its name and its pins, but its body becomes one
instance of the extracted circuit. Pins are connected *by name*, because Magic writes them in its own order;
by position, supply and output could swap without an error. `--port layout=schematic` joins two names that
differ.

**Wires or devices?** In the netlist both are `R` or `C` lines. A plain value (`C3 a b 1.2f`) is a wire, a model
name (`R0 a b sky130_fd_pr__res_high_po w=...`) is a drawn part.

**Reading the result.** Capacitance slows edges and couples nets that run side by side. Resistance matters on long
thin wires and supplies; it makes the simulation slower, so start without it.

## 5. One symbol, several contents

An instance may name its own sheet: `schematic=comparator_pex.sch`. It keeps the symbol's pins but is netlisted
as a cell of its own (`comparator_pex`), so a testbench can hold the drawn and the extracted version
side by side. If that sheet cannot be found, FerroSchem uses the symbol's own sheet, as xschem does, and says so.

## 6. Running the checks in the app

**Inspect > Layout Checks (DRC, LVS)** opens a panel with a page for each check. Pick the layout file (`.gds`
or `.mag`), and under Settings the cell, PDK and time limit if the defaults are not right; then press Run DRC,
Run LVS or Extract. The window keeps working while the tool runs, and Stop ends it.

- **DRC** lists each rule with its count, then the violations. Click one to open the **Layout** panel zoomed
  on it, with every marker drawn over the shapes.
- **LVS** says whether the layout matches the schematic sheet you had open, then lists the differences.
  Click one to go to that sheet and select the instance or net.
- **Extraction** shows the devices, capacitors and resistors found and the extracted netlist. **Simulate Before
  and After** runs the open testbench twice, as drawn and with the layout's wires, and overlays the two runs
  in the waveform viewer as `schematic` and `layout`. The testbench must place the extracted cell.

A green line means the tool checked everything and found nothing. If a program is missing, the run was
stopped or ran out of time, or the tool left something out, the panel says so in words and never shows a
pass. The **Layout** panel (View > Layout) is a read-only view: drag to pan, scroll or pinch to zoom, double
click to fit, and turn layers on and off in its side list. In the browser the viewer opens `.gds` files, and
the checks need the desktop app.
