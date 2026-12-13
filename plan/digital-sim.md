# Plan: digital and mixed-signal simulation (M11B)

Status: **plan only, nothing built.** Written 2026-12-13 at the user's request ("we need to
integrate end-to-end open-source Verilog simulation"), to be done before the public release
(M12). Every phase waits for the user's go, and the open questions at the end come first.

## The goal in one paragraph
A FerroSchem project can hold Verilog sources and testbenches next to its schematics. The user
picks a top module or testbench and presses Run: FerroSchem checks the code, compiles and runs it
with an open-source Verilog simulator, and opens the result in Fero Wave's logic lanes, with
buses, scopes and cursors. A Verilog module can become a schematic symbol, and a schematic that
mixes transistors with such blocks simulates as one circuit: ngspice solves the analog part, the
Verilog simulator runs the digital part in step with it, and FerroSchem puts the converters
between the two (thresholds, logic levels, edge times) so the user does not have to. Analog
traces and logic lanes then share one time axis in Fero Wave. Like everything else, each step is
an engine command, so the CLI, MCP, the Python SDK and agents can do all of it too.

## What FerroSchem has today
- **`crates/sim` runs ngspice only.** `SimBackend` takes a SPICE deck and returns `.raw` bytes and
  a log (`run/backend.rs`). The desktop and CLI start ngspice as a separate program in a temporary
  folder with a time limit and capped logs (`run/native.rs`). The browser uses a WebAssembly
  ngspice (`scripts/build-ngspice-wasm.sh`, ngspice 47) or, in Local Power Mode, `sim-bridge` on
  the user's own machine.
- **The browser's ngspice is built without XSPICE** (`--disable-xspice`). XSPICE is the part of
  ngspice that holds its event-driven digital models and the analog-to-digital converters, so
  today digital and mixed-signal runs work on the desktop, the CLI and through the Local Bridge,
  but not inside the browser.
- **The digital models that exist are ngspice's own:** XSPICE gates, flip-flops and the
  `adc_bridge` and `dac_bridge` converters, used through SPICE netlists. There is no Verilog
  simulation. FerroSchem can compile XSPICE code models written in C (`models/xspice_cm.rs`) and
  Verilog-A compact models through OpenVAF (`models/openvaf.rs`), but Verilog-A is analog only.
- **FerroSchem already writes Verilog and VHDL** from a schematic (`crates/netlist/src/hdl_out`,
  `netlist.verilog`, `netlist.vhdl`, diffed against xschem), so a schematic of digital blocks can
  already become a structural Verilog netlist. Nothing runs it yet.
- **ERC knows digital nets** (multiple drivers, `crates/netlist/src/erc.rs`).
- **Projects** are described by `ferroschem.toml`, read into `ProjectConfig` in
  `crates/script/src/config/project.rs` (PDK, libraries, netlist, sim, scripts).
- **Fero Wave can already draw digital data:** its data model has digital traces and buses, and
  the viewer has logic lanes with bus values. The VCD reader is built on FerroWave's branch
  `feat/vcd-fst-readers` (not merged or tagged yet). The FST reader is on hold: the `fst-reader`
  crate aborts on some damaged files, and the user is choosing between a patched copy, a reader of
  our own, or desktop only. FerroSchem opens `.vcd` and `.fst` once step 9 of
  [the FerroWave split plan](./ferrowave-split.md) adds `wave.load`.

So the pieces at both ends exist (Verilog netlisting, digital waveforms), and this plan fills the
middle: sources in a project, a digital simulator runner, symbols for HDL blocks, and the
analog-digital link.

## Open-source simulators compared
All of these would run as separate programs that FerroSchem finds on the user's machine, the way
it runs ngspice, OpenVAF, Magic and KLayout today. Nothing is linked into FerroSchem, so their
licences do not change FerroSchem's; they matter if a build of one is ever shipped with
FerroSchem (for example in the browser).

