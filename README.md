# FerroSchem

An open-source, AI-first schematic capture and netlisting tool written in pure Rust, featuring its
own native S-expression format (`.fsch` / `.fsym`) alongside full xschem `.sch` / `.sym` file
compatibility, a modern CAD-style `egui` + `wgpu` UI for desktop and web (`wasm32`), and a unified
command model that humans and AI agents share. Part of the **FerroEDA** open-source silicon suite.

> [!NOTE]
> **Early Work-in-Progress & Learning-First Repository**
>
> FerroSchem is being built from scratch in the open—step by step—as both a serious modern EDA tool
> and a **living educational handbook** for developers learning **Rust** and **Schematic Capture /
> EDA internals** at the same time. It is **not yet usable as an end-user application**.
>
> - **Want to learn how schematic capture or Rust works?** Start in [`docs/README.md`](./docs/README.md).
>   Every feature lands in small, self-contained teaching phases alongside clear explanations of both
>   the EDA concepts and the Rust patterns used.

---

## Current Status

- **M0 (Completed):** Workspace scaffold, strict `L0 -> L1 -> L2 -> L3 -> L4` dependency checks
  (`cargo xtask layers`), zero-panic / zero-`unsafe` discipline, and living `docs/` handbook.
- **M1 (Completed):** Canonical format-agnostic domain model (`ferroschem-core`) and pluggable
  format codecs (`ferroschem-format`: native `.fsch`/`.fsym` S-expressions + `.sch`/`.sym` ASCII
  codec with cross-codec lossless round-trip verification).
- **M2 (Completed):** `L1 ferroschem-render` (`Camera2d`, `Scene2d`, pure-Rust offscreen SVG/PNG
  rendering) and `L4 ferroschem-ui-egui` (modern CAD-style full-bleed schematic & symbol viewer
  across desktop and `wasm32` web).
- **M3 (Completed):** Connectivity extraction, recursive-descent bus/label expansion, and flat +
  hierarchical SPICE netlisting (`ferroschem-netlist`) verified against `xschem`.
- **M4 (Completed):** Command registry (`cmd.list`), canonical selection (`sel.*`), bounded snapshot
  history (`edit.undo`/`edit.redo`/`edit.history.*`), schematic editing (`sch.*`), atomic
  `edit.batch`, and interactive canvas tools (`Select`, `Box`, `Wire`, `Place`, drag-move).
- **M5 (Completed):** Modularized `ferroschem-cli`, headless `L3 ferroschem-mcp` JSON-RPC 2.0
  server, token-authenticated localhost control channel, multi-doc tabs, and platform file I/O.
- **M6 (Completed):** Review-before-apply staging & structural diff (`crates/engine`), `L3`
  headless BYOA assistant (`crates/assistant`), inline Proposal Diff cards in `ui-egui`, native
  `ureq` + OS keychain (`keyring`) on desktop, and `fetch` bridge on web.
- **M7 (Completed):** Full WebAssembly IDE & installable offline PWA (`apps/ferroschem-web`) with
  progressive File System Access API + fallback file I/O, `IndexedDB` workspace/symbol/preference
  persistence, clickable `Recent` documents, `sw.js` Service Worker, `beforeunload` dirty guard,
  and `cargo xtask web`.
- **Next:** **M8** (`ngspice` integration & waveform viewer) and **M9** (scripting layer ADR).

Follow detailed progress in [`plan/STATUS.md`](./plan/STATUS.md) and
[`plan/execution-plan.md`](./plan/execution-plan.md).

---

## Architecture Overview

Every crate sits in a strict 5-layer stack verified by `cargo xtask layers` (`L0` cannot depend on
`L1`, and nothing below `L4` depends on UI or OS windowing):

- **`L0 core`** — Canonical domain model (`Document`, `Schematic`, `Symbol`, `Pin`, `LayerRole`, `Graphics`)
- **`L1 format`** — Pluggable file codecs (`format::native` `.fsch`/`.fsym`, `format::xschem` `.sch`/`.sym`)
- **`L1 netlist`** — Connectivity extraction, bus expansion, and SPICE netlister
- **`L1 render`** — `Camera2d`, `LayerPalette`, symbol expansion, `Scene2d`, and SVG/PNG offscreen rasterizer
- **`L2 engine`** — Command registry, `Session::execute`, undo history, AI-edit grouping & review-before-apply
- **`L3 mcp`** — Headless MCP JSON-RPC 2.0 server & localhost control channel (zero UI deps)
- **`L3 assistant`** — BYOA LLM protocol adapters (`OpenAI`-compatible, `Anthropic`), `SecretStore`, and Sans-I/O tool loop (zero UI deps)
- **`L4 ui-egui`** — Swappable `egui` + `wgpu` shell (Home, floating Browser/Inspector/Assistant, canvas, History scrubber)
- **`apps`** — `ferroschem-desktop`, `ferroschem-cli`, and `ferroschem-web` (`wasm32` Full Web IDE & PWA)

See [`plan/architecture.md`](./plan/architecture.md) and the ADRs in [`plan/adr/`](./plan/adr/).

---

## File Formats & Compatibility

- **Native Format (`.fsch` / `.fsym`):** Diff-friendly, self-describing S-expressions
  (`format::native`) mapping directly to FerroSchem's canonical semantic model.
- **Xschem Ecosystem Compatibility (`.sch` / `.sym`):** Lossless read/write codec
  (`format::xschem`) for existing schematics, symbols, and open-source PDK libraries.

FerroSchem is an independent project and is not affiliated with or endorsed by xschem or its
author—please keep any FerroSchem bug reports or questions in this repository rather than upstream
xschem.

- **Attribution:** Format and netlisting compatibility attributions are recorded in
  [`ATTRIBUTION.md`](./ATTRIBUTION.md).
- **License:** `GPL-3.0-or-later` (see [`LICENSE`](./LICENSE)), with GPLv3 Section 7 attribution,
  modified-fork marking, and trademark terms in [`NOTICE`](./NOTICE) and
  [`TRADEMARK.md`](./TRADEMARK.md).

---

## Development Quickstart

```sh
cargo fmt --check
cargo clippy --workspace --all-targets
cargo test --workspace
cargo xtask layers
```
