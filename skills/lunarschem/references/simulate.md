# Simulate

Simulate a cell from a testbench: a sheet of its own that holds the cell's symbol, the sources and the load.

## Build the testbench

1. Make the cell's symbol and save it (see SKILL.md), then `doc.new` a schematic such as `tb_amp`.
2. Place the cell, a source for the supply, sources for the inputs, and the load.
3. Give the supply source a `vdd` and a `gnd`; every other `vdd` on the sheet is then the same net. Place each
   `vdd` 30 to 60 above the pin it feeds and each `gnd` as far below, and wire them to the pin.
4. With a PDK, place its models once. For SKY130 that is `sky130_fd_pr/corner.sym` with `corner` `"tt"`. Without them the
   run fails with an unknown model.
5. Write the analyses in a `devices/code_shown.sym`, one per line in `value`. Several can run together:

   ```json
   {"id": "sch.instance.place", "params": {"symbol": "devices/code_shown.sym", "name": "s1", "pos": [-300, -260],
     "props": {"value": ".op\n.ac dec 20 10 1g\n.tran 1n 2u"}}}
   ```

6. Name the nets you will measure, with `lab` on their wires. Then `erc_run`, `sim_run`, and `save_file`.

| Analysis | Line | The source needs |
| --- | --- | --- |
| Operating point | `.op` | a DC value |
| Transient | `.tran <step> <stop>` | `PULSE(low high delay rise fall width period)` or `SIN(offset ampl freq)` |
| Frequency | `.ac dec <points per decade> <from> <to>` | `AC 1` |
| Sweep of a source | `.dc V2 0 1.8 10m` | |

One source can hold all of them: `DC 0.9 AC 1 PULSE(0.8 1.0 100n 1n 1n 400n 1u)`. In SPICE `m` is milli and `meg` is
mega: write `10meg`, not `10M`.

## Read the results

- **`sim_run`:** go on only when it is no error, `exit_code` is 0 and `diagnostics` has no errors. With `"circuit": "both"`, and for
  corners, there is no `exit_code`: a run that failed is an error, and the answer lists those that ran. `plots` lists the analyses, counted from 0,
  with their signals.
- **Numbers:** `sim_measure {"signal": "v(out)", "plot": 1}`. Names are as `sim_run` lists them, in lower case.
  - From a transient: minimum, maximum, mean, RMS; with `window`, `[from, to]`, of that part only, such as after it settled. With `threshold`, `crossings` holds the times at which the signal crosses
    it. A delay is the difference between a crossing of the input and one of the output at half the supply. A period is that
    between every second crossing.
  - From a frequency run: `bode` holds the gain, the 3 dB corner, the unity gain frequency and the phase margin.
    `"ref_signal": "v(in)"` divides by the input first, for a source whose AC value is not 1.
- **Operating point:** `run_command {"id": "sim.op.summary"}`. Look here first when a circuit does not work: is each
  transistor carrying the current you meant?
- **A picture:** `sim_plot_render {"signals": ["v(in)", "v(out)"], "format": "png"}`. Name the signals.

## Mend a run that fails

| The message | The cause |
| --- | --- |
| `unknown subckt: ... sky130_fd_pr__...` | The models are not placed (step 4), or the PDK is not set |
| `... is not in the netlist: its symbol was not found` | The part's library or PDK is not here. Nothing was simulated. `lib_search` gives the `id` of a part that is; without the PDK, tell the user |
| `singular matrix: check node ...`, `timestep too small` | An open pin. `erc_run` names it; it is only a warning there, but it can stop the run |
| `no analysis directive found; appended .op` | No analysis line on the sheet. The run gave only the operating point |
| `no simulation results loaded` | The last `sim_run` failed; there is nothing to measure |

Results stay from the last run that worked. After an edit, simulate again before you measure; `"stale": true` in an answer
says that you did not.

## Corners

1. `run_command {"id": "sim.corners.set", "params": {"preset": "pvt"}}` gives three: tt at 27 °C, ff at -40 °C
   and ss at 125 °C. Or give your own:

   ```json
   {"id": "sim.corners.set", "params": {"corners": [
     {"name": "tt", "enabled": true, "lib_section": "tt", "temp_c": 27},
     {"name": "ss_hot", "enabled": true, "lib_section": "ss", "temp_c": 125}]}}
   ```

2. `run_command {"id": "sim.corners.run"}`.
3. `sim_measure` with `"all_corners": true`. Report the worst corner, not only the typical one.
