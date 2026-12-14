# Chapter 84: XSPICE Code Models in WebAssembly

Code: `scripts/build-ngspice-wasm.sh`, `scripts/ngspice-wasm-exports.cjs`,
`scripts/ngspice-wasm-worker-test.cjs`, `apps/ferroschem-web/sim/ngspice_worker.js`,
`xtask/src/web.rs`, `xtask/src/ngspice_wasm.rs`.
Decision: [ADR 0024](../../plan/adr/0024-digital-and-mixed-signal-simulation.md).
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phase 1B.

ngspice's digital gates, flip-flops, bridges and lookup tables are **code models**: plug-ins
written in C plus a small interface file, built into shared libraries (`digital.cm`,
`analog.cm`, ...) that ngspice loads with the `codemodel` command. The desktop gets them from the
system's ngspice. The browser build used to turn them off (`--disable-xspice`), so a mixed-signal
deck could only run on the desktop. Phase 1B builds them for the browser. Chapter 43 explains the
worker and its in-memory file system; this chapter is about what changed to load plug-ins there.

## 1. A main module and side modules

WebAssembly has no `dlopen` of its own, but Emscripten can link a **main module** that knows how
to load **side modules** at run time. The build links ngspice with `-sMAIN_MODULE=2`, and each
code model library with `-shared -sSIDE_MODULE=1`. A side module is a `.wasm` file with a
different name; ngspice opens `/usr/local/lib/ngspice/digital.cm` from the in-memory file system
exactly as it would on Linux.

`MAIN_MODULE=1` would export every symbol in ngspice so any side module could call it, which
roughly doubles the size. `MAIN_MODULE=2` exports only what the linker is told, so the build has
to work out the list. `ngspice-wasm-exports.cjs` reads each side module's import section with
`WebAssembly.Module.imports`, keeps the functions and globals it needs from `env`, `GOT.mem` and
`GOT.func`, drops what the module defines itself and what the linker always provides
(`memory`, `__stack_pointer`, `__indirect_function_table`, ...), and writes
`main-exports.json` for `-sEXPORTED_FUNCTIONS=@main-exports.json`. The result:

| Piece | Size | Gzipped |
|---|---|---|
| `ngspice.wasm` with XSPICE | 5.0 MB | 1.67 MB |
| seven code model libraries | 0.50 MB | 0.15 MB |
| study build with `MAIN_MODULE=1` | 6.1 MB | |

`-sNO_DYNAMIC_EXECUTION=1` still works with dynamic linking, so the page keeps its content
security policy without `unsafe-eval`.

## 2. Cross-building the interface compiler

Each code model starts as an `ifspec.ifs` and `cfunc.mod`, turned into C by `cmpp`, a tool built
during the ngspice build. When `cmpp` is compiled to WebAssembly it cannot run on the build
machine. Configure therefore gets both `--build` (from `config.guess`) and
`--host=wasm32-unknown-emscripten`: autoconf then compiles `cmpp` with the host's own C compiler
into `src/xspice/cmpp/build/cmpp`, and the script points the code model makefile at that copy.

Three more edits to generated files, each checked so a changed ngspice release fails loudly
instead of building something different:

- an override appended to `src/xspice/icm/makedefs` sets the side module link flags;
- the `verilog` and `vhdl` subfolders leave `SUBDIRS` (they bridge to native simulators that the
  browser does not have);
- `make` runs with `CCLD=em++`, because one device model (HICUM) is C++ and needs its runtime.

The script stages the libraries in `codemodels/` with an index, `codemodels.json`, that maps each
library to the model type names in its interface files (`"digital": ["d_and", "d_dff", ...]`).
`cargo xtask web` copies that folder to `sim/codemodels/` and adds it to the cache hash; the
service worker precaches it as optional files.

## 3. The crash on quit

The first build ran a flip-flop deck and then crashed in `free()` when ngspice quit. The debug
build (`--profiling-funcs`) gave the stack: `com_quit`, `CKTdestroy`, `GENmodelFree`. The cause is
ordinary C, not WebAssembly. A circuit sizes its per-device tables (`CKThead`, the statistics
arrays) with the device count at the time it is parsed. Loading a code model after that adds
devices, and `CKTdestroy` then walks the new, longer count and frees a pointer read past the end
of the old table.

Two fixes, belt and braces:

1. The worker writes the `codemodel` lines into `spinit`, so libraries load before any circuit
   exists. This path never crashed.
2. The build script patches `relink()` in `src/spicelib/devices/dev.c` (marked
   `FERROSCHEM-WASM`, applied once) to grow every loaded circuit's tables when the device count
   rises. A deck that loads a library in its own `.control` block now quits with code 0 too.

## 4. Load only what the deck uses

A typical deck needs one library, not seven. `neededCodeModels` in the worker scans the deck and
its model files for `.model name type` lines and for `POLY(` in E, F, G and H elements, looks the
types up in `codemodels.json`, and fetches only those libraries (cached for the worker's life,
each capped at 16 MiB). If the index cannot be fetched, the run goes ahead with no code models,
and ngspice's own error names the unknown model.

Event-driven nodes do not go into the `.raw` file. A deck that writes them with
`eprvcd node ... > digital.vcd` gets the file back as `vcdBytes` (capped at 64 MiB) beside
`rawBytes`; phase 5 shows it in the waveform viewer.

## 5. Testing it

`cargo xtask ngspice-wasm` runs two checks after a build. The first is the analog smoke test from
chapter 43. The second, when the build has code models, runs `ngspice-wasm-worker-test.cjs`: it
loads the real `ngspice_worker.js` in a Node `vm` context with `self`, `fetch` and
`importScripts` shims pointed at the build folder, then runs

- a sine wave through an analog-to-digital bridge into a divide-by-two flip-flop and back out
  through a digital-to-analog bridge, checking the `.raw` header, that `q` toggles in the VCD, and
  that only `digital.cm` was fetched;
- a plain RC deck, checking that no library was fetched and no VCD came back.

Testing the worker itself, rather than a copy of its logic, is the point: the deck scan, the
`spinit` order and the VCD read are what broke during this phase.
