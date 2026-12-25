# ADR 0009: `ngspice` Simulation, FerroWave Waveform Viewer, Component Library, and Open-Source PDK Integration (M8)

Status: Accepted
Date: 2026-12-02

## Context

Milestones M0–M7 established FerroSchem's canonical domain model (`L0 core`), pluggable `.sch`/`.sym` and `.fsch`/`.fsym` codecs (`L1 format`), connectivity and flat/hierarchical SPICE netlister (`L1 netlist`), offscreen SVG/PNG renderer (`L1 render`), command-first session (`L2 engine`), headless MCP/control channel & BYOA assistant (`L3 mcp`, `L3 assistant`), `egui` CAD shell (`L4 ui-egui`), and full native desktop + offline PWA Web IDE (`apps/ferroschem-desktop`, `apps/ferroschem-cli`, `apps/ferroschem-web`).

Milestone M8 closes the **edit → simulate → inspect → fix** engineering loop across both Desktop/CLI and the offline-capable Web IDE, while simultaneously establishing two foundational pieces of the broader FerroEDA suite:

1. An extract-ready waveform dataset, measurement, and plotting library (**`crates/waveform`**) designed from day one to graduate into the sibling repository [`ferro-eda/ferrowave`](https://github.com/ferromicro) (analog SPICE `.raw` now; digital VCD/FST later).
2. Real `ngspice` simulation in **both** environments — native `ngspice` subprocesses on Desktop/CLI, a reproducible WebAssembly build of official BSD-licensed `ngspice` running inside a browser Web Worker for detached offline Web usage, and an opt-in localhost HTTP bridge (`ferroschem-cli sim-bridge`) for Web "Local Power Mode".
3. A complete built-in **Fundamental Component Library**, **open-source PDK discovery** (Sky130, GF180MCU, IHP SG13G2), and a **searchable Component Picker** with live symbol preview so users and agents can build, import, and simulate real-world circuits end-to-end.

## Decisions

### 1. Extract-Ready `crates/waveform` at Layer `L0` (Phase 1)
- `crates/waveform` (`ferroschem-waveform`) sits at **layer `L0`** alongside `crates/core` in `xtask/src/main.rs`.
- `cargo xtask layers` enforces that `crates/waveform` has **zero dependencies** on `ferroschem-*` crates and zero UI dependencies (`egui`, `eframe`, `winit`, `wgpu`, `rfd`). Its only workspace dependencies are `serde`, `thiserror`, and `tiny-skia`.
- **Format-agnostic model:** `WaveformDataset` holds named `Plot`s with `Signal` vectors typed as `SignalData::Real(Vec<f64>)`, `SignalData::Complex(Vec<Complex64>)`, or `SignalData::Digital(Vec<DigitalLevel>)` (ready for future VCD/FST support in FerroWave).
- **Engineering math & units:** SI prefix formatting (`f`..`T`), linear nice-1-2-5 and log-10 decade axis ticks, binary-search signal interpolation (`partition_point`), trapezoidal integration for `mean`/`rms` on adaptive SPICE timesteps, threshold crossing detection, Bode `-3 dB` / unity-gain / phase-margin extraction, and dual A/B cursor delta readouts.
- **Shared renderer-agnostic `PlotLayout`:** Computes pane rects (including automatic dual-pane Bode Magnitude dB + Phase deg splitting on complex frequency sweeps), min-max pixel-column decimation for large waveforms, and pure-Rust offscreen SVG + `tiny-skia` PNG rendering (`render_plot_svg`, `render_plot_png`) — and also drives the interactive `egui::Painter` widget in `L4 ui-egui`.

### 2. `crates/sim` (`L1`), `sim.*` Engine Commands (`L2`), and Native `ngspice` Runner (Phase 2)
- `crates/sim` (`L1`, `wasm32`-clean) depends on `ferroschem-waveform`, `ferroschem-core`, and `ferroschem-netlist`.
- **`.raw` parser:** Hostile-input-safe parser for standard `ngspice` **Binary** and **ASCII** `.raw` files (real and complex plots, multi-plot files, variable/point bounds caps, finite checks).
- **Analysis configuration & directive detection:**
  - `AnalysisConfig` supports Quick-Sim modes (`.op`, `.dc`, `.ac`, `.tran`, and raw SPICE directive blocks) alongside auto-detection of xschem-style `code_shown.sym` / `type=netlist_commands` and `.control` blocks.
  - Supports clean deck preparation (`sim.prepare`) that emits a batch-safe SPICE deck (avoiding hanging interactive plots while preserving `.model`/`.lib`/`.param` and analysis commands) without mutating the user's schematic unless explicitly saved as a schematic directive.
- **Unified backend contract:** Every simulation backend implements a single contract: **SPICE deck text in → `.raw` bytes + simulator log + exit diagnostics out**.
- **Command-first API in `L2 engine`:** `sim.config.get`, `sim.config.set`, `sim.prepare`, `sim.run`, `sim.load_raw`, `sim.clear`, `sim.signals`, `sim.sample`, `sim.measure`, `sim.plot.render` (PNG base64 / SVG), and `sim.op.summary` — shared identically by UI, CLI, MCP, and the BYOA assistant.
- **Native runner & CLI:** `apps/ferroschem-cli sim` executes local `ngspice -b -r ...`, and `apps/ferroschem-cli sim-bridge` exposes an opt-in loopback HTTP/1.1 (`127.0.0.1`) server with explicit CORS and per-launch bearer token for Web "Local Power Mode".

### 3. Fundamental Component Library, Open-Source PDKs & Component Picker (Phase 3)
- **Built-in Fundamental Library (`crates/core` / `crates/engine`):** ~25+ original GPL-3.0-or-later `.sym`/`.fsym` components covering passives (`res`, `capa`, `ind`), independent & dependent sources (`vsource`, `isource`, `vcvs`, `vccs`, `ccvs`, `cccs`, `bsource`), active primitives (`diode`, `npn`, `pnp`, `nmos`, `pmos`, `opamp_ideal`), power/ports/netlisting aids (`gnd`, `vdd`, `lab_pin`, `iopin`, `opin`, `noconn`, `bus_tap`, `ammeter`, `code_shown`), plus ready-to-simulate testbench samples.
- **Open-Source PDK Integration (Sky130, GF180MCU, IHP SG13G2):**
  - Desktop/CLI auto-discovers `$PDK_ROOT`, `xschem_library`, and user library search paths, resolving `.sym` symbols and `.lib`/`.include` SPICE model paths cleanly into `ngspice` runs.
  - Web accepts drag-and-drop / folder import / optional lightweight PDK bundle import cached in `IndexedDB`.
- **Component Picker (`L4 ui-egui`):** Categorized tree, instant fuzzy search, live `L1 render` symbol preview, pin & template parameter preview, favorites/recent components, and keyboard-driven placement (`lib.list`, `lib.search`, `lib.inspect`).

### 4. Interactive Waveform Viewer, Quick-Sim UI & Canvas Probing (Phase 4)
- **All three accessible layouts:** One reusable `egui::Painter` waveform viewer widget sharing `crates/waveform::PlotLayout`, switchable between **`DockedBottom`** (split drawer), **`Floating`** (draggable window), and **`FullPage`** (dedicated tab/view).
- **Features:** Pan/zoom, log-X Bode Mag+Phase, multi-pane trace stacking, dual A/B cursors with `Δx`/`1/Δx`/`Δy` readout, live measurement table (`min`/`max`/`mean`/`rms`/`-3 dB` BW), and `.raw` export/import.
- **Canvas integration:** Click-net-to-probe `V(net)` directly from the schematic, plus optional DC operating-point voltage badges rendered on `LayerRole::SimAnnotation`.

### 5. Reproducible `ngspice-wasm` Web Worker & Local Bridge (Phase 5)
- **Reproducible Emscripten build (`xtask`):** Builds batch `ngspice.js` + `ngspice.wasm` from official BSD-3-Clause `ngspice` source (recorded in `ATTRIBUTION.md`), writing standard `.raw` files to Emscripten `MEMFS`.
- **Lazy-loaded Web Worker:** Editor startup stays fast; `ngspice-wasm` loads on demand when the user simulates and is precached offline by `sw.js`.
- **Web "Local Power Mode":** Preferences let Web users switch between **In-Browser (`ngspice-wasm`)**, **Local Bridge (`ferroschem-cli sim-bridge`)**, or **`.raw` File Import**. Bridge tokens stay in ephemeral tab RAM only (ADR 0007 secret boundary).

### 6. Real-World Open-Source Circuit Validation (Phase 6)
- Import representative real-world open-source `xschem`/SPICE designs (RC/RLC filters, op-amp gain stages, oscillators, hierarchical subcircuits, and open-source PDK testbenches), run end-to-end netlist → `ngspice` / `ngspice-wasm` simulation → measurement → visual inspection checks, and fix compatibility gaps with permanent regression tests.

## Consequences

- `crates/waveform` has zero coupling to FerroSchem internals, so extracting it to `ferro-eda/ferrowave` later is a clean repository split with no API churn.
- Using standard `.raw` as the universal wire artifact between native `ngspice`, `ngspice-wasm`, and `sim-bridge` avoids custom binary IPC schemas and lets users inspect external `.raw` files from any SPICE run.
- Emscripten is only required when rebuilding `ngspice-wasm` from C source; regular Rust workspace builds and tests (`cargo test --workspace`) run without Emscripten.

## M8 Teaching Phase Breakdown
- **Phase 1:** ADR 0009 + extract-ready `crates/waveform` at `L0` (`model`, `units`, `measure`, `layout`, `stroke_text`, `render` SVG/PNG).
- **Phase 2:** `crates/sim` (`L1`, binary+ASCII `.raw` parser, `AnalysisConfig`, `SimBackend`) + `L2 engine` `sim.*` commands + native `ngspice` runner + `ferroschem-cli sim` & `sim-bridge`.
- **Phase 3:** Fundamental Component Library + open-source PDK discovery + `lib.*` commands + Component Picker UI with live preview.
- **Phase 4:** Interactive Waveform Viewer (`Docked` / `Floating` / `Full View`) + Quick-Sim panel + click-net-to-probe + DC op-point canvas badges.
- **Phase 5:** Reproducible `ngspice-wasm` build + lazy Web Worker + Web Local Bridge + Service Worker caching + live browser verification.
- **Phase 6:** Real-world open-source circuit import → simulate → test → fix → repeat validation pass.
