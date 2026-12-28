# ADR 0024: Digital and mixed-signal simulation

Status: Accepted (2026-12-13). Plan: `plan/digital-sim.md`, kept on the `plan/digital-sim` branch (milestone M11B).

## Context
FerroSchem simulates analog circuits with ngspice and can already write Verilog and VHDL netlists
from a schematic, and Fero Wave can already draw logic lanes and buses. Nothing runs Verilog or
VHDL, and a schematic that mixes transistors with digital blocks cannot be simulated as one
circuit. The user asked for end-to-end open-source Verilog and mixed-signal simulation before the
public release (M12), and answered the plan's eleven questions on 2026-12-13.

## Decision
1. **Simulators.** Icarus Verilog is the default Verilog simulator; Verilator is the option for
   large designs and long runs; GHDL runs VHDL. ngspice's own XSPICE digital models stay for
   gate-level glue logic and are what the generated converters are made of.
2. **SystemVerilog.** What Icarus reads with `-g2012`, and Verilator for more. A conversion
   pre-pass (sv2v) may come later.
3. **VHDL before the release**, with GHDL. A design that mixes Verilog and VHDL runs only through
   ngspice, each block its own co-simulated instance.
4. **Editing.** A plain source tab with highlighting, find, line numbers and error lines, and a
   reload when a file changes on disk. No language server.
5. **Browser.** ngspice's digital models (XSPICE) are built into the WebAssembly ngspice before
   the release. Verilog and VHDL runs in the browser go through the Local Bridge (`sim-bridge`).
6. **Untrusted code.** A run whose sources call a system task that runs commands is refused unless
   the project is marked trusted, and the refusal names the file and line.
7. **Converters between analog and digital.** Inserted automatically from logic families where an
   analog net meets a digital pin (`adc_bridge` into a digital input, `dac_bridge` out of a digital
   output, `bidi_bridge` on an inout pin). Connect rules in the style of the open Verilog-AMS
   standard choose the element by discipline, direction and family. A bridge placed by hand
   always wins. Each run reports every element it inserted.
8. **Logic levels.** One logic family per project by default, its supply taken from the PDK's core
   voltage (1.8 V on sky130, 1.2 V on IHP, 3.3 V on GF180), editable per block.
9. **Testbenches.** Verilog and VHDL testbenches before the release; Python testbenches (cocotb)
   later.
10. **Milestone.** M11B, between M11 and M12; all phases before the release.
11. **Shipping.** Simulators are never bundled with FerroSchem. They are found on `PATH` or at
    paths set in Preferences, like ngspice, OpenVAF, Magic and KLayout. The ngspice built for the
    browser is the one exception that already exists (ADR 0009); it gains XSPICE and stays
    BSD-3-Clause.

## How it is built
- **A new L1 crate, `crates/hdl`.** It reads Verilog module headers and VHDL entity headers,
  reads each simulator's error lines into file, line, column, severity and message, and holds the
  runners behind an `HdlBackend` trait (`IcarusBackend`, `VerilatorBackend`, `GhdlBackend`). The
  readers build for `wasm32-unknown-unknown`; the runners are native only. `crates/sim` stays about
  SPICE and learns to write the co-simulation lines from plain data; `crates/engine` joins the two.
- **Runs are sandboxed like scripts.** A fresh temporary folder, argument lists (never a shell), a
  time limit, capped logs and a capped waveform file, source paths inside the project or an
  allowed library folder, and a compile cache keyed by a SHA-256 of the sources and options.
- **Results** come back as a VCD or FST file and load into Fero Wave through `wave.load`.
- **Co-simulation** uses ngspice's `d_cosim` model with ngspice as the master. The digital nodes
  come back through `eprvcd` in the same run and join the `.raw` data on one time axis.
- **Every step is an engine command** (`hdl.*`, `sim.mixed.prepare`), so the CLI, MCP, the Python
  SDK and agents can do all of it.

## Consequences
- What works depends on the versions the user has installed; the phase 0 tool check in the plan
  records what each route needs, and the Home page's Environment card says what is missing.
- Co-simulation with Icarus needs a build of Icarus that installs `libvvp` and an ngspice that
  ships the `ivlng` library; where either is missing, FerroSchem offers Verilator or the one-way
  route (run the testbench, then drive the analog run from its results).
- The WebAssembly ngspice grows by the code-model libraries and the dynamic loading support.
- FerroSchem's licence is unaffected: the simulators run as separate programs.
- From the phase 0 tool check: generated converters use one threshold by default, runs supply a
  default `` `timescale ``, and VHDL co-simulation needs a GHDL newer than 4.1 built with the
  LLVM back end.
- From phase 2: whether a run may run commands or reach outside its folder is the user's choice
  for that run, never the project's; `hdl.*` commands that read or run sources stay out of
  scripts, batches and the built-in assistant; and stopping a run is a flag the host sets, since
  the engine runs one command at a time.
- From the tests of 0.0.2: several blocks in one run. ngspice needs a number of its own (`irreversible`) for every `d_cosim` model,
  or it crashes; `verilator_shim.cpp` keeps the last outputs in one place per loaded library, so two blocks that share a library both
  come out wrong with no error; and ngspice loads libraries with their names open to each other, so on Linux the second Verilog block
  ran the first one's code. So every block always gets its own model line, number and copy of the library, and on Linux the library
  shows only `Cosim_setup`. `libvvp` (Icarus) runs one simulation per program, and copies of it do not change that; two GHDL blocks
  never change their outputs. Those circuits are refused before the run. A case that is not known to be right is refused, never run
  with a warning.
