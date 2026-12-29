# Changelog

All notable changes to **LunarSchem** are documented in this file.

## [0.1.1] - 2026-12-29

Fixes from the first use of 0.1.0, most of them for waveforms and long simulations.

### Changed
- **Voltage and current sources:** the SPICE line in a source's form can be edited, and what you type is applied as you typed it. Before, **OK** added default times to a short `pulse` line, which changed the signal.
- **Stop and the time limit:** a run that you stop, or that reaches its time limit, keeps every point up to there. A line above the plot says how far it got. Before, a stopped run kept only part of its points, and a run at its time limit lost them all.

### Fixed
- **Zoomed waveforms:** a line reaches both sides of the view and keeps its slope. It ended early before, and was missing when the view lay between two points.
- **X-Y plots:** the curve of a long run keeps its shape. Zoom and pan act on the plot's own axis, the pointer reads the values and the time of the curve, and every corner is drawn.
- **Plots with corners:** dashed lines with many points no longer slow the window down.
- **Long runs:** the live preview of a run with over a million points no longer holds up **Stop**.
- **Component picker:** it lists the symbols in your project's folders, also on a new sheet, and follows a file that you rename or delete in the workspace. A symbol had to be opened and saved once before. A schematic that is already saved keeps the old name of a renamed symbol.
- **Make Layout:** LibreLane finds Docker when LunarSchem was opened from the Finder, and the message is readable when Docker is missing.
- **New layouts:** the save dialog opens in the project's `layout` folder.
- **Command line:** layout runs of two projects no longer share a work folder.

## [0.1.0] - 2026-12-29

