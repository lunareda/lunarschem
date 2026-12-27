---
name: lunarschem
description: Design integrated circuits and other electronics in LunarSchem through its MCP server. Use it to draw or change a schematic, make a symbol, simulate with ngspice, measure waveforms, run corners, draw a chip layout, run DRC and LVS, or write and test Verilog, whenever the LunarSchem tools (open_file, edit_batch, sim_run, layout_batch) are there or the project has .lsch, .lsym or lunarschem.toml files.
license: GPL-3.0-or-later
---

# LunarSchem

LunarSchem draws, simulates and lays out circuits. You use it through its MCP tools, never by writing `.lsch` or
`.lsym` files yourself.

Read the file for the job before you start it:

- [references/simulate.md](references/simulate.md): testbenches, analyses, measuring, corners
- [references/layout.md](references/layout.md): layout, DRC, LVS, and simulating with the layout's wires
- [references/verilog.md](references/verilog.md): Verilog and VHDL, their tests, and Verilog blocks in a schematic

## The tools

| To do this | Use |
| --- | --- |
| Open and save | `open_file`, `save_file` |
| Find a part | `lib_search` |
| Draw | `edit_batch` |
| Look at the sheet | `doc_instances`, `net_list`, `view_render`, `erc_run`, `netlist_spice` |
| Simulate | `sim_run`, `sim_measure`, `sim_plot_render` |
| Test Verilog | `hdl_test_run` |
| Lay out | `layout_batch`, `layout_probe`, `layout_render`, `verify_drc_klayout`, `verify_lvs_run` |
| Everything else | `find_commands`, then `run_command` |

More than 200 commands have no tool of their own. When you miss something, ask `find_commands` with a word or two
(`{"query": "corners"}`), or list an area (`{"area": "sch"}`). It gives each command's settings. Then
`run_command {"id": "sim.corners.run", "params": {}}`.

No LunarSchem tools at all? The server is not set up. Its command is `lunarschem-cli mcp`, started in the project's
folder. Tell the user; do not go on by writing files.

## Who saves

- **`open_file` and `save_file` are there:** you have the files for yourself. Edits are only in memory until
  `save_file`. Save after each stage that works.
- **They are not there:** you work in the app that the user has open. The user opens and saves.
- **An answer says `"staged": true`:** nothing has changed yet. The user must approve the edit in the app first. Say
  so, and wait; do not send it again.

## Start

1. `open_file` the project's folder, or a schematic in it. The answer names the PDK and the files.
2. A new project needs a `lunarschem.toml` in its folder first. Write it with your own file tools:

   ```toml
   [workspace]
   schema = 1

   [project]
   name = "my-amp"

   [pdk]
   name = "sky130A"

   [libraries]
   search_paths = ["designs"]
   ```

   Leave `[pdk]` out for a circuit of plain parts. Keep schematics and symbols in `designs/`.
3. A new sheet: `run_command {"id": "doc.new", "params": {"kind": "schematic", "name": "amp"}}`. Save the open one before.

## Draw a schematic

Work in this order. Each step catches the mistakes of the one before.

1. **Find each part with `lib_search`.** Never make up a symbol's name: a wrong one is placed as an empty box.
2. **Place all parts in one `edit_batch`,** with `pos`. Leave room for the text beside each part.
3. **Read `doc_instances`** for the true pin names. Skip this only for the parts in the table below.
4. **Wire in a second `edit_batch`,** from pin to pin. Name the nets you will want to measure.
5. **Check:** `erc_run` must have no issues, and each net in `net_list` or `netlist_spice` must hold the pins you meant.
6. **Look:** `view_render {"format": "png"}`. Move parts whose text or wires run over each other.
7. **`save_file {"path": "designs/amp.lsch"}`.**

```json
{"label": "Place an inverter", "commands": [
  {"id": "sch.instance.place", "params": {"symbol": "sky130_fd_pr/pfet_01v8.sym", "name": "MP", "pos": [0, -80], "props": {"W": "2", "L": "0.15"}}},
  {"id": "sch.instance.place", "params": {"symbol": "sky130_fd_pr/nfet_01v8.sym", "name": "MN", "pos": [0, 40], "props": {"W": "1", "L": "0.15"}}},
  {"id": "sch.instance.place", "params": {"symbol": "devices/ipin.sym", "name": "p1", "pos": [-140, -20], "props": {"lab": "A"}}},
  {"id": "sch.instance.place", "params": {"symbol": "devices/opin.sym", "name": "p2", "pos": [140, -20], "props": {"lab": "Y"}}},
  {"id": "sch.instance.place", "params": {"symbol": "devices/iopin.sym", "name": "p3", "pos": [140, -140], "props": {"lab": "VDD"}}},
  {"id": "sch.instance.place", "params": {"symbol": "devices/iopin.sym", "name": "p4", "pos": [140, 100], "props": {"lab": "VSS"}}}
]}
```