| | Icarus Verilog | Verilator | ngspice XSPICE digital | GHDL / nvc (VHDL) |
|---|---|---|---|---|
| What it is | Compiles Verilog to a compact program that its runtime (`vvp`) interprets | Turns Verilog into C++ that a C++ compiler builds into a fast program | Event-driven gate-level models inside ngspice | VHDL simulators |
| Licence | GPL-2.0-or-later | LGPL-3.0-only or Artistic-2.0 | ngspice's licence (BSD-3-Clause) | GPL-2.0-or-later / GPL-3.0-or-later |
| Language | Verilog-2005 in full, much of SystemVerilog (`-g2012`) | Verilog and a large part of SystemVerilog | No HDL; SPICE-style instances | VHDL |
| Logic values | Four (0, 1, X, Z), strengths | Two by default (X and Z are approximated) | 0, 1, unknown, with strengths | Nine (std_logic) |
| Delays and testbench timing (`#10`, `@(posedge)`) | Yes | Yes since version 5 (`--timing`) | Model delays only | Yes |
| Speed | Compiles a small design in well under a second, runs slower | Slow to build (C++ compile), runs much faster | Fast for small gate counts | Medium |
| Waveform output | VCD, FST (`vvp -fst`) | VCD, FST | `eprvcd` writes event nodes as VCD | VCD, FST, GHW |
| Gate-level netlists with standard-cell models | Yes (user-defined primitives work) | Limited (user-defined primitives are not fully supported) | Not applicable | Not applicable |
| Co-simulation inside ngspice (`d_cosim`) | Yes, through `libvvp` and ngspice's `ivlng` library, in newer ngspice | Yes, through ngspice's `vlnggen` script (ngspice 42 and later) | Built in | GHDL yes, through `ghnggen` (ngspice 44 and later) |
| Needs at run time | `iverilog`, `vvp`; for co-simulation a `libvvp` build | `verilator`, a C++ compiler, `make` | ngspice with XSPICE | `ghdl` (LLVM back end for co-simulation) or `nvc` |
| Platforms | Linux, macOS, Windows | Linux, macOS, Windows (needs a C++ toolchain) | Wherever ngspice runs | Linux, macOS, Windows |

Other open-source tools that may help, none of them required:
- **Yosys** (ISC): synthesis, and a strict lint pass; useful later for gate counts.
- **sv2v** (BSD-3-Clause): converts SystemVerilog to plain Verilog, so Icarus can read more.
- **cocotb** (BSD-3-Clause): Python testbenches over either simulator; fits FerroSchem's Python SDK
  but adds a Python dependency.

### Recommendation
1. **Icarus Verilog as the default.** It compiles a small design in well under a second, so the edit, run,
   look loop feels immediate; it has all four logic values, which is what a designer wants to see
   on a mixed-signal boundary (an X on a bus is a real bug); it handles testbench timing and
   standard-cell gate-level models; it writes FST and VCD; and ngspice can host it for
   co-simulation. Its licence (GPL-2.0-or-later) is compatible with FerroSchem's, should a build
   ever be shipped.
2. **Verilator as the fast option.** For large designs and long runs, the user switches the
   project or a single run to Verilator. It is also the co-simulation path that has been in
   ngspice the longest, so it is the fallback where the installed Icarus has no `libvvp`. Its
   two-value default and its C++ build step are the trade-offs, and the UI says so where the
   choice is made.
3. **ngspice's own XSPICE digital models stay** for small glue logic drawn as gates, and they are
   what the generated converters (bridges) are made of.
4. **VHDL (GHDL or nvc) later, not before the release**, unless the user wants it sooner
   (question 3). The design below keeps the simulator behind one trait, so adding it later is a
   new runner, not a redesign.

## How it fits together

### Project: sources and runs
- `ferroschem.toml` gets a `[digital]` section, read into `ProjectConfig` (`crates/script`):
  ```toml
  [digital]
  simulator = "icarus"          # or "verilator"
  standard = "2005"             # "2001", "2005", "2012"
  sources = ["rtl/*.v"]          # project-relative globs, bounded
  include_dirs = ["rtl/include"]
  defines = { WIDTH = "8" }
  dump = "fst"                  # or "vcd"
  default_testbench = "tb_counter"

  [digital.families.core]        # logic levels for the analog-digital link
  supply = 1.8
  input_low = 0.54
  input_high = 1.26
  rise = "50p"
  fall = "50p"
  ```
- Verilog files are project files like schematics: listed in the Browser, opened in a source tab,
  saved through the same `PlatformRequest` file path, and stored in IndexedDB on the web.