The first announced version of LunarSchem. LunarSchem is an open-source app for chip design: draw a circuit, simulate it with ngspice, read the waveforms, and draw and check the layout, all in one app, on macOS, Windows and Linux. You can draw and simulate in your browser too. The [docs](https://docs.lunareda.org) take you from your first schematic to a checked layout.

### Fixed since 0.0.4
- **Windows installer:** LunarSchem started with **Launch LunarSchem** on the installer's last page finds PDKs installed with `ciel`. In that first window they were missing until the next start.
- **A Verilator that cannot be used:** `doctor` and **Preferences > Tools** no longer show it as fine, and `doctor` says why. It said "not found" under the digital simulators before.
- **Recover Unsaved Work:** the message for one document reads correctly.
- **A missing cell:** when a cell's file is missing and one of xschem's parts has the same name, such as `scope.sym`, LunarSchem says that it used the part. In 0.0.4 it did so without a word.

### Known limits
- **First start:** the installers are not signed with a paid certificate yet, so macOS and Windows warn before they open LunarSchem.
- **Updates:** while an update waits for **Restart Now**, do not open another LunarSchem window. If the restart fails, press **Check Now** and update again.
- **Updates on Windows:** if you refuse the administrator prompt, LunarSchem stays closed without a message. Your version is unchanged; start it again and update when you like.
- **Verilog and VHDL in schematics:** several Verilog blocks in one simulation need Verilator, and only one VHDL block can run in a simulation.
- **Designs from xschem:** 26 rarely used parts, such as `short`, `crystal` and `vcr`, are not known. A design with one ends with an error that names it. Two command blocks can overlap on the sheet.
- **`.control` blocks:** the command line does not name the commands that it leaves out. The app lists them in Setup & Log.
- **Layout checks:** some cells of the open PDKs do not pass LVS on their own. The [measured results](https://docs.lunareda.org/reference/pdk-compatibility/) list them.

## [0.0.4] - 2026-12-28

A test release for designs drawn in xschem.

### Fixed
- **Designs from xschem:** 56 more parts of xschem's `devices` library work without xschem on the computer. In 0.0.3, 101 of the 263 example schematics of the open PDKs ended with an error about a missing part; 3 are left.
  - **Command blocks:** `simulator_commands` and `simulator_commands_shown` bring their text into the netlist when they are for the simulator in use, and stay out of it otherwise. Before 0.0.3 their text was dropped with at most a warning. The older `netlist` blocks and `param` work too.
  - **Parts with a line in the netlist:** `nmos4`, `pmos4` and their relatives, `parax_cap`, `ic`, `k`, `sqwsource`, `switch_ngspice` and others write the same line as in xschem.
  - **Parts that add nothing**, such as `ngspice_probe`, `lab_show` and `title-3`, no longer stop a netlist. The sheet shows them as a box with their name.
- **Known limit:** 26 rarely used parts, such as `short`, `crystal` and `vcr`, are still unknown. A design with one ends with the error that names it, because the circuit would be wrong without it.

## [0.0.3] - 2026-12-28

A test release with the fixes for what the tests of 0.0.1 and 0.0.2 found on macOS, Windows and Linux.

**Windows, once by hand:** if you installed 0.0.1 or 0.0.2 with the Windows installer (`.msi`), download the 0.0.3 installer and run it yourself. The update inside those versions ends with "Access is denied". Later updates work inside the app.

### Fixed
- **Updates on Windows:** a copy from the Windows installer is updated with the installer. It was taken for a portable copy before.
- **Updates on macOS:** the new version opens after an update also when a second window is open. The old version came to the front before. This works for updates from 0.0.3 on; when you update to 0.0.3, close other windows first.
- **Preferences > Updates** shows the update with its buttons, and keeps the result of the last check with its time.
- **Icarus on Windows:** a Verilog block in a schematic runs with Icarus again. In 0.0.2 its outputs stayed at 0.
- **Linux without a file dialog:** where neither the desktop's portal nor `zenity` offers one, **Open**, **Save As** and every export ask for the path in the app and say what to install. They did nothing before.
- **Networks that inspect traffic:** the update check, the SKY130 pack, model downloads and the assistant trust the certificates that your system trusts, as the browser does. They stopped with "invalid peer certificate" before. Certificates, the update's signature and the checksums are checked as before.
- **Command line and agents:** `lunarschem-cli` and the MCP server find the SKY130 pack that the app downloaded. A PDK of your own still comes first.
- **Missing parts:** a part whose symbol is not found is left out of the netlist. `sim`, `netlist` and `test` still write what they have, then end with an error that names the part. They ended as if all was well before. An agent's run stops with that error, and the app says it when a run starts.
- **SKY130:** when a run fails because the design does not load the PDK's models, the message names the part to place, and **Add Corner Part and Run** in Setup & Log places it.
- **Phones and tablets:** a finger that moves over the list in **Signals** scrolls it. It picked the signal up to drop it on a pane, which **+** does there. The sheets of the waveform viewer scroll on their whole width.
- **Web app:** **Esc** that ends a wire, a placement or a selection, or closes a menu or dialog, no longer takes the browser out of full screen too. When nothing is left to end, it does.
- **Windows:** the tools in `C:\Tools`, where the guide puts them, are found without setting their paths, the `.cmd` starters for Yosys, Magic and Netgen too.
- A simulator that is there but does not start says why, such as a missing library with its exit code. **Preferences > Tools** marks a program that gives no version.
- **Several Verilog blocks in one circuit:** they run side by side and each has its own output, also in a subcircuit that is used more than once. Before, a second block crashed the simulator, or the run ended as if all was well with a wrong output. It needs Verilator, which LunarSchem takes by itself and says so. Icarus runs one block per simulation, and GHDL one VHDL block, beside Verilog blocks too. A circuit that they cannot run stops before the simulator starts, with the reason.

## [0.0.2] - 2026-12-28

A test release with the fixes for what the tests of 0.0.1 found on macOS, Windows and Linux.

### Added
- Layout Checks says above a DRC, LVS or extraction result that the layout was changed after the check.
- **New File** and **Move** have a list of the project's folders.
- **Web app:** in a browser that lets no page write a file, **Save** keeps the design with all its sheets in the browser and downloads nothing. **Download a Copy** in the File menu gives you a file. Layouts and Verilog sources still download there when they are saved.
- **Run** is also Ctrl+Enter, Cmd+Enter on a Mac.
- `ATTRIBUTION.md` comes with every download, and the installers have `README.md` too.

### Changed
- On macOS the app's icon has the dark tile in every appearance. In Dark Mode the light one could hardly be seen.
- An agent working in the open app uses the project's Verilog and VHDL sources without naming them.
- Agents see the pins of a PDK's parts right after they open a file.

- **Web app:** menus and tooltips show the shortcuts that work in your browser, with ⌘ on a Mac or iPad. The browser's own zoom keys zoom only the page.

### Fixed
- **Web app:** the browser no longer acts on LunarSchem's shortcuts too, such as undo (Cmd+Z), find and duplicate.
- **Web app:** the page brings its icon in the older formats too. Some browsers showed a grey letter in the tab.
- **Verilog and VHDL in schematics:** a block builds with the Verilator that the app found, also when the app is opened from the Finder, and it runs when a folder has a space in its name, as after the Windows installer. A block that does not build shows the mistake in its source.
- **Simulation:** a pin of a subcircuit that is wired to ground, to a supply or to another pin inside it is joined to it in the simulation too. A run no longer changes a project's `trtol`. **Stop** keeps the part of the waveform that was computed. The reason of a failed run comes first in its message.
- A run says when a part that it uses has unsaved changes in another tab.
- **Files:** a name typed without its ending in a Save dialog gets it. Saving a design that nobody changed leaves its file as it is. A sheet keeps its name when older changes are undone after **Save As**.
- **Verilog editor and tests:** F5 on a testbench opens the Digital panel and says why when it cannot run. A test of another open project is not run with this project's sources. The first undo takes back a change, not a move of the cursor.
- **Tools:** a tool given by a relative path is found, and a tool that starts slowly is no longer left out of the lock file.
- **Installers:** the ngspice in the macOS app runs on macOS 11 and newer. The Windows program has its icon and version details.
- A check for updates that fails says that it could not check.
- When an assistant stops by itself, its reason is shown and not lost.
- **LVS with KLayout:** the names of the pins are compared, so two swapped pins or a pin without its label are found. Filler cells and capacitors of the right size are no longer listed as differences (LunarLayout 0.5.4).

## [0.0.1] - 2026-12-28

A test release, to try the installers, the SKY130 pack download and the update check on macOS,
Windows and Linux before 0.1.0.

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
