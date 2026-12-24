# Digital design: targets for 0.1.0

Decision: [ADR 0042](./adr/0042-digital-design-in-ferroschem.md). Branch `feat/digital-first-class`. Hours are agent hours.

| # | Target | Hours | State |
|---|---|---|---|
| 1 | Unsaved Verilog and VHDL is never lost: close, quit, crash, outside changes | 1 | Built |
| 2 | Real tabs, also two side by side; layout, waveform and source tabs reopen with the workspace | 2 | Built |
| 3 | Editor: completion, definition, rename, find and replace, find in files, formatting, checks while typing | 4 | Built; formatting for Verilog and SystemVerilog |
| 4 | Digital workspace: Analog, Digital or Mixed in New Workspace, with folders, a testbench and a module tree | 1.5 | Built |
| 5 | Simulate and test: waveforms in a tab of their own, a list of testbenches with pass or fail, cocotb | 2 | Built; cocotb tried with Icarus only |
| 6 | LEF and DEF in FerroLayout; large digital layouts stay fast | 2 | Built; opened from files on disk, so not in the browser |
| 7 | Verilog to layout with LibreLane, with timing, area, DRC and LVS results | 4 | Built for Verilog and SystemVerilog; tried with the container only |
| 8 | Links between waveform, source, netlist and layout | 2 | Built for source, waveform and layout |
| 9 | A schematic drawn from Verilog | 2 | Built |
| 10 | A finished digital block as a cell with a symbol in an analog layout | 1.5 | Built; LVS of such a chip with Netgen, not with KLayout |
| 11 | The assistant edits sources with review; docs; an example; checks on every system | 3 | Built; checked on macOS and in the browser, not on Linux and Windows |
