# ADR 0010: Scripting Layer, `xschem` Power-User Parity, Custom Behavioral Components, and Signoff Integration (M9–M12)

Status: Accepted
Date: 2026-12-04

## Context

Milestones M0–M8 delivered FerroSchem's canonical domain model (`L0 core`), waveform engine (`L0 waveform`), `.sch`/`.sym` and `.fsch`/`.fsym` codecs (`L1 format`), connectivity and SPICE netlister (`L1 netlist`), SVG/PNG renderer (`L1 render`), `ngspice` runner and `.raw` parser (`L1 sim`), command-first session (`L2 engine`), MCP/assistant adapters (`L3`), `egui` CAD shell (`L4 ui-egui`), and Desktop/CLI/Web PWA apps.

Our Phase 0 baseline audit ([`plan/baseline-pdk-audit.md`](../baseline-pdk-audit.md)) across 3 real local PDKs (`sky130A`, `ihp-sg13g2`, `gf180mcuD` — **1,034 `.sym` and 263 `.sch` files**) and golden diffs against `/opt/xschem/bin/xschem` proved that **only 63 / 263 (24.0%) PDK schematics netlist cleanly today**:
- **171 schematics** fail or emit unexpanded `tcleval(...)`, `$::SKYWATER_MODELS`, `$::MODELS_NGSPICE`, `[ev ...]`, `[ev7 ...]`, `[to_eng ...]`, `[if ...]`, or `[xschem getprop ...]` because `xschemrc` and Tcl evaluation are missing.
- **28 IHP SG13G2 schematics** fail to parse due to double quotes inside `v { ... }` header blocks.
- Remaining compatibility gaps include recursive `@token` + `expr(...)` expansion, subcircuit `extra=` ports, modulo array-instance bus mapping, `.spiceinit`/`spinit` (`ngbehavior=hsa` + OSDI), and `lvs_ignore` / `lvs_netlist` mode.

To make FerroSchem's **v0.1 public release** a complete, zero-workaround `xschem` replacement for basic-to-power users (before moving to full physical layout authoring in FerroLayout), v0.1 must span **M9 (Scripting & Custom Behavioral Components) → M10 (Full Power-User Parity & Real-PDK Torture Loop) → M11 (Magic, KLayout, DRC, LVS, PEX & Read-Only Layout Cross-Probing) → M12 (UI Polish & Release Gate)**.

## Decisions

### 1. M9 — Scripting Layer (`L1 crates/script`), `xschem` Tcl Compatibility, Lua/Python & Custom Behavioral Components

- **New `L1` Crate `crates/script` (`ferroschem-script`) — Canonical Core + Pluggable Adapters (Mirroring ADR 0002):**
  - Sits at **layer `L1`** alongside `format`, `netlist`, `render`, and `sim` (`wasm32-unknown-unknown`-clean, `unsafe_code = "forbid"`, zero `unwrap`/`expect`/`panic`, zero UI dependencies).
  - Depends only on `L0 core` (or standalone in Phase 1–2) and host-injected traits (`ScriptVfs`, `ScriptHost`, `ExprEvaluator`, and Desktop-only `TclFallbackHost`) so downstream crates (`netlist`, `render`, `engine`) never couple directly to Tcl or `xschemrc`.
  - **Canonical Native Project Manifest (`ferroschem.toml` / `ProjectConfig`):** Declarative TOML (`[project]`, `[pdk]`, `[libraries]`, `[netlist]`, `[sim]`, `[scripts]`) that cleanly layers above legacy `xschemrc` (if both exist, `ferroschem.toml` overrides `xschemrc`).
  - **Peer Pluggable Adapters:**
    - *FerroSchem Native (`lua`):* Pure-Rust sandboxed Lua 5.4 (`piccolo`) supporting `lua(...)` inline expressions in `.fsch`/`.fsym` and `.lua` macro/generator scripts identically on Desktop and Web.
    - *`xschem` Compatibility (`compat-xschem` feature, enabled by default):* Pure-Rust sandboxed Tcl 8.x (`crates/script::tcl`) handling `xschemrc` → `ProjectConfig`, `tcleval(...)`, `xschem` command bridge, and one-command `xschemrc -> ferroschem.toml` migration, plus opt-in Desktop `tclsh` fallback.
