# ADR 0020: Layout reader and verification crates

Status: Proposed (2026-12-13). Details ADR 0010, section 3.

## Context
M11 reads layouts and runs Magic, KLayout and Netgen. ADR 0010 left the crate for the tool runs open
(`crates/sim`, a new crate or the engine). The UI is being rebuilt on another branch at the same time.

## Decision
1. **`crates/layout-view` at L0**, with no `ferroschem-*` dependency: GDSII, `.mag` and `.lyrdb` readers
   and a display list. Like `waveform`, it can move to a repository of its own.
2. **`crates/verify` at L1** for DRC, LVS and extraction: building each run, the trait that runs a tool, and
   parsing the reports. `crates/sim` stays about simulation.
3. **Tools run behind a trait.** The native runner exists on desktop and CLI only. The readers and report
   parsers compile for `wasm32`; in the browser a run goes through `sim-bridge`, added later.
4. **Runs are isolated:** an empty temporary folder, the PDK's set-up file, a time limit, and no start-up
   files from the design's folder. Nothing is written next to the design or into the PDK: Magic puts its
   `.ext` files beside each cell it extracts unless it is told otherwise (seen on 2026-12-13).
5. **Three outcomes:** clean, violations or mismatch, and "did not finish". A missing or unreadable report
   is always the third, never clean. This is needed because the tools fail quietly: Magic reports no errors
   for a cell that does not exist and reads a GDSII file that is cut short; Netgen always exits with 0 and
   prints "Circuits match uniquely." above "Property errors were found.".
6. **Everything is a command** (`layout.*`, `verify.*`). The UI comes later and only calls these.
7. **Two ways to compare (2026-12-13).** `verify.lvs.run` takes `tool`: `netgen` (the default, with Magic)
   or `klayout`, the PDK's own deck. Both fill the same report. Netgen stays the default because it reads
   `.mag` files and takes cells apart that KLayout compares one by one. KLayout is there for devices Magic
   does not extract. A KLayout match needs the exit code, the deck's closing words and every pair of the
   report to agree; a cell without contents is never a match, as KLayout drops it without a word.
8. **We may add to a PDK's Netgen set-up, never change it.** For IHP a set-up of ours loads the PDK's and then
   leaves out `mm_ok`, a flag for the simulator that no layout can hold.

## Consequences
- Steps 1 to 4 can be built and stress-tested through the CLI with almost no overlap with the UI branch.
- Two new crates join the `cargo xtask layers` list.