- A **run** is: the sources, a top module (usually a testbench), the simulator, the dump format
  and scope, a time limit, and an optional end time. Runs are kept in the project so the user can
  repeat one with a click.

### A new L1 crate: `crates/hdl`
Kept apart from `crates/sim`, which stays about SPICE. Layer L1, depends only on L0 (and on
`ferrowave` for results), and its parsing half builds for `wasm32-unknown-unknown`:
- **Module header reader:** module name, parameters, and ports with direction and width
  (`input [7:0] d`), in both ANSI and older styles; comments, `` `define `` and `` `include ``
  handled to the extent a header needs. Bounded like the Verilog-A reader in
  `crates/sim/src/models/veriloga.rs` (file size, ports, parameter count, nesting). It reads
  headers only; the simulator is the judge of everything else.
- **Diagnostics reader:** turns each simulator's error and warning lines into `file`, `line`,
  `column`, `severity`, `message`, so the UI can list them and jump to the line.
- **Runners (desktop, CLI and `sim-bridge` only):** an `HdlBackend` trait, like `SimBackend`, with
  `IcarusBackend` and `VerilatorBackend`. Each one compiles and runs in a temporary folder with a
  time limit, argument lists (never a shell), capped logs, a cap on the size of the waveform file,
  and a compile cache keyed by a SHA-256 of the sources and options, as OpenVAF builds are cached
  today. The result is the waveform file's bytes, the log and the diagnostics.
- No L1 crate depends on another, as now: `crates/sim` learns to write the co-simulation lines
  from plain data (names, port lists, paths), and `crates/engine` joins the two.

