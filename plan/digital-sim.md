# Plan: digital and mixed-signal simulation (M11B)

Status: **plan only, nothing built.** Written 2026-12-13 at the user's request ("we need to
integrate end-to-end open-source Verilog simulation"), to be done before the public release
(M12). Every phase waits for the user's go. All open questions are answered (Decisions, at the end).

Decided by the user on 2026-12-13: VHDL is in scope before the release (question 3); a study of
building ngspice with its digital models for WebAssembly comes first, and the browser gets them
before the release if it turns out easy (question 5, study below: it is); converters between
analog and digital are added automatically, and the familiar industry methods work too (question
7). The plan places all of this before the release (question 10).

## The goal in one paragraph
A FerroSchem project can hold Verilog and VHDL sources and testbenches next to its schematics. The user
picks a top module or testbench and presses Run: FerroSchem checks the code, compiles and runs it
with an open-source Verilog or VHDL simulator, and opens the result in Fero Wave's logic lanes, with
buses, scopes and cursors. A Verilog module or VHDL entity can become a schematic symbol, and a
schematic that mixes transistors with such blocks simulates as one circuit: ngspice solves the
analog part, the HDL simulator runs the digital part in step with it, and FerroSchem puts the converters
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
4. **GHDL for VHDL, before the release** (the user's choice). GHDL is the VHDL simulator that
   ngspice can host (`ghnggen`, ngspice 44 and later; co-simulation needs GHDL's LLVM back end),
   and on its own it writes VCD and FST like the Verilog simulators. nvc (GPL-3.0-or-later) is a
   faster VHDL simulator that could be added later as a second VHDL runner. The design below keeps
   every simulator behind one trait, so each is a runner, not a redesign.
5. **Verilog and VHDL in one design.** The open-source simulators do not mix the two languages in
   one run. In a mixed-signal schematic they can still meet: each HDL block is its own co-simulated
   instance inside ngspice, so a Verilog block and a VHDL block on the same sheet talk through
   ngspice's digital nets. An all-digital run uses one language; a schematic that mixes them is
   simulated through ngspice, and FerroSchem says so.

## How it fits together

### Project: sources and runs
- `ferroschem.toml` gets a `[digital]` section, read into `ProjectConfig` (`crates/script`):
  ```toml
  [digital]
  simulator = "icarus"          # or "verilator"; VHDL files always use "ghdl"
  standard = "2005"             # "2001", "2005", "2012"
  vhdl_standard = "08"          # "93", "02", "08"
  sources = ["rtl/*.v", "rtl/*.vhd"]  # project-relative globs, bounded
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
- Verilog and VHDL files are project files like schematics: listed in the Browser, opened in a source tab,
  saved through the same `PlatformRequest` file path, and stored in IndexedDB on the web.
- A **run** is: the sources, a top module (usually a testbench), the simulator, the dump format
  and scope, a time limit, and an optional end time. Runs are kept in the project so the user can
  repeat one with a click.

### A new L1 crate: `crates/hdl`
Kept apart from `crates/sim`, which stays about SPICE. Layer L1, depends only on L0 (and on
`ferrowave` for results), and its parsing half builds for `wasm32-unknown-unknown`:
- **Module header reader:** module name, parameters, and ports with direction and width
  (`input [7:0] d`), in both ANSI and older styles; comments, `` `define `` and `` `include ``
  handled to the extent a header needs. For VHDL, the entity's generics and ports
  (`d : in std_logic_vector(7 downto 0)`), with `std_logic` and `std_logic_vector` mapped to
  single pins and buses. Bounded like the Verilog-A reader in
  `crates/sim/src/models/veriloga.rs` (file size, ports, parameter count, nesting). It reads
  headers only; the simulator is the judge of everything else.
- **Diagnostics reader:** turns each simulator's error and warning lines into `file`, `line`,
  `column`, `severity`, `message`, so the UI can list them and jump to the line.
- **Runners (desktop, CLI and `sim-bridge` only):** an `HdlBackend` trait, like `SimBackend`, with
  `IcarusBackend`, `VerilatorBackend` and `GhdlBackend`. Each one compiles and runs in a temporary folder with a
  time limit, argument lists (never a shell), capped logs, a cap on the size of the waveform file,
  and a compile cache keyed by a SHA-256 of the sources and options, as OpenVAF builds are cached
  today. The result is the waveform file's bytes, the log and the diagnostics.
- No L1 crate depends on another, as now: `crates/sim` learns to write the co-simulation lines
  from plain data (names, port lists, paths), and `crates/engine` joins the two.

### Engine commands
Every step is a command with a JSON schema, an `is_enabled` rule and a test:
- `hdl.sources.list`, `hdl.inspect` (a module's or entity's ports and parameters), `hdl.lint`
  (the simulator's own check: `iverilog -t null`, `verilator --lint-only` or `ghdl -s`).
- `hdl.sim.run` (compile and run a top module; the result loads through `wave.load`),
  `hdl.sim.cancel`, `hdl.sim.status`.
- `hdl.symbol.generate` (a `.fsym` from a module, see below).
- `sim.mixed.prepare` and the existing `sim.run` for co-simulation, so a mixed run is still "run
  the simulation" to the user.
- `ferroschem-cli hdl lint|sim|symbol` follows from these, and MCP and the Python SDK get them
  through the command list with no extra work.

### UI
- **Source tab** for `.v`, `.sv`, `.vhd` and `.vhdl` files: line numbers, syntax colours (the console's highlighter
  extended for Verilog and VHDL), find, and squiggles from the last lint or run. Clicking a message in the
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
  instance correctly (`vhdl_format=` for an entity, for the existing VHDL netlister). Make Symbol
  and the Symbol Editor work on it like any other symbol.
- **All-digital schematic:** a schematic of such blocks (and digital primitives) netlists to
  structural Verilog with the existing `netlist.verilog`, or to VHDL with `netlist.vhdl`; the run compiles that netlist together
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
  library; for VHDL through `ghnggen`, which builds a shared library with GHDL. The compiled files go into the compile cache and are staged into the run folder with
  the deck, as OSDI libraries are today.
- **Converters between analog and digital (the user asked for automatic insertion that also works
  the ways designers already know):**
  - *Logic families, as mixed-mode SPICE tools do it.* Every digital pin belongs to a logic family
    with its input thresholds, output levels, edge times, drive and the supply it follows. The
    family comes from the block, or the net, or the project default, and its supply can be tied to
    supply nets in the schematic (`vdd`, `vss`), so the levels track the supply.
  - *Automatic insertion at the boundary.* Where an analog net meets a digital pin, the netlister
    adds the right interface element: an `adc_bridge` where analog drives a digital input, a
    `dac_bridge` where a digital output drives an analog net, and a `bidi_bridge` (ngspice's
    bidirectional bridge, present in ngspice 47) on an inout pin. These are written into the
    netlist, not drawn, so the schematic stays as the designer drew it.
  - *Connect rules, in the style of the open Verilog-AMS standard.* Each port has a discipline
    (logic or electrical); a project table of connect rules picks the interface element by
    discipline, direction and family (for example one rule for the core supply and one for the
    I/O supply), and rules can be set per net, per instance or per pin by property. Designers who
    know connect modules and connect rules find the same ideas under the same names.
  - *Hand-placed bridges, as in xschem and ngspice netlists today.* A bridge symbol placed on a net
    by hand always wins over the generated one, so existing xschem designs with explicit
    `adc_bridge` and `dac_bridge` instances simulate unchanged.
  - *A report of what was inserted.* Every run lists the interface elements it added (net, pin,
    direction, family, element), the netlist preview shows them in their own section, and the
    canvas can mark boundary nets, so nothing inserted is hidden from the user.
- **Results:** the analog nodes come back in the `.raw` file as today. The digital nodes are
  written by ngspice's `eprvcd` command into a VCD file in the same run, and FerroSchem loads both
  into one dataset, so Fero Wave shows analog panes and logic lanes on one time axis.
  Probing a digital net on the schematic adds its lane.
- **Checks before running:** a digital pin left unconnected, a net driven by two outputs, a
  digital output tied to an analog source, a logic family missing for a block, and a boundary net
  that two connect rules both claim are reported by ERC before ngspice starts.
- **When co-simulation is not available** (an ngspice without XSPICE, an Icarus without
  `libvvp`), FerroSchem says what is missing and offers the one-way route: run the testbench
  alone, then turn chosen digital outputs into piecewise-linear voltage sources for the analog
  run. This also works in the browser once VCD files load there.

### In the browser
The browser's ngspice is built without XSPICE today. The user asked for a study first, and for the
digital models in the browser before the release if that turned out easy.

**Study result (2026-12-13): easy for ngspice's digital models, hard for Verilog and VHDL.**
A trial build of ngspice 47 with XSPICE, using the current Emscripten, worked after four changes
to the build, and a mixed test circuit ran under Node.js the way the web worker runs ngspice: a
sine wave through an `adc_bridge`, a flip-flop wired as a divide-by-two, and a `dac_bridge` into a
resistor. The flip-flop toggled on every rising input edge, the analog output switched between 0
and 1.8 V, and `eprvcd` wrote a correct VCD file of the digital nodes, unknown values included.
The four changes to `scripts/build-ngspice-wasm.sh`:
1. Configure with `--build` and `--host=wasm32-unknown-emscripten`, so ngspice builds its code
   model preprocessor (`cmpp`) for the build machine, and point the code-model makefile at that
   copy: as shipped it calls the WebAssembly copy, finds no files and builds empty libraries.
2. Link each code-model library (`digital.cm`, `analog.cm` and the rest) as an Emscripten side
   module (`-sSIDE_MODULE=1`); together they add about 0.5 MB.
3. Link ngspice itself as a main module that can load them (`-sMAIN_MODULE`, through `em++`
   because one device model is C++, and without the second copy of `dev.o` that libtool adds).
   The module grew to about 6.1 MB, 2.1 MB compressed; `-sMAIN_MODULE=2` with a list of the
   symbols the code models use should bring that down, or the code models can be linked in
   statically with a small registration patch instead of being loaded.
4. Leave out ngspice's Verilog and VHDL co-simulation folders, which build native shared
   libraries.
The worker then writes the code-model files into its in-memory file system and loads them with
`codemodel` before the deck, as the desktop does through `.spiceinit`. One fault was found: ngspice
crashed in `quit` after a run with code models loaded (the results were already written); the
worker stops without `quit` until this is fixed or reported upstream.

Verilog and VHDL inside the browser are a different matter. Hosting Icarus inside ngspice uses a
second thread for the Verilog side, and threads in a browser need cross-origin isolation, which
FerroSchem's web build avoids on purpose so it can be served from any host; Icarus itself would
also have to be built for WebAssembly as three programs that its driver normally starts one after
another. Verilator and GHDL need a native compiler at run time, which a browser does not have.

So, before the release:
1. **ngspice's digital models in the browser:** the build changes above, a test in the web suite,
   and the code models cached by the service worker like the rest of `./sim/`. Gate-level and
   bridge-based mixed-signal circuits, `eprvcd` results and the one-way route then work offline.
2. **Verilog and VHDL runs in the browser go through the Local Bridge** (`sim-bridge`), which gains
   endpoints for lint, digital runs and co-simulation, with the same limits as its SPICE endpoint.
   Editing sources, making symbols and opening `.vcd` and `.fst` files work without it.
3. **After the release, if wanted:** Icarus in the browser (built for WebAssembly, standalone runs
   first, co-simulation only if the threading question has an answer).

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
| 0 | ADR 0024 for the decisions below; check the simulators and ngspice on Linux, macOS and Windows (versions, `libvvp`, `d_cosim`, `ghnggen`, `bidi_bridge`, `eprvcd`); small test designs as fixtures | the user's answers |
| 1 | `crates/hdl`: Verilog module and VHDL entity header readers, diagnostics reader, `[digital]` in `ferroschem.toml` | 0 |
| 1B | ngspice's digital models in the browser: the four build changes, the worker loading code models, the `quit` fault, a web test | none; can run alongside 1 |
| 2 | Digital runs: `IcarusBackend`, `VerilatorBackend`, `GhdlBackend`, `hdl.*` commands, CLI | 1, and `wave.load` (FerroWave split step 9) |
| 3 | UI: Browser section, source tab, Digital setup, results in logic lanes | 2 |
| 4 | Digital blocks as symbols, all-digital schematics, descend into source | 2 |
| 5 | Mixed-signal co-simulation: `d_cosim` netlisting for Verilog and VHDL blocks, logic families, automatic insertion, connect rules, hand-placed bridges, the inserted-element report, merged results, ERC checks, the one-way fallback | 4 |
| 6 | Browser: Local Bridge endpoints for HDL lint, runs and co-simulation | 5, 1B |
| 7 | Validation pass on real open-source designs, as M10B did for SPICE, then fixes | 5 |

Phase 7 uses designs with something on both sides: ngspice's own `d_cosim` examples (an ADC, a
PWM, a 555), a successive-approximation ADC with its digital control in Verilog, a PLL with a
digital divider, and a small block on each of the three PDKs, gate-level with the PDK's standard
cell Verilog models where the PDK ships them. Each result is compared with running the same files
by hand from the command line.

## Phase 0: tool check (2026-12-13)
Run on Linux (Ubuntu 24.04, x86-64) in a clean container, with the test designs now in
`crates/hdl/tests/fixtures`. macOS and Windows still need the same check on the user's machines.

| Tool | Version | Standalone run | Co-simulation in ngspice |
|---|---|---|---|
| Icarus Verilog | 12.0 (package), 14 development build | counter gives 10; VCD and FST written | needs `libvvp`, which the package leaves out; a build with `--enable-libvvp` and ngspice 47's `ivlng` gives 10 |
| Verilator | 5.020 | `--binary --timing --trace` gives 10 | `vlnggen` with ngspice 42 and 47 gives 10 |
| GHDL | 4.1 (mcode, gcc and LLVM back ends) | counter gives 10; VCD and FST written | `ghnggen` builds only with the LLVM back end; the run then stops with "mismatched XSPICE/co-simulator input counts: 3/0", also on ngspice's own example, so GHDL 4.1 does not show the ports and a newer GHDL is needed |
| ngspice | 42 (package), 47 (built) | | `d_cosim`, `adc_bridge`, `dac_bridge`, `bidi_bridge` and `eprvcd` present in both; `ivlng` and `ghnggen` only in 43 and later |

What this changes:
- **Converters use one threshold by default.** With `in_low = 0.7` and `in_high = 1.1`, a slow
  clock passes through the unknown zone, so Icarus sees two rising edges per clock (0 to X, X to
  1) and counted 4 instead of 10. With `in_low = in_high` both simulators count 10. Logic
  families keep separate thresholds as an option.
- **A default `` `timescale ``.** Without one, Icarus in co-simulation counted 0. Runs supply
  `` `timescale 1ns/1ps `` when no source sets one.
- **The runner names the dump file.** Icarus writes FST data into whatever name `$dumpfile`
  gives, even `.vcd`, so the runner adds its own dump module and file name.
- **The third port list of `d_cosim` (inout) is required**, written as `null` when empty, and a
  bus maps most significant bit first.
- **Environment card checks**: Icarus with `libvvp` (look for `ivlng` next to the code models),
  ngspice 43 or later for Icarus and GHDL co-simulation, the GHDL back end (mcode cannot build
  co-simulation libraries), and the GHDL version. Ubuntu's LLVM build of GHDL 4.1 also fails to
  start because it looks for a differently named LLVM library.
- **Message formats**, captured in the fixtures: Icarus `file:line: error: ...`; Verilator
  `%Error: file:line:col: ...` and `%Warning-CODE: ...`; GHDL `file:line:col:error: ...` and,
  at run time, `file:line:col:@time:(report note): ...`.

## Phase 1B: browser build (2026-12-13)
- XSPICE builds for WebAssembly with code models as Emscripten side modules and ngspice as a
  `MAIN_MODULE=2` main module; the export list is read from the side modules' imports. Sizes:
  ngspice.wasm 5.0 MB (1.67 MB gzipped), code models 0.50 MB (0.15 MB gzipped), against 6.1 MB
  for the study's `MAIN_MODULE=1` build.
- The quit fault was an upstream ngspice bug, not a WebAssembly one: circuits parsed before a
  `codemodel` command keep device tables sized for the old count. The build patches `relink()`
  to grow them, and the worker loads libraries from `spinit` before any circuit exists.
- The worker loads only the libraries whose model types a deck uses, and returns
  `eprvcd ... > digital.vcd` as `vcdBytes`; phase 5 shows it.
- `verilog` and `vhdl` code models (bridges to native simulators) are left out of the browser
  build; phase 6's Local Bridge covers HDL in the browser.

## Phase 2: runners (2026-12-13)
- Runs supply their own dump module (`ferroschem_dump`), as a second root for Icarus and as a
  wrapper for Verilator, which takes one top. A testbench that calls `$dumpfile` itself keeps its
  file name under Icarus, so the runner takes the newest dump in the run folder and reads its
  format from its first bytes.
- Without a timescale, Icarus counts `#5` in seconds; runs pass `1ns/1ps` as the default.
- Trust is a parameter of each run, set by the user (`--trusted`), never by `ferroschem.toml`,
  so a downloaded project cannot mark itself as trusted.
- `hdl.sim.cancel` is a flag the host sets from another thread (`Session::hdl_cancel_flag`),
  not a command, because a run holds the engine until it ends.
- `hdl.*` commands other than `hdl.sim.status` are kept out of scripts, batches and the
  assistant, like `verify.*`.

## Phase 3: screens (2026-12-13)
- The source tab is the Digital panel in the `FullTab` place, not a new kind of document tab:
  document tabs are schematic sessions with an engine session and undo history, and the sources
  belong to the project. It shows in the tab strip beside the documents, can be docked or
  floated, and holds the open files as tabs of its own.
- The Digital setup (simulator, top module, dump format, end time, trust) sits in that tab above
  the source rather than in Simulation Setup, so it is next to the files it runs.
- The Run button in the top bar (and F5) runs the testbench when the Digital tab is in front, and
  the schematic's simulation otherwise.
- Message lines are underlined and tinted in the editor; there are no squiggles under single
  words, since most messages give a line and not a column range.
- The Browser lists the open sources once one is open or the project names some.
- A file changed on disk reloads when it has no unsaved edits; otherwise the edits stay and
  Reload from Disk appears.
- On the web, files open one at a time and save by download; Check and Run say they need the
  desktop app until phase 6 adds the Local Bridge.

## Phase 4: blocks (2026-12-13)
- Symbols are `type=hdl` with `hdl_module`, `hdl_language`, `hdl_sources` and `hdl_line`, and no
  `verilog_format` or `vhdl_format`: the netlisters already write a symbol with no format as an
  instance of the module named after the symbol file, which is what a block needs.
- A run with `schematic: true` stages the schematic's netlist as
  `ferroschem_netlist/<schematic>.v` (or `.vhd`) after the blocks' sources, reading those from
  the project folder when they are not open. A schematic with Verilog and VHDL blocks together is
  refused until phase 5.
- Make Symbol is in the Digital tab (a Block row), not in the Symbol Editor; the desktop saves
  into the project folder unless a symbol of that name is already known, when it asks where.
- Fixed in the netlisters on the way: automatic names of open bus nets were declared with their
  range (`wire [3:0] net1[3:0]`), and VHDL had no component declaration for `hdl` blocks. The
  staged VHDL netlist gets the standard library when the schematic names none.
- `ferroschem-cli hdl symbol` and `hdl lint|sim --schematic <file>`.

## Phase 5: co-simulation, first part (2026-12-13)
- Each block becomes one `d_cosim` instance whose model carries the placeholder
  `ferro-cosim:<module>`; the host builds the module and fills in the parameters. The runner
  refuses a placeholder left in and any `d_cosim` library it was not given for this run.
- Converters (`adc_bridge`, `dac_bridge`, `bidi_bridge`) are written only where a block pin meets
  an analog net. A net shared with a hand-placed XSPICE device stays digital, so a bridge drawn by
  hand wins. Bus bits get a plain alias through a zero-volt source, since brackets cannot stand
  inside XSPICE vectors. Levels come from `[digital.families]`, the block's `logic_family`
  property choosing one.
- Blocks are built by the host: Icarus first (decision 1), through `ivlng`, which needs ngspice 43
  or later; then Verilator through `vlnggen`; GHDL through `ghnggen` for VHDL. The machine here
  has ngspice 42 without `ivlng` or `ghnggen`, so only the Verilator route ran live; the Icarus and
  GHDL routes are checked by their support tests and wait for phase 7 on a newer ngspice.
- The digital nodes are captured with `eprvcd` in the same run and merged into the run's time
  plot under the names the user drew. Corners build once. The CLI and the desktop run mixed
  designs; the web build refuses them until phase 6.
- The symbol's pins must follow the module header's order, since `d_cosim` connects by position.
- Still to do in phase 5: ERC checks before the run, connect rules, the inserted-element report
  in the netlist preview and on the canvas, and the one-way fallback.

## Phase 5: co-simulation, second part (2026-12-14)
- Connect rules (`[[digital.connect_rules]]`: name, family, net patterns, direction) choose a
  converter's family per net; the instance property `connect_rule` names one directly. Each
  converter in the report says which rule chose it.
- Checks before the run, as netlist warnings: an open block input, a block output on a net with a
  voltage source, an unknown rule, two rules claiming one net, an undefined family.
- The Icarus and GHDL routes now ran live on ngspice 47 built for the study, beside the Verilator
  route on the system ngspice 42. The Icarus counter counts. The GHDL build needs the LLVM code
  generator (`ghdl-llvm`) and `clang`; FerroSchem finds it, aliases it as `ghdl` for `ghnggen`
  through a wrapper script, keeps the `ghdlng.vpi` helper and passes it in `lib_args`.
- On this machine the VHDL block builds and runs, but its outputs never change, and ngspice's own
  555 GHDL example behaves the same while its Verilator twin works, so this is the environment.
  The live test checks that the VHDL block runs and returns traces; the counting check for VHDL
  moves to phase 7 on another machine.
- A captured deck writes its own `.raw` (`write` after `run`) and ngspice runs without `-r`, since
  both together run the circuit twice and a GHDL block hangs on the second start.
- Left for later: the inserted-element report in the netlist preview and on the canvas (the report
  is already in `sim.prepare`), and the one-way fallback (run the testbench, turn the digital
  outputs into PWL sources) for setups that cannot co-simulate. Both are tracked in STATUS.md.

## Phase 6: HDL in the browser (2026-12-14)
- The Local Bridge (`ferroschem-cli sim-bridge`) checks and runs HDL at `POST /v1/hdl/lint` and
  `/v1/hdl/run` with the `HdlRequest` the engine prepared, and builds blocks for `/v1/sim/run`
  when the body carries `cosim` (jobs and digital nodes) through the same `build_cosim_deck` the
  desktop uses. Waveform bytes travel as base64.
- Limits: origin allowlist, token and one job at a time as before; project-relative paths only;
  code that runs commands only with `--trust-hdl` (decision 6); the bridge's time limit wins; at
  most 64 blocks and 4096 digital nodes; 16 MiB of sources on top of the SPICE body limit.
- `/health` and the `--json` start line list each simulator's version and whether it can build
  blocks, worked out once at start.
- Browser: Check and Run in the Digital panel are live only when the Local Bridge is chosen and
  has a token; mixed runs go to the bridge with their plan; the in-browser ngspice keeps its
  digital models from phase 1B but refuses Verilog and VHDL blocks with a message naming the
  bridge.
- Not checked by hand: the web build in a real browser against a running bridge.

## Phase 7: validation (2026-12-14)
- Our own designs stand in for ngspice's examples: a SAR ADC (6-bit register, R-2R ladder,
  comparator), a PWM into an RC filter, a relaxation oscillator built on an SR latch (the 555's
  job) and a PLL with a digital divider and phase detector. Each runs through FerroSchem and by
  hand (ngspice's `vlnggen`, or `iverilog` with `ivlng`, and a hand-written deck), in
  `crates/engine/tests/cosim_validation.rs`.
- Results: all four agree both ways with Icarus on ngspice 47 and with Verilator on ngspice 42
  (SAR within 1 mV, PWM within 2 mV and 0.45 V, oscillator 7.3917 µs, PLL 20 edges and 0.503 V).
- Found and fixed: Verilator binds `d_cosim` ports in the order of its generated headers
  (`inputs.h`, `outputs.h`, `inouts.h`), not declaration order; `pll_digital`'s outputs came out
  `fb, up, dn`. The build keeps the order beside the library, the netlister notes each block's
  ports in a comment, and the session reorders the block line. Icarus and GHDL bind in
  declaration order.
- Learned on the hand route: Icarus needs a default time unit (FerroSchem supplies 1 ns), and
  `ngspice -b -r` with `.tran` runs a deck twice, so run and write from a control section.
- The converter report: a list per sheet in the netlist, `cosim` in the `netlist.spice` answer,
  a count and Mark on canvas in the Netlist Preview, `net.highlight.boundary`.
- The one-way route: `one_way_deck` turns each converter on a block output into a PWL source with
  the family's levels and edge times and leaves the blocks and converters out; inout pins are
  refused. The waveform is the last testbench run, else the loaded results. The PWM design
  replayed this way settles at 0.4496 V.
- Still open: the VHDL counting check on another machine, a gate-level block per PDK, and checks
  by hand in the desktop app and the web build.

## Tests
Few and meaningful, as `AGENTS.md` asks:
- **Phase 1:** Verilog headers in both port styles, VHDL entities with vectors and generics, parameters, buses, `` `include `` within the caps;
  cut-off and oversized files give errors, not crashes; diagnostics from both simulators parse.
- **Phase 1B:** the test circuit from the study runs in the web worker and its VCD loads.
- **Phase 2:** a counter testbench (in Verilog, and in VHDL) runs with each simulator found and its FST or VCD loads with the
  expected edges; a syntax error comes back with file and line; an endless testbench stops at the
  time limit; a dump over the cap stops cleanly. Tests skip when a simulator is missing, as the
  live ngspice tests do, so CI stays green without them.
- **Phase 3:** headless UI tests for the setup form, the error list jumping to a line, and lanes
  appearing for a loaded result.
- **Phase 4:** a generated symbol's pins match the header; an all-digital schematic netlists and
  runs.
- **Phase 5:** the generated netlist for a mixed design (converters, levels, connect rules,
  staged files) is checked as text; a hand-placed bridge replaces the generated one; an inout pin
  gets a `bidi_bridge`; one live run of a comparator into a counter gives the expected count, with
  the counter once in Verilog and once in VHDL; ERC catches each listed mistake.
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

## Decisions (all questions answered by the user, 2026-12-13)
The user chose the plan's defaults for every question not answered above:
1. **Default simulator:** Icarus Verilog by default, Verilator as the option for speed.
2. **SystemVerilog:** whatever Icarus reads with `-g2012`; Verilator for more; sv2v as an optional
   pre-pass later.
3. **VHDL:** before the release, with GHDL.
4. **Editing:** a source tab with highlighting and error lines, plus reload when a file changes on
   disk.
5. **Browser:** ngspice's digital models in the browser before the release (the study above);
   Verilog and VHDL runs through the Local Bridge.
6. **Untrusted code:** system tasks that run commands are refused unless the project is marked
   trusted.
7. **Converters:** inserted automatically from logic families, with connect rules, hand-placed
   bridges as overrides, `bidi_bridge` on inout pins, and a report of what was inserted.
8. **Logic levels:** one family per project by default, its supply taken from the PDK's core
   voltage (1.8 V on sky130, 1.2 V on IHP, 3.3 V on GF180), editable per block.
9. **Testbenches:** Verilog and VHDL testbenches before the release, cocotb (Python) later.
10. **Milestone:** M11B, all phases before the release.
11. **Shipping simulators:** never bundled; found on the user's machine like ngspice.

Next: phase 0 (ADR 0024 records these decisions) and phase 1B, on the user's go.
