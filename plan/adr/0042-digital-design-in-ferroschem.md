# ADR 0042: Digital design in FerroSchem, from Verilog to layout

Status: Accepted (owner, 2026-12-24). Builds on [ADR 0024](./0024-digital-and-mixed-signal-simulation.md),
[ADR 0038](./0038-file-tabs.md) and [ADR 0039](./0039-layout-editor.md). It replaces point 4 of ADR 0024 (a plain
source tab without language help).

## Context
Verilog and VHDL files shared one side panel. They had no tabs, their unsaved edits were lost without a question when a
file was closed or the app quit, and nothing led from a source to a layout. A separate app for digital design was
considered: it would repeat the workspaces, tabs, waveforms, layouts, PDKs, command line and assistant, and part designs
that mix analog and digital.

## Decision
1. **One app.** Digital design is part of FerroSchem, and a workspace can be purely digital.
2. **A source opens in a tab of its own,** as layouts and waveform files do. The Digital panel lists the sources and holds
   the run settings and messages. A tab shows one file of that list, so checks and runs read what is on screen.
3. **Unsaved sources are treated as unsaved layouts are:** asked about on close and quit, recovered after a stop on the
   desktop and in the browser, and not written over another program's changes without a question. Only a file in a tab can
   be edited, so whatever is unsaved has a tab.
4. **The editor is meant to be enough on its own:** completion, a module's instance with its ports, Go to Definition,
   Rename, find and replace, commenting and indenting, and a check when typing pauses. What it knows comes from one
   scanner and one outline in `crates/hdl`, which read text that does not compile yet and build for the browser. No
   language server is needed. `hdl.outline`, `hdl.definition` and `hdl.rename` are commands, so agents have them too.
5. **Synthesis and place and route are not written here.** LibreLane runs Yosys, OpenROAD, Magic, KLayout and Netgen as
   outside programs, found through `crates/toolpaths`. Tools that are installed are used first. The container (Docker or
   Podman) is used only without them, since most users have neither, and the app says what to install when both are missing.
6. **A layout is made in two parts.** The first ends with synthesis; the die is then sized from the area of the cells, so
   a small block gets a small die and a large one fits. The work is done in the user's cache folder, and only the results
   go to `layout/<top>` in the project. A layout that was edited since is kept beside the new one.
7. **Tests are run by the tools made for them.** A testbench is a module that nothing else uses and that uses one of the
   design's. Python tests go through cocotb's own runner, in the user's Python, and only in a trusted workspace, since they
   are programs. A test passes when the simulator reported no error of the design or the testbench.
8. **Formatting is Verible's.** Its result is taken only when it differs from the text in white space alone.
9. **Two tabs side by side, not a general split.** A source or waveform tab can stand on the right of whatever is in front.
   One of the two is in use, the one clicked last, and shortcuts, Run and the panels follow it. Not on a phone.
10. **Links go by name.** A signal in a waveform, a net in a DEF file and a place in the source share one path,
   `dut.fast.ticks[2]`, which `crates/hdl` follows through the instances. Nothing is written beside a layout for it: the
   DEF that the tools make has the names. A wire that synthesis put into other logic has none, and the app says so.
11. **The Digital panel shows results.** The files are in the Browser and in their tabs. The panel has Run, the tests, the
   layout, the run settings (folded) and the messages.
12. **A schematic drawn from Verilog is a real one.** `hdl.schematic.make` lets Yosys read the module (`proc`, no gates yet),
   and draws its registers, operations and instances. Each part holds the Verilog of its operation, so the schematic's
   netlist is the module again, which is how it was tested. It opens as a new, unsaved schematic; nothing follows later
   changes in the source. Each part knows its line (`hdl_src`). At most 400 parts. Parts that have no Verilog here, such as
   memories, are shown and named in a message.
13. **A finished block is its module's symbol, with supply pins.** Make Symbol adds the pins that `layout/<module>` has and
   the code has not. Runs and Verilog netlists leave them out: there the block stays code. For LVS and for the layout editor it
   is a cell: a call of a subcircuit, filled in from the layout's own netlist. The editor lists the project's finished layouts
   with the PDK's libraries, so Place Missing Devices puts the block beside the transistors.
14. **An assistant edits sources through the app, not on disk.** The app lends the session the texts of its tabs. An agent reads,
   checks and tests them (`hdl.source.read`, `hdl.lint`, `hdl.test.run`), and `hdl.source.edit` is staged with the changed lines
   shown, like an edit of the schematic. When approved it goes into the tab, unsaved. It is stale when the source changed since;
   a changed schematic does not matter to it. An agent cannot name a folder, pass files of its own, or mark a run as trusted.
15. **Digital paths start from the workspace that lists them.** `[digital]` patterns, the sources of blocks and `layout`
   are found from the folder of the nearest `ferroschem.toml` with `[digital]` sources (`Session::digital_folder`), also
   when that workspace is a member of a bigger one. The project folder of ADR 0027 stays the outermost one.

## Tried before deciding (2026-12-24, macOS on Apple silicon, LibreLane 3.1.0 in its container)
- An 8-bit counter on sky130A went from Verilog to GDSII in 56 seconds: 0 errors in Magic and KLayout DRC and in LVS, no
  antenna violations, setup slack 5.86 ns and hold slack 0.11 ns at a 10 ns clock.
- It works with the PDK the user already has (`--manual-pdk`). A PDK whose timing files are gzipped fails in the IR drop
  step; unpacked copies in the folder of the run, named by `CELL_LIBS`, solve that. The PDK itself is not changed.

## Consequences
- A tab that closes takes a file that was only opened out of the sources; a file of the project's `[digital]` patterns
  stays listed.
- A rename opens every file it changes in a tab, unsaved.
- The text field lays the whole text out again at each key: about 12 ms at 2,000 lines, 52 ms at 10,000 and 210 ms at
  40,000. Text above 512 KiB is not coloured.
- On a phone sources are read-only, as before.