- **Pure-Rust Sandboxed Tcl 8.x Compat Engine (`crates/script::tcl`, behind `compat-xschem`):**
  - Implements a real Tcl dodekalogue parser/evaluator (`{...}` no-subst bracing, `"..."` quoting/substitution, `[...]` command substitution, `$var` / `$arr(key)` / `$::global` / `$env(...)`, backslash escaping, `proc`, `if`/`elseif`/`else`, `foreach`/`for`/`while`/`switch`, `return`/`break`/`continue`/`catch`, `uplevel`/`upvar`, `list`/`lindex`/`llength`/`lappend`/`lsearch`/`split`/`join`, `string`/`format`/`regexp`/`regsub`/`subst`/`append`/`incr`, `expr` math/boolean evaluator).
  - Built-in `xschem` extensions & PDK helpers: `ev`, `ev7`, `to_eng`, `from_eng`, `write_data`, `xschem get`, `xschem set`, `xschem getprop`, `xschem translate`, `xschem selected_set`, `xschem raw value`, and virtualized `file`/`info`/`source` commands backed by a host-agnostic `ScriptVfs` trait (so `xschemrc` and `source` work on both native filesystems and Web `WebLibraryHost` bundles).
  - Strict execution safety budgets (`MAX_EVAL_STEPS`, `MAX_CALL_DEPTH`, `MAX_VAR_BYTES`); dangerous OS commands (`exec`, `open |...`, `socket`) are blocked in the sandbox.
  - **Opt-in Desktop `tclsh` Fallback:** On non-`wasm32` targets, an explicit user-enabled `TclFallbackHost` trait can delegate rare external Tcl-package `tclcommand=` scripts to system `tclsh`, keeping default execution 100% pure Rust and identical across Desktop, CLI, and Web.
- **`xschemrc` Discovery & PDK Initialization:**
  - Automatically loads PDK `xschemrc`, `~/.xschem/xschemrc`, and project-local `./xschemrc` via `crates/script`, populating `XSCHEM_LIBRARY_PATH`, `SKYWATER_MODELS`, `SKYWATER_STDCELLS`, `MODELS_NGSPICE`, `GF180MCU_MODELS`, `IHP_MODELS`, `dircolor`, `bus_replacement_char`, `xschem_libs`, and PDK helper procs (`sky130_sch_expand`, `sky130_display_fet_params`, etc.).
- **Pure-Rust Sandboxed Lua 5.4 (`crates/script::lua`):**
  - Powered by pure-Rust MIT-licensed **`piccolo`** (`wasm32`-clean, fuel-budgeted coroutine VM) exposing safe `ferroschem.*` schematic/command/math bindings for in-app macros, custom parametric symbol generators, and user expressions identically on Desktop and Web.
- **Python Automation & Generator SDK (`python/ferroschem/`):**
  - Clean pure-Python package driving `Session::execute` over `ferroschem-cli exec` or the localhost control channel (`127.0.0.1` + bearer token), plus an opt-in Desktop script runner (`script.run_python`) — keeping all Rust crates 100% pure Rust and `wasm32`-clean while giving IC engineers full `numpy`/`scipy`-compatible parametric generation, corner sweeps, and waveform post-processing.