```json
{"label": "Wire the inverter", "commands": [
  {"id": "sch.wire.add", "params": {"a": "p1:p", "b": "MP:G"}},
  {"id": "sch.wire.add", "params": {"a": "MP:G", "b": "MN:G"}},
  {"id": "sch.wire.add", "params": {"a": "MP:D", "b": "MN:D"}},
  {"id": "sch.wire.add", "params": {"a": "MN:D", "b": "p2:p"}},
  {"id": "sch.wire.add", "params": {"a": "p3:p", "b": "MP:S"}},
  {"id": "sch.wire.add", "params": {"a": "MP:S", "b": "MP:B"}},
  {"id": "sch.wire.add", "params": {"a": "p4:p", "b": "MN:S"}},
  {"id": "sch.wire.add", "params": {"a": "MN:S", "b": "MN:B"}}
]}
```

### Rules that save time

- **x grows to the right and y grows downward.** Keep to multiples of 20. Put supplies above, grounds below,
  inputs to the left.
- **Wire ends are `name:pin`,** such as `R1:P`. The wire finds its own way round. A pin's number works too, and is the
  only way for a bus pin: `U1:3`, not `U1:d[3:0]`.
- **`lab` on a wire names its net.** The same name anywhere on the sheet is the same net.
- **A batch is all or nothing.** When a step fails, nothing of it is kept: mend that step and send the whole batch again.
- **`flip: true` mirrors a part left to right,** for the second half of a symmetric pair. `rot` turns it by
  quarters.
- **A MOS transistor's `W` and `L` are in micrometres** in the SKY130 parts, as plain numbers. Wire its body `B` as
  well, to the source or the supply.
- **Read the notes in an answer.** They tell of a symbol that was not found or a setting that does not exist.

### Common parts

| Part | `symbol` | Pins | `props` |
| --- | --- | --- | --- |
| Resistor | `devices/res.sym` | `P`, `M` | `value` |
| Capacitor | `devices/capa.sym` | `P`, `M` | `value` |
| Voltage source | `devices/vsource.sym` | `p`, `m` | `value` |
| Current source | `devices/isource.sym` | `p`, `m`; the current leaves at `m` | `value` |
| Supply, ground | `devices/vdd.sym`, `devices/gnd.sym` | `p` | |
| Net name | `devices/lab_pin.sym` | `p` | `lab` |
| Pins of the cell | `devices/ipin.sym`, `opin.sym`, `iopin.sym` | `p` | `lab` |
| Analysis and other SPICE lines | `devices/code_shown.sym` | | `value` |
| SKY130 transistors | `sky130_fd_pr/nfet_01v8.sym`, `pfet_01v8.sym` | `D`, `G`, `S`, `B` | `W`, `L`, `nf` |
| SKY130 models | `sky130_fd_pr/corner.sym` | | `corner`: `"tt"` |

A pfet has its source above and its drain below; an nfet the other way round. So a pfet placed over an nfet has their
drains facing each other.

## Use a cell in another sheet

A cell is a schematic with `ipin`, `opin` and `iopin`. Give it a name that no part in the libraries has: look with
`lib_search` first. A cell named `nand2` would get the properties of the built-in `nand2`, and be simulated as that one.

To place the cell elsewhere it needs a symbol:

1. With the cell open and saved:
   `run_command {"id": "sym.generate_from_schematic", "params": {"symbol_name": "amp.lsym", "pin_layout": "power_tb", "register": true}}`.
   `preserved_existing_props` must be `false` for a new symbol.
2. `save_file` again. It writes `amp.lsym` beside `amp.lsch`.
3. In the other sheet, place `amp.lsym`. Its pins are the names of the cell's pins.

After a change to the cell's pins, make the symbol again. Never put a testbench's sources into the cell itself.

## Before you say it is done

- `erc_run` has no issues, or you name those that stay and why.
- You looked at the picture.
- What you claim comes from a tool's answer: a simulated number, a `clean` DRC, a `match` in LVS. A run that did not
  finish is not a pass.
- `save_file` was called, and you tell the user which files changed.
