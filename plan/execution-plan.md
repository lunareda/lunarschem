# Execution plan

| Milestone | Goal | Proof |
|---|---|---|
| M0 | Workspace scaffold, AGENTS.md, layer check, CI | tests + `cargo xtask layers` green |
| M1 | `.sch`/`.sym` parser and writer | xschem_library files round-trip |
| M2 | Read-only viewer: `L1 render` (SVG/PNG), modern CAD-style `ui-egui`, desktop + early `web` | opens real designs on desktop & wasm browser; headless PNG/SVG + live UI verified |
| M3 | Connectivity + SPICE netlister | output matches xschem on sample designs |
| M4 | Editing commands, undo/redo, selection | every edit is a command with tests |
| M5 | CLI + MCP server + control channel | agent can open, edit, netlist, verify |
| M6 | Built-in assistant panel; review-before-apply | edits grouped, reviewable, undoable |
| M7 | Full Web IDE (wasm): editing, offline storage/PWA | full viewer + editor in the browser |
| M8 | ngspice integration, waveform viewer, component library | edit → simulate → inspect loop (Phase 6 validation folds into M10B after M9) |
| M9 | Scripting layer (`crates/script`: Tcl + Lua), Python SDK, PDK `.spiceinit`/OSDI, compiled & behavioral custom components | `xschemrc` + `tcleval` + Lua macros + Python SDK + Verilog-A/OSDI + `B`-source blocks verified |
| M10 | Power-user `xschem` parity (M10A) + Real-PDK & large-circuit break-debug-fix loop (M10B) | 100% clean netlist diff vs `xschem` & live `ngspice` across Sky130A, IHP SG13G2, GF180MCU D + Symbol Editor + Verilog/VHDL + scale |
| M11 | Magic, KLayout, Netgen DRC/LVS/PEX & read-only GDS/Magic layout cross-probe viewer | DRC/LVS mismatches cross-probe schematic ↔ layout; PEX pre/post waveform overlay |
| M11B | Digital and mixed-signal simulation (plan (`plan/digital-sim.md` on the `plan/digital-sim` branch)): Verilog and VHDL sources and testbenches, Icarus Verilog, Verilator and GHDL runs, HDL blocks as symbols, ngspice co-simulation, digital models in the browser | a testbench and a mixed analog-digital schematic run end to end, results in Fero Wave |
| M12 | Major UI polish, packaging & v0.1 public release gate | Desktop + CLI + MCP + Web PWA live QA & full 3-PDK signoff gate green |

## Autonomous operation
Pick the next task from `STATUS.md`, do it, run the checks in `AGENTS.md`, update `STATUS.md`.
Ask the owner only for: license/name changes, new heavy dependencies, scripting-language choice,
anything touching user data safety.
