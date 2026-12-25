# Simulate with the layout's wires from the Run button

Plan for issue 25, written 2026-12-25. **Status: accepted by the owner on 2026-12-25, and built.** What was decided is in
[ADR 0044](./adr/0044-simulating-with-the-wires-of-the-layout.md). Estimates are in agent hours.

## What was wrong
Seen in the code and tried on `ferroschem-examples`:

1. **Hard to find.** Only **Simulate Before and After** in Layout Checks > Extraction uses the wires, after an extraction, with the right
   layout picked. It always runs both circuits.
2. **Off-chip parts are lost (bug).** `splice_extracted` puts the layout in the place of the whole body of the cell. A part with `lvs_ignore`
   is not in the layout, so it is gone: `ldo` loses its 1 uF `COUT`, and nothing says so.
3. **Digital blocks do not run (bug, found while planning).** `pwm-led-driver` stops with "digital block `pwm` was not built".
   `verify.pex.simulate` and the app's overlay give the simulator the decks without building the Verilog blocks as `sim.run` does.
4. **Not said which circuit ran.** Neither the run status nor the waveforms say it, except for the labels `schematic` and `layout` of an overlay.

What it costs to extract, on this Mac (wire capacitance only):

| Layout | Devices | Time |
|---|---|---|
| `ota5t` | 17 | 0.2 s |
| `bandgap` | 65 | 0.4 s |
| `pwm_driver` | 1048 | 0.5 s |
| `gate_driver_hs` | 254 | 0.7 s |
| `ldo` | 551 | 5 to 6 s |

The load step of `ldo` then takes 22 s with the wires and 9 s without. Extracting is the small part.

## How it looks
- A small choice beside **Run**: **Schematic** (as before), **With parasitics**, **Both**. It is there only when a cell of the testbench has
  a layout, so nothing changes for anyone else. On a phone an arrow at Run opens it as a sheet.
- Its menu lists the cells with a layout, each with a tick, its file and how LVS stands. All are ticked at first.
- **Run** extracts when it has to ("Extracting ldo"), then simulates. **Stop** ends either.
- The result says what it is: `ldo: layout, 5.7 pF, LVS not run`. The traces carry the labels `schematic` and `layout`.
- **Simulate Before and After** stays, and does the same as **Both** with the layout of the panel.
- Run follows what is in front, which the owner asked for while this was built: a schematic, a Verilog or VHDL source, or a layout.

## Decisions
| # | Question | Decided | Why |
|---|---|---|---|
| 1 | Which layout, when several cells have one? | All of them, in one run, each with a tick. A cell inside a ticked one is already in its layout | The testbenches of `two-stage-opamp` use `opamp_buffer` and `bias` side by side, those of `ldo-regulator` only `ldo`, which holds `ldo_ea` |
| 2 | Extract again by itself when the layout changed? | Yes, with its progress shown and Stop | It takes seconds, and an old result would be wrong without a word |
| 3 | LVS was not run, or does not match? | Simulate, and say it beside the result. Do not stop | Looking at an unfinished layout is a normal use. Pins that do not fit already stop with a message |
| 4 | Where is the choice kept? | For each testbench, in the workspace's local file (`[session]`), not in the schematic. For `ferroschem-cli test`, `circuit = "layout"` in `[testbenches.<name>]` | One person's choice must not change the runs of others. A test must say it in the shared file |
| 5 | Two files with the same name? | An open layout first, with its unsaved changes; then `layout/` of the workspace the cell is in; then the folder of the cell. Others are offered in the menu | The same order as finished digital layouts |
| 6 | Wire resistance? | A tick in the menu, off, shared with the Layout Checks panel | It is slow and seldom needed |
| 7 | Corner runs? | **Schematic** and **With parasitics**, with one extraction for all corners. **Both** later | The decks of the corners take the same cell |

**Later:** **Both** with corners, resistance chosen for each net.

## How it is built
### 1. The two bugs (about 1 hour)
- `crates/netlist`: the netlist also says, for each subcircuit, which cards came from parts that LVS leaves out (`true` or `open`).
  The text of the netlist stays the same. A part with `short` is a wire in the layout, so it stays out.
- FerroLayout, `splice_extracted`: takes those cards and writes them beside `Xlayout`, inside the old header, where the pins have the
  names they had in the schematic.
- A part on a net that is not a pin of the cell cannot be joined to the layout: the run stops and names the part and the net. The same
  for a part deeper inside, as in `ldo_ea` within `ldo`.
- `prepare_pex_simulate` goes through `sim_ready` and builds the blocks **of each deck**: a block inside the replaced cell is needed by the
  schematic's run only. The app's overlay gets its `CosimPlan` the same way.
- *Done when:* `ldo` keeps `COUT` and settles as the schematic does, and `pwm-led-driver` runs both ways.

### 2. Finding and extracting, as commands (about 1 hour)
- `sim.layouts.list`: the cells of the open testbench that have a layout, those that hold others first, with the file.
- An extraction is kept with a mark of what it was made from: the time and size of the file (or the step of an open layout), cell, PDK,
  resistance. The next run uses it again. A `.mag` file refers to other files, so it is always extracted again.
- `verify.pex.decks` takes `circuit`: `layout` or `both`, and works for corners. The commands are used by the app, the assistant, MCP and the
  command line alike.
- `ferroschem-cli sim <testbench> --circuit layout|both [--layout <file>]`, and `circuit` for `test`. `pex --testbench` stays.
- More than one PDK that fits: the same question as in Layout Checks (issue 30), with the names as buttons.

### 3. The choice beside Run (about 1 hour)
- `shell/top_sim.rs`, the toolbar's Run and the Simulate menu read one state in `SimUiState`.
- Run asks the host to extract (`RunLayoutCheck`, on a thread) and goes on with the simulation when it is done. Closing the tab, Stop,
  or a changed testbench in between ends it cleanly.
- The status, the waveforms and the saved image name the circuit. A result is marked as old when its layout changes, as it is now for the
  schematic.
- **Web:** simulating works in the browser, extracting needs the Local Bridge. Without it, the choice says so. The browser takes layouts that
  are open in a tab, as it cannot look through folders.

### 4. Guide and tests (about 1 hour)
- Four or five tests: off-chip parts kept, a part that cannot be joined is refused, the digital block, an old extraction done again, and Run
  from the choice to the labelled result.
- On screen: `ldo-regulator`, `two-stage-opamp` and `pwm-led-driver` in the macOS app and in the web app with the bridge, also at phone width.
- The layout guide and the command line reference.

**In all: about 4 agent hours**, and one FerroLayout tag for the change to `splice_extracted`.

## Risks
- **Probes inside the cell.** A net inside the replaced cell has no name in the layout's run. Click on it: the trace of the schematic only, and
  a word why. A source of the testbench that reads such a net already stops with a message.
- **Slow runs.** Thousands of wire capacitors make a run slower (about 2.4 times for `ldo`). The time limit then says how to raise it.