### Engine commands
Every step is a command with a JSON schema, an `is_enabled` rule and a test:
- `hdl.sources.list`, `hdl.inspect` (a module's ports and parameters), `hdl.lint` (the
  simulator's own check, `iverilog -t null` or `verilator --lint-only`).
- `hdl.sim.run` (compile and run a top module; the result loads through `wave.load`),
  `hdl.sim.cancel`, `hdl.sim.status`.
- `hdl.symbol.generate` (a `.fsym` from a module, see below).
- `sim.mixed.prepare` and the existing `sim.run` for co-simulation, so a mixed run is still "run
  the simulation" to the user.
- `ferroschem-cli hdl lint|sim|symbol` follows from these, and MCP and the Python SDK get them
  through the command list with no extra work.

### UI
- **Source tab** for `.v` and `.sv` files: line numbers, syntax colours (the console's highlighter
  extended for Verilog), find, and squiggles from the last lint or run. Clicking a message in the
  log opens the file at that line. This is a plain text editor, not a language server; the user
  can always edit in their own editor, and FerroSchem reloads a file that changed on disk.
- **Simulation setup** gets a Digital part: simulator, top module or testbench picked from the
  modules found, dump format, end time. The Run button in the top bar runs whatever the active tab
  is: a schematic's SPICE or mixed simulation, or a testbench.
- **Results** open in Fero Wave with the digital groups as a scope tree (`tb.dut.counter.q`),
  dragged or double-clicked into logic lanes, buses shown in hexadecimal, decimal, binary or as
  signed values, X and Z drawn in their own colours.
- On a phone, the source tab is read-only at first, since a code editor on a phone keyboard is a
  project of its own; runs and results work as on a larger screen.

### Digital blocks as schematic symbols
- `hdl.symbol.generate` makes a `.fsym` from a module header, as `osdi_fsym.rs` does for Verilog-A
  today: inputs on the left, outputs on the right, inouts at the bottom, buses as bus pins
  (`d[7:0]`), and attributes that say where the code lives: `hdl_module=counter`,
  `hdl_sources=rtl/counter.v`, plus `verilog_format=` so the existing Verilog netlister writes the
  instance correctly. Make Symbol and the Symbol Editor work on it like any other symbol.
- **All-digital schematic:** a schematic of such blocks (and digital primitives) netlists to
  structural Verilog with the existing `netlist.verilog`; the run compiles that netlist together
  with the blocks' sources. Descending into the block opens its source tab instead of a sheet.
- **Mixed schematic:** the same symbol in a schematic with analog parts becomes a co-simulated
  block in the SPICE netlist (next section).

### Mixed-signal: analog and digital in one run
The recommended route is ngspice's `d_cosim` model, which loads a compiled Verilog design into
ngspice and steps it in time with the analog solution. ngspice stays the master, so the existing
SPICE flow, corners, `.raw` reading and probing keep working.
- **Netlisting:** each HDL block in a schematic becomes one XSPICE `A` instance of a `d_cosim`
  model whose ports follow the module header. For Icarus the block is compiled to a `.vvp` file and
  loaded through ngspice's `ivlng` library; for Verilator through `vlnggen`, which builds a shared
  library. The compiled files go into the compile cache and are staged into the run folder with
  the deck, as OSDI libraries are today.
- **Converters added for the user:** an analog net that drives a digital input gets an
  `adc_bridge` (a voltage threshold to a logic value); a digital output that drives an analog net
  gets a `dac_bridge` (a logic value to a voltage with rise and fall times). The levels come from
  the logic family of the block (or of the net, or the project default), and the family's supply
  can be tied to a supply net in the schematic. These converters are written into the netlist,
  not drawn, so the schematic stays as the designer drew it; placing a bridge symbol on the net by
  hand overrides the generated one. Inout pins are refused at first with a clear message, as
  bidirectional converters need more care (question 7).
- **Results:** the analog nodes come back in the `.raw` file as today. The digital nodes are
  written by ngspice's `eprvcd` command into a VCD file in the same run, and FerroSchem loads both
  into one dataset, so Fero Wave shows analog panes and logic lanes on one time axis.
  Probing a digital net on the schematic adds its lane.
- **Checks before running:** a digital pin left unconnected, a net driven by two outputs, a
  digital output tied to an analog source, and a logic family missing for a block are reported
  by ERC before ngspice starts.
- **When co-simulation is not available** (an ngspice without XSPICE, an Icarus without
  `libvvp`), FerroSchem says what is missing and offers the one-way route: run the testbench
  alone, then turn chosen digital outputs into piecewise-linear voltage sources for the analog
  run. This also works in the browser once VCD files load there.

### In the browser
The browser's ngspice has no XSPICE, and no Verilog simulator runs in the browser today. So:
1. **Before the release:** digital and mixed runs in the browser go through the Local Bridge
   (`sim-bridge`), which gains endpoints for lint, digital runs and co-simulation, with the same
   limits as its SPICE endpoint. Opening `.vcd` and `.fst` files, editing sources and making
   symbols work in the browser without it.
2. **A short study, result reported, nothing promised:** whether Icarus Verilog builds for
   WebAssembly the way ngspice does (it is C and C++, and its licence allows shipping it), and
   whether ngspice-wasm can be built with XSPICE and its digital models linked in statically,
   since a browser cannot load the separate code-model libraries XSPICE normally uses. If both
   work, in-browser mixed simulation becomes a later phase.

### Safety
Verilog code can do things a schematic cannot: system tasks can run commands, read and write
files, and a testbench can loop forever. FerroSchem treats HDL like the scripts it already
sandboxes:
- Every run is in a fresh temporary folder, with a time limit, capped logs and a capped waveform
  size (the dump scope and depth are limited by default).
- Source and include paths must sit inside the project or an allowed library folder, like the
  XSPICE compiler's allowed folders today.
- Code that calls a system task that runs commands is not run unless the project is marked as
  trusted, and FerroSchem says which file and line asked (question 6).
- The simulators are never fetched or installed by FerroSchem; it finds them on `PATH` or at the
  paths set in Preferences, and the Home page's Environment card shows what was found and which
  version.

## Phases
A new milestone, **M11B**, between M11 (layout verification) and M12 (the release gate), so all
of it is in place before the release. Each phase ends with the full check from `AGENTS.md`, a
handbook chapter and a `STATUS.md` update, and is committed as one group of changes. Work goes on
a branch per phase, merged into `main` only on the user's word.

| Phase | What | Depends on |
|---|---|---|
| 0 | ADR 0024 for the decisions below; check the simulators and ngspice on Linux, macOS and Windows (versions, `libvvp`, `d_cosim`, `eprvcd`); small test designs as fixtures | the user's answers |
| 1 | `crates/hdl`: module header reader, diagnostics reader, `[digital]` in `ferroschem.toml` | 0 |
| 2 | Digital runs: `IcarusBackend`, `VerilatorBackend`, `hdl.*` commands, CLI | 1, and `wave.load` (FerroWave split step 9) |
| 3 | UI: Browser section, source tab, Digital setup, results in logic lanes | 2 |
| 4 | Digital blocks as symbols, all-digital schematics, descend into source | 2 |
| 5 | Mixed-signal co-simulation: `d_cosim` netlisting, generated converters, logic families, merged results, ERC checks, the one-way fallback | 4 |
| 6 | Browser: Local Bridge endpoints; the WebAssembly study and its report | 5 |
| 7 | Validation pass on real open-source designs, as M10B did for SPICE, then fixes | 5 |

Phase 7 uses designs with something on both sides: ngspice's own `d_cosim` examples (an ADC, a
PWM, a 555), a successive-approximation ADC with its digital control in Verilog, a PLL with a
digital divider, and a small block on each of the three PDKs, gate-level with the PDK's standard
cell Verilog models where the PDK ships them. Each result is compared with running the same files
by hand from the command line.

