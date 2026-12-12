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

**Parts that are not in the layout.** Estimated wire capacitors and 0-ohm links belong to the simulation only.
Give them `lvs_ignore=open` (leave out) or `lvs_ignore=short` (join the pins).
