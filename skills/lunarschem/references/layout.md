# Draw and check a layout

Lengths are in micrometres and y grows **upward**, unlike on the schematic. Layers are written as `layer/datatype`, such as
`67/20`.

## The way through

1. **Open the cell's own schematic,** not its testbench: `open_file {"path": "designs/amp.lsch"}`. Every check compares the
   layout with the schematic that is open.
2. **Start the layout** under the cell's name: `run_command {"id": "layout.new", "params": {"cell": "amp"}}`. For one that
   exists, `open_file` its `.gds`; both stay open.
3. **Place the devices:** `run_command {"id": "layout.devices.place", "params": {}}`. It draws each transistor in its size, in rows, with
   a strip of substrate contacts below and a strip of well contacts above. It cannot be a step of `layout_batch`.
4. **Learn the layers:** `run_command {"id": "layout.tech.info"}` gives the wiring layers with their least width and spacing.
5. **Ask what to wire:** `layout_probe {}`. `unconnected.lines` has one line for each connection that is missing.
6. **Find where to land:** `layout_probe {"net": "out"}` gives the boxes of a net. Land on its boxes of the lowest wiring
   layer (`67/20` in SKY130), not on the ends of the lines from step 5: those are the middle of a device's edge.
7. **Wire** with `layout_batch`, then `layout_probe {}` again, until `unconnected.count` is 0 and `shorts` is empty.
8. **Label the pins** (below).
9. **Check as you go:** `run_command {"id": "layout.check"}` is a quick rule check of the open layout. `layout_render
   {"format": "png"}` shows it.
10. **Save:** `save_file {"path": "layout/amp.gds"}`. A layout in `layout/` under the cell's name is found by itself later.
11. **Check it for good:** `verify_drc_klayout {}` must say `"status": "clean"`, and `verify_lvs_run {}` `"status": "match"`.

## Wires

A wire is a list of legs. Each leg is on one layer and starts where the last one ended; vias are put in where the layer
changes. A leg with one point only drops to that layer. The width is the least allowed, unless you give one.

```json
{"label": "Wire out", "steps": [
  {"id": "layout.wire.add", "params": {"legs": [
    {"layer": "67/20", "points": [[1.795, 4.4]]},
    {"layer": "69/20", "points": [[1.795, 4.4], [1.795, 6.4], [2.575, 6.4], [2.575, 8.6]]},
    {"layer": "67/20", "points": [[2.575, 8.6]]}]}}]}
```

- **Give each layer one direction.** In SKY130: li1 (`67/20`) for hops inside a row, met1 (`68/20`) up and down, met2
  (`69/20`) across. Wires on different layers may cross; on the same layer they short.
- **Come down in the middle of a contact strip,** at least 0.2 from its end, so that the via fits.
- **End a wire well inside what it joins.** When it only touches a corner, the joint is narrower than the rule allows and DRC
  says "width". Run on along the strip instead.
- **Wide wires for supplies** and for anything that carries more than a milliamp: give `width`.
- Went wrong? `run_command {"id": "layout.undo"}` takes the last batch back. To take out one wire, look its numbers up with
  `layout.items`, then `layout.edit.delete {ids}`.

## Pin labels

LVS finds the cell's pins by text on their metal. Every pin of the schematic needs one, spelled the same, and lying on
the net's metal:

```json
{"id": "layout.shape.add", "params": {"layer": "67/16", "text": {"at": [1.795, 3.0], "text": "out"}}}
```

In SKY130 the text goes on the metal's own number with datatype 16: `67/16` on li1, `68/16` on met1, `69/16` on met2. For
another PDK, look at a finished layout of it with `layout.items`.

## When a check fails

- **DRC:** each entry in `markers` has the rule and the place, `at_um`. Look at it with `layout_render {"view": [x0, y0, x1, y1],
  "format": "png"}`, mend it, and run the check again.
- **LVS:** read `differences`, then ask `layout_probe {}` first: it names a short or an open net directly. A net
  that is missing in the layout is mostly a wire; nets that are swapped are mostly a label on the wrong metal.
- **`status` is something else:** the tool did not finish. `problems` says why, such as a program that is not installed. That
  is not a pass.

## Simulate with the wires of the layout

With Magic installed, open the testbench and `sim_run {"circuit": "both"}`. It takes the layout that is open, or the one in
`layout/`. It runs the circuit
twice, as drawn and with the capacitance of the layout's wires. `sim_measure` with `"all_corners": true` gives both, named
`schematic` and `layout`.