## Tests
Few and meaningful, as `AGENTS.md` asks:
- **Phase 1:** headers in both port styles, parameters, buses, `` `include `` within the caps;
  cut-off and oversized files give errors, not crashes; diagnostics from both simulators parse.
- **Phase 2:** a counter testbench runs with each simulator found and its FST or VCD loads with the
  expected edges; a syntax error comes back with file and line; an endless testbench stops at the
  time limit; a dump over the cap stops cleanly. Tests skip when a simulator is missing, as the
  live ngspice tests do, so CI stays green without them.
- **Phase 3:** headless UI tests for the setup form, the error list jumping to a line, and lanes
  appearing for a loaded result.
- **Phase 4:** a generated symbol's pins match the header; an all-digital schematic netlists and
  runs.
- **Phase 5:** the generated netlist for a mixed design (converters, levels, staged files) is
  checked as text; one live run of a comparator into a counter gives the expected count; ERC
  catches each listed mistake.
- **Phase 6:** the Local Bridge refuses paths outside the project and keeps its limits.

## Risks
- **Simulator versions vary** between operating systems and package managers, and co-simulation
  needs recent ngspice and, for Icarus, a `libvvp` build that some packages leave out. Phase 0
  records what each platform ships, and the Environment card tells the user what is missing.
- **Windows** needs the most care: Verilator needs a C++ toolchain, and ngspice's co-simulation
  libraries have their own Windows names. Linux and macOS come first; Windows is checked in phase
  0 and supported where the tools allow.
- **Large waveform files:** a long digital run can write gigabytes. Limited dump scope, FST by
  default and the existing caps in Fero Wave keep this bounded.
- **The FST reader** is still undecided in FerroWave; until it lands, runs dump VCD.
- **X values at the boundary:** an `adc_bridge` input between its thresholds gives an unknown
  value, which Icarus keeps and Verilator turns into 0 or 1. The UI says which simulator a mixed
  run used, so a difference is not a surprise.

## Open questions for the user
Each has the default this plan assumes, in brackets.
1. **Default simulator:** Icarus Verilog by default with Verilator as the option for speed?
   [yes]
2. **SystemVerilog:** how much is needed? [whatever Icarus reads with `-g2012`; Verilator for
   more; sv2v as an optional pre-pass later]
3. **VHDL:** also before the release (GHDL or nvc), or after? [after]
4. **Editing:** a source tab with highlighting and error lines, or open the files in the user's own
   editor only? [the source tab, plus reload on change]
5. **Browser before the release:** Local Bridge only, with the WebAssembly study reported but not
   built? [yes]
6. **Untrusted code:** refuse system tasks that run commands unless the project is marked trusted?
   [yes]
7. **Converters:** generated and hidden, with hand-placed bridge symbols as an override, and inout
   pins refused at first? [yes]
8. **Logic levels:** one family per project by default, its supply taken from the PDK's core
   voltage (1.8 V on sky130, 1.2 V on IHP, 3.3 V on GF180)? [yes, editable per block]
9. **Testbenches:** Verilog testbenches only before the release, cocotb (Python) later? [yes]
10. **Milestone:** M11B, between M11 and M12, with all phases 0 to 7 before the release? [yes]
11. **Shipping simulators:** never bundled, found on the user's machine like ngspice? [yes]
