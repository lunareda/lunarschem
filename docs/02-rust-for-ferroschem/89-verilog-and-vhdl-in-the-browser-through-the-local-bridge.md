# Chapter 89: Verilog and VHDL in the Browser Through the Local Bridge

Code: `apps/ferroschem-cli/src/simulate/sim_bridge_hdl.rs`, `apps/ferroschem-cli/src/simulate/sim_bridge.rs`,
`apps/ferroschem-web/src/sim/sim_web/hdl.rs`, `apps/ferroschem-web/src/sim/sim_web_wasm/hdl.rs`,
`apps/ferroschem-web/src/commands/bridge.rs`.
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phase 6.

The browser can read Verilog and VHDL, make symbols from them and show their waveforms, but it
has no compilers, so it cannot run Icarus Verilog, Verilator or GHDL. Chapter 43 gave the web
build a way out for SPICE: the Local Bridge, `ferroschem-cli sim-bridge`, a small HTTP server on
the user's own machine that runs ngspice there. This chapter teaches the same bridge to check and
run HDL, and to build the blocks of a mixed analog and digital run (chapter 88).

## 1. Three new jobs for one bridge

| Route | Body | Answer |
|---|---|---|
| `POST /v1/hdl/lint` | `{ "request": HdlRequest }` | the run's output: `ok`, `log`, `diagnostics`, ... |
| `POST /v1/hdl/run` | `{ "request": HdlRequest }` | the same, with the waveform as `dump_base64` |
| `POST /v1/sim/run` | the SPICE body, plus `cosim: { jobs, digital_nodes }` | `.raw` as before, the build log at the top of `log`, and `digital_vcd_base64` |
| `GET /health` | | adds `hdl`: each simulator's version and whether it can build blocks |

`HdlRequest` and `CosimJob` already serialize, since the desktop sends the same values to its
worker thread, so the browser sends exactly what `Session::hdl_prepare` and `sim.prepare` made.
`HdlOutput` skips its waveform bytes when serialized, which is why the bridge adds them as
base64 under their own key.

`HdlBridge` holds the simulators (`native_backends()`), the `--trust-hdl` flag and the bridge's
time limit. Block building reuses `ferroschem_engine::build_cosim_deck`, the function the desktop
calls, so a design runs the same way in both places.

## 2. Keeping its limits

The bridge runs code from a web page, so it is careful in the same ways as its SPICE route:

- Only a page from an allowed origin with the bridge's 256-bit token gets in, and one job runs
  at a time (429 for the next).
- Files arrive as text with project-relative paths and are staged in a fresh run folder.
  `HdlRequest::validate()` refuses absolute paths, `..`, drive letters and backslashes, and caps
  the file count and size, so nothing outside the run folder is read (400).
- Code that runs commands is refused unless the bridge was started with `--trust-hdl`. A page
  that sets `trusted: true` itself gets a 400 that names the flag: the choice stays with the
  person who started the bridge.
- Every run gets the bridge's `--timeout`, whatever the page asks for.
- A mixed run may build at most 64 blocks and capture 4096 digital nodes (413); each block's
  sources go through the same checks before anything is compiled. The finished deck then meets
  chapter 88's rule: ngspice may load only the libraries built for this run.
- The request body may now be larger (16 MiB of sources on top of the SPICE limits), and the
  browser refuses any waveform it gets back over 64 MiB, like a `.raw` file.

## 3. The browser side

`WebSimHost::bridge_ready()` says whether the Local Bridge is chosen, its address allowed and
its token set. Each frame `pump_events` passes that to `set_digital_runs_available`, so the
Digital panel's Check and Run buttons are live exactly when they can work, and otherwise the
panel says how to start the bridge.

- `PlatformRequest::RunHdl` goes to `dispatch_hdl`, which sends `WebSimAction::RunBridgeHdl`;
  the answer comes back as `WebSimEvent::HdlFinished` and reaches `deliver_hdl_result`, the same
  call the desktop makes. `parse_bridge_hdl_output` decodes it and is tested on the host.
- `PlatformRequest::CancelHdl` marks the run cancelled, so a late answer is dropped.
- `PlatformRequest::RunSimulation` with a `cosim` plan goes to `dispatch_run_with_blocks`. With
  the Local Bridge the plan travels as JSON beside the deck, and the digital waveform comes back
  into `SimDelivery::digital_vcd`, which chapter 88 merges into the time plot. With the in-browser
  ngspice the run is refused with a message that says to use the bridge: that ngspice has the
  digital models and converters, but no way to compile a Verilog or VHDL block.

## 4. Tests

- `apps/ferroschem-cli/src/simulate/sim_bridge_hdl/tests.rs`: paths outside the project and bad
  bodies are refused; code that runs commands needs `--trust-hdl`; the bridge's time limit caps
  every run; too many blocks are refused and no blocks leave the deck alone; a live check and
  run through Icarus with the waveform in base64 (skips without Icarus).
- `apps/ferroschem-cli/tests/sim_cli.rs`: a live bridge builds a Verilog counter block inside an
  analog deck and returns its VCD, and refuses a block whose source sits outside the project
  (skips without ngspice or a simulator that builds blocks).
- `apps/ferroschem-web/tests/hdl_web.rs`: blocks go to the bridge with their plan and the
  in-browser ngspice refuses them; digital runs need a ready bridge, are sent with the token
  kept out of debug output and come back to the panel; a stopped run ignores the late answer;
  the answer's waveform is decoded and bad base64 is refused.