- **Dual-Tier Compiled & Behavioral Custom Components (`crates/sim` + `crates/engine`):**
  - **Tier 1 (Portable Desktop + Web `ngspice-wasm`):** First-class behavioral SPICE `B`-source components and XSPICE primitives with validated multi-line equations and schematic parameter templates.
  - **Tier 2 (Desktop Native + Web via `sim-bridge`):** **Verilog-A (`.va`) → OpenVAF → OSDI (`.osdi`)** auto-compilation, caching, and `.spiceinit` / `pre_osdi` injection (unlocking both IHP SG13G2 PSP103/R3/varactor/MIM models and user-written custom analog Verilog-A blocks), plus an optional Desktop compiler wrapper for Rust/C++ **XSPICE `.cm`** code models.
- **Automatic PDK `.spiceinit` / `spinit` Staging (`crates/sim`):**
  - Detects PDK `spinit`/`.spiceinit` (or synthesizes safe defaults per PDK: `ngbehavior=hsa`, `skywaterpdk`, `ng_nomodcheck`, `option klu`, `sourcepath`, and `osdi` pre-loads) and stages it safely into the isolated simulation working directory.

### 2. M10 — Full `xschem` Power-User Parity & Real-World PDK Validation Loop

- **M10A — Compatibility Fixes, Symbol Editor, Power-User Editing, HDL Netlisters & Scale:**
  - Fix all remaining Phase 0 format/netlister gaps: `v { ... }` header quote handling, recursive `@token` + `expr(...)` evaluation, subcircuit `extra=` port emission & `m=` filtering, modulo array-instance bus mapping, `@savecurrent` casing/whitespace normalization, `spice_sym_def`, and `lvs_ignore` / `lvs_netlist` mode.
  - **Verilog & VHDL Netlisters (`crates/netlist`):** Full `netlist.verilog` and `netlist.vhdl` command + CLI + UI export parity diffed against `xschem`.
  - **Full Symbol Editor + "Make Symbol from Schematic":** Interactive `.sym`/`.fsym` creation and editing (shapes, pins with direction/index, template/format properties, auto-symbol generation from any schematic's `ipin`/`opin`/`iopin` ports).
  - **Power-User Schematic Editing:** Clipboard copy/paste/duplicate, rotate (`R`) and flip (`Shift+F` / `H` / `V`) during `Place` and `Move`, rubberband wire stretching, cross-sheet net highlighting, find/replace across sheets, and `erc.run` electrical rule checks (floating nets, shorted outputs, undriven pins, duplicate designators).
  - **Large-Circuit Performance & Multi-Corner FerroWave:** Spatial bounding-box index + viewport culling for smooth 60 FPS panning/zooming on 1,000+ instance schematics, multi-plot / multi-corner (`tt`/`ff`/`ss`) waveform overlays in `crates/waveform` + FerroWave UI, and streaming/downsampled large `.raw` loading.
- **M10B — Real-World PDK & Large-Circuit Break-Debug-Fix-Repeat Loop:**
  - Automated validation suite diffing FerroSchem netlists against `/opt/xschem/bin/xschem` across all **263 PDK schematics** (`sky130A`, `ihp-sg13g2`, `gf180mcuD`), `reference/xschem` large circuits (`rom8k`, `xTAG`), and real large open-source circuits in gitignored `reference/real_circuits/`.
  - Live `ngspice` simulation + FerroWave verification across Desktop, CLI, and Web/WASM (`ngspice-wasm` + `sim-bridge`), iterating break → debug → fix → regression test until all target suites pass.

### 3. M11 — Magic, KLayout, DRC, LVS, PEX & Read-Only Layout Cross-Probe Viewer

- **Extract-Ready `crates/layout-view` (`L0`/`L1`, zero UI deps):**
  - Pure-Rust parsers for **GDSII (`.gds`)**, **Magic (`.mag`)**, and **KLayout `.lyrdb`** DRC/LVS violation databases (`wasm32`-clean, bounded, panic-free), plus a `Scene2d`-style pan/zoom/layer-toggled layout display list designed for clean reuse with sibling repository `ferrolayout`.
- **Command-First Signoff Orchestration (`crates/sim` / new `L1 verify` or `crates/engine` + Desktop/CLI + Web `sim-bridge`):**
  - `verify.drc.magic` / `verify.drc.klayout`: Run Magic DRC or KLayout `.drc` deck on a `.gds`/`.mag` layout, parse violations, and present a clickable DRC browser + layout marker overlay.
  - `verify.lvs.run`: Export LVS-clean SPICE netlist (`lvs_netlist`), extract layout SPICE netlist via Magic (`ext2spice lvs`) or KLayout `.lvs`, execute **Netgen** (`netgen -batch lvs`) with PDK setup (`sky130A_setup.tcl` / `ihp-sg13g2_setup.tcl` / `gf180mcuD_setup.tcl`), and parse `comp.out` into structured net/instance/property mismatches.
  - `verify.pex.extract`: Run Magic parasitic extraction (`ext2spice` R/C/CC) and support **Pre- vs. Post-Layout PEX Waveform Overlay** in FerroWave.
  - **Bidirectional Cross-Probing:** Clicking a Netgen LVS mismatch or DRC marker highlights the corresponding schematic instance/net in FerroSchem and centers the read-only GDS/Magic layout preview.

### 4. M12 — Major UI Polish, Packaging & v0.1 Release Gate

- Comprehensive UI/UX refinement pass across Home, Browser, Inspector, Component Picker, Symbol Editor, Script Console, Signoff Panel, Layout Preview, and FerroWave.
- Full release-gate verification across Desktop, CLI, MCP, and Web PWA (`cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `cargo xtask layers`, live browser QA, and 3-PDK + Magic/KLayout/Netgen signoff suite).

## Consequences

- **M8 Phase 6** (real-world open-source circuit validation) is formally promoted and expanded into **M10B** so that Tcl/PDK script evaluation (`M9`) and parser/netlister parity fixes (`M10A`) land cleanly before running the full 263-schematic PDK certification loop.
- Every crate below `L4 ui-egui` remains strictly `wasm32-unknown-unknown`-clean (`crates/script`, `crates/layout-view`, `crates/waveform`, `crates/sim`, `crates/netlist`, `crates/engine`).
- External native tools (`tclsh`, `python3`, `openvaf`, `magic`, `klayout`, `netgen`) sit strictly behind host traits (`Desktop` / `CLI` / `sim-bridge`) with zero contamination of core Rust crates.

## M9 Teaching Phase Breakdown

1. **M9 Phase 1:** `L1 crates/script` scaffold (`xtask layers`, `Cargo.toml`, `wasm32`-clean) + Tcl dodekalogue lexer/parser + `expr` math/boolean engine + `ev`/`ev7`/`to_eng`/`from_eng`.
2. **M9 Phase 2:** Tcl runtime & control flow (`proc`, variables/arrays/scopes, `if`/`foreach`/`for`/`while`/`switch`, `list`/`string`/`regexp`/`subst`, `ScriptVfs`) + `xschemrc` auto-discovery + `xschem` command bridge + opt-in Desktop `tclsh` fallback.
3. **M9 Phase 3:** Wire `crates/script::tcl` into `L1 netlist` / `L1 render` / `L2 engine` (`tcleval(...)`, `tclcommand=`, `xschemrc` library paths & PDK vars) + auto-stage PDK `.spiceinit`/`spinit` in `crates/sim`.
4. **M9 Phase 4:** Pure-Rust sandboxed Lua (`piccolo`, `crates/script::lua`) + `ferroschem` Python SDK (`python/ferroschem/`) + Desktop `.py` runner + in-app Script Console commands.
5. **M9 Phase 5:** Dual-tier compiled & behavioral custom components (portable SPICE `B`-source / XSPICE blocks + Verilog-A/OpenVAF/OSDI auto-compile & `pre_osdi` staging + optional XSPICE `.cm` Desktop compiler).
