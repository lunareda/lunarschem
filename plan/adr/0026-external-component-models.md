# ADR 0026: External component models and a starter library

Status: Accepted (2026-12-14). Part 2 of the external library plan.

## Context
Board designs and mixed designs need general parts (op-amps, diodes, transistors, power
transistors, regulators, voltage references) that no PDK carries. Their SPICE models come from
the parts' makers and from open collections. They are written for many simulators, often use
syntax ngspice does not read, and are someone else's text that ends up inside the user's run.
FerroSchem also needs a few such parts that work out of the box, in the desktop app and on the
web, without a download.

## Decision
1. **Pure text work in `crates/sim/src/extmodel/`.** Reading, safety checks, conversions, pin
   guesses, symbols, licenses, PDK mixing and test circuits are plain text functions that build
   for `wasm32`. Nothing there runs, loads or fetches anything.
2. **Safety filter.** A model file may not hold `.control` blocks, shell commands, code loading or
   includes that leave the model's folder. Each refusal names its line. Encrypted bodies are
   reported as unusable. Zip bundles are read in memory under limits (no path escapes, nested or
   encrypted entries, zip bombs).
3. **Conversions happen once, at import.** Each rewrite is exact (applied without asking),
   approximate (applied only when the user approves its code) or refused. The original text is
   never changed. Simulator-wide compatibility modes are not used, since they would apply to PDK
   models in the same run.
4. **A test circuit per part kind.** `model.validate` builds a small deck for one model (follower
   for an op-amp, forward sweep for a diode, transfer sweep for a transistor, load step for a
   regulator, line sweep for a reference, ramp for a comparator) and judges the waveforms. A
   failed check names its likely cause (missing model, a node left open, a convergence problem).
   Desktop uses the installed ngspice in an empty run folder; the web uses its WebAssembly
   ngspice. Async hosts run the deck themselves and call `model.validate.judge`. When the desktop
   has no ngspice, the dialog says so and shows how to install it for that system
   (`ferroschem_sim::install_guide`) instead of a bare error; the model can still be imported
   untested. Shipping ngspice inside the macOS and Windows installers, with a path set in
   Preferences or the workspace still winning over the shipped copy, is left for a later release.
5. **Symbols carry the model text.** A `.subckt` gets its own symbol with the definition in
   `spice_sym_def`; a `.model` card reuses the built-in primitive symbol with the card in
   `device_model`. Both sit between board-model markers that PDK corner switching leaves alone,
   so a netlist is self-contained and runs on the web.
6. **Review before apply.** `model.import` previews by default and is a reviewed command for the
   assistant. Applying it records where the file came from (address, final address, time, who
   asked), the file's license class and the conversions applied. Imported parts form the
   `downloaded` library, kept by the host and loaded again at start-up; `model.list` and
   `model.remove` manage it.
7. **Licenses.** A file is open, under its maker's terms, or unknown. Only open files may be
   bundled, kept in the test suite or committed; the others stay on the user's machine.
8. **Starter library.** `crates/engine/assets/starter/starter.lib` holds FerroSchem's own general
   models (four diodes, two small transistors, three MOSFETs, four op-amp macro models, two
   regulators, one shunt reference), with parameters chosen from typical public data sheet values.
   Its symbols are built at start-up from that one file with the same code as an import, and appear
   as the `starter` library. Reference circuits in `crates/engine/tests/starter_library.rs` check
   them against data sheet numbers.

## Consequences
- Imported and starter parts netlist the same way and need no files beside the design.
- Model files from many sources work without a global compatibility switch; the cost is a
  conversion table to maintain and a review step for approximate changes.
- Files whose terms forbid sharing are never shipped; tests that need them build small open
  stand-ins instead.
- Still open: shipping ngspice with the desktop installers (above), following `.include` and
  `.lib` lines into the model's folder or the project, and the workspace layout for third-party
  models (`models/third-party/`, lock file, fetch and verify).
