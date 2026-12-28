# Changelog

All notable changes to **LunarSchem** are documented in this file.

## [0.0.1] - 2026-12-28

A test release, to try the installers, the SKY130 pack download and the update check on macOS,
Windows and Linux before 0.1.0. It holds what the 0.1.0 entry of this changelog lists.

## [0.1.0] - 2026-12-29

First public release of LunarSchem across Desktop (`macOS`, `Windows`, `Linux`), Web/WASM, and Mobile PWA.

### Added
- **Core & File Formats:** Lossless `.sch` / `.sym` (`xschem` compatible) and native `.lsch` / `.lsym` S-expression codecs, hierarchical subcircuit sheets, bus/vector notation, and custom symbol generation (`Make Symbol from Schematic`). `Make Subcircuit` moves the selected parts into a sheet of their own, and `Dissolve Subcircuit` does the reverse.
- **Component Libraries & Starter Ecosystem:**
  - 55 fundamental symbols (analog, sources, behavioral math blocks, JFETs, potentiometers, transformers, switches, probes, and XSPICE digital gates + A/D/D/A bridges).
  - 30 clean-room starter component models (`starter.lib`: diodes, Zeners, LEDs, BJTs, MOSFETs, JFET, op-amps, comparator, 555 timer, linear regulators, shunt reference) ready out of the box with automated data-sheet verification tests.
  - 17 curated built-in examples organized by **Basic / Intermediate / Advanced** and **Analog / IC / Digital / Mixed-Signal / Symbol**.
  - Opt-in lazy-loaded **SkyWater 130A Analog Core Pack** installer (Desktop cached pack + Web/IndexedDB pack + pre-open confirmation prompt), while auto-discovering local `$PDK_ROOT` / `$XSCHEM_LIBRARY_PATH` libraries with higher priority.
- **Netlisting, Simulation & Verification:**
  - Flat & hierarchical SPICE, Verilog-1995/2001, and VHDL netlisting plus Electrical Rule Check (`erc.run`) and explicit compatibility warnings for non-default `bus_replacement_char` and `@lab` generator scripts.
  - Integrated `ngspice 47` (`BSD-3-Clause`) with bundled Desktop fallback (`Source::Bundled`), WebAssembly browser simulation (`ngspice-wasm` with XSPICE digital co-simulation), external model importer & quarantined HTTPS model fetcher, PVT corner sweeps, `.op` canvas node badges, and interactive **LunarWave** plots.
  - A Verilog and VHDL editor in tabs beside the schematics: name completion, instances with their ports, Go to Definition, Rename through all sources, find and replace, Find in Files, formatting with Verible, and checks while typing. A source or waveform can be shown beside another tab or the schematic. Unsaved sources are asked about on close and recovered after a stop. SPICE files of a workspace open there as text.
  - From Verilog to a finished layout with **LibreLane** (Yosys, OpenROAD, Magic, KLayout, Netgen), from the Digital panel or `lunarschem-cli hdl layout`, with timing, area, power, DRC and LVS results. It uses the tools installed on the computer, or LibreLane's container.
  - From a signal in the source to its waveform and to its wires in the finished layout, and back from both. `.def` and `.lef` files open as layouts.
  - A schematic drawn from a Verilog module (with Yosys): its registers, operations and instances, each leading to its line (`lunarschem-cli hdl draw`).
  - A finished digital block in an analog chip: its symbol with supply pins, its cell in the layout editor, and LVS down to the transistors in it.
  - Assistants read, check and test Verilog and VHDL sources and propose edits, which are reviewed line by line before they go into the tab.
  - A list of testbenches with pass or fail, run one by one or all together, including Python tests with cocotb (`lunarschem-cli hdl test`).
  - Digital and mixed workspaces with their folders and settings ready to fill, and a tree of the modules.
  - Verilog/VHDL testbench simulation and layout verification panels (`Magic` DRC, `KLayout` DRC, `Netgen` LVS, parasitic extraction, GDS/MAG layout preview).
- **Modern Cross-Platform UI & Automation:**
  - `lunarschem-cli serve` gives the web app with a folder, the libraries and the tools of your computer, at an address and port you choose, to use from a phone or another computer. The web app comes with every download.
  - The Windows installer puts `lunarschem-cli` on the `Path`; on macOS and in the Linux archive, **Preferences > Tools** does it with one button.
  - Links to the documentation where setup needs it (tools, PDKs, AI agents, a tool that is missing), and one setting for its address, for a copy of your own.
  - Dockable & floating workspace panels, Mobile PWA `Sheet` navigation, Command Palette (`Ctrl/Cmd+K`), Script Console (Lua/Tcl snippets), Timeline **History** scrubber & diff drawer (`Ctrl/Cmd+Shift+H`), BYOA AI Assistant with review-before-apply diff cards, and headless `lunarschem-cli` / `lunarschem-mcp`.
  - An MCP server for any agent, with 20 tools that reach every command and open and save files, and a skill in `skills/lunarschem` that teaches agents the way from a schematic to a checked layout.
