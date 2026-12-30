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
| M11B | Digital and mixed-signal simulation (plan (`plan/digital-sim.md` on the `plan/digital-sim` branch)): Verilog and VHDL sources and testbenches, Icarus Verilog, Verilator and GHDL runs, HDL blocks as symbols, ngspice co-simulation, digital models in the browser | a testbench and a mixed analog-digital schematic run end to end, results in LunarWave |
| M12 | Major UI polish, packaging & v0.1 public release gate | Desktop + CLI + MCP + Web PWA live QA & full 3-PDK signoff gate green |
| M13 | Complete real circuit projects across LunarSchem, LunarWave and LunarLayout | Clean-environment end-to-end checks pass with no critical failures |
| M14 | Explore device operating points, specifications and trade-offs interactively | Reproducible operating-point, corner and specification comparisons |
| M15 | Generate and revise constrained layouts from schematic parameters | Parameterized constrained layouts pass DRC, LVS and extraction |
| M16 | Build a reproducible benchmark and conventional optimizer | Reproducible multi-brief benchmark and conventional search baseline |
| M17 | Train local models to suggest sizing and compensation edits | Held-out comparison against conventional search with SPICE verification |
| M18 | Rank placement and routing edits using local models and extraction | Verified post-layout comparison against a simple layout heuristic |
| M19 | Prepare a measurable comparison chip and freeze its predictions | Frozen design package, signoff checks and rehearsed test plan |
| M20 | Submit an approved design and prepare characterization hardware | Submission package and receipt (or documented slip) plus verified bench setup |
| M21 | Compare measurements with predictions and review platform maturity | Traceable comparison results, release review and next-stage plan |

See the [LunarEDA 2027–2028 roadmap](https://github.com/lunareda/.github/blob/main/ROADMAP.md) for milestone scopes and completion criteria. Detailed execution tasks for each milestone are planned when work on it begins.

## Autonomous operation
Pick the next task from `STATUS.md`, do it, run the checks in `AGENTS.md`, update `STATUS.md`.
Ask the owner only for: license/name changes, new heavy dependencies, scripting-language choice,
anything touching user data safety.
