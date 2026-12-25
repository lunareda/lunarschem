# FerroSchem

An open-source, pure-Rust schematic capture, netlisting, and circuit simulation application for **Desktop**, **Web/WASM**, and **Mobile PWA**—combining a clean native S-expression format (`.fsch` / `.fsym`), lossless `xschem` `.sch` / `.sym` compatibility, integrated `ngspice` analog + XSPICE digital/mixed-signal simulation, and a unified JSON command engine shared by the UI, CLI, scripts, MCP server, and bring-your-own AI assistants.

Part of the [**FerroMicro**](https://ferromicro.org) open-source hardware design suite · Licensed **GPL-3.0-or-later**.

---

## Highlights (`v0.1.0`)

- **Cross-Platform Shell:** Native desktop (`macOS` on Apple Silicon, `Windows` x64, `Linux` x64), WebAssembly app, and installable offline Progressive Web App (including narrow Phone portrait/landscape layouts and touch ergonomics).
- **Format Compatibility & Native Codec:** Full round-trip `xschem` `.sch` / `.sym` read/write support alongside FerroSchem's self-describing S-expression `.fsch` / `.fsym` format and multi-sheet hierarchical designs.
- **Ready Out of the Box:**
  - **55 fundamental symbols:** passives, potentiometers, transformers, transmission lines, switches, MOSFETs, JFETs, BJTs, diodes/Zeners/Schottky/LEDs, dependent & behavioral sources, probes, and XSPICE digital logic + A/D/D/A bridges.
  - **30 clean-room starter models (`starter.lib`):** datasheet-matched diodes, Zeners, LEDs, BJTs, small-signal & power MOSFETs, JFET, ideal switches, op-amps, comparator, 555 timer, linear regulators, and shunt reference.
  - **17 curated examples** categorized by difficulty (**Basic / Intermediate / Advanced**) and discipline (**Analog / IC / Digital / Mixed-Signal / Symbol**).
- **Opt-In Foundry PDK Packs & Local PDKs:** Auto-discovers `$PDK_ROOT` (`sky130A`, `gf180mcuD`, `ihp-sg13g2`) and `$XSCHEM_LIBRARY_PATH` on Desktop, or installs the opt-in lazy-loaded **SkyWater 130A Analog Core Pack** (`Apache-2.0`) on demand in Desktop or browser storage.
- **Integrated SPICE, Digital & Layout Workflows:**
  - Hierarchical & flat **SPICE**, **Verilog**, and **VHDL** netlisting, **ERC**, and corner sweeps (`TT` / `FF` / `SS`).
  - Integrated **`ngspice` 47** (`BSD-3-Clause`) for Desktop (bundled fallback when no system install is present) and WebAssembly (with XSPICE event-driven digital simulation), paired with **FerroSignal** interactive waveform plots (`.raw`, `.vcd`, `.fst`, cursors, Bode views, math expressions).
  - External Verilog/VHDL co-simulation (`GHDL`, `Icarus Verilog`, `Verilator`) and layout editing with checks (`Magic`, `KLayout`, `Netgen` DRC/LVS/extraction) on Desktop or via `ferroschem-cli sim-bridge`.
- **AI-First Architecture & Safety:** Master **Show AI features** switch (disabled starts nothing), API keys kept in OS keychain / ephemeral web storage, every agent edit grouped into a single undo step, and optional review-before-apply diff approval.
- **Automation & Tooling:** `ferroschem-cli`, headless MCP server (`ferroschem-mcp`), Lua/Tcl script console, and Timeline **History** scrubber (`Ctrl/Cmd+Shift+H`) with diffs, bookmarks, and branch recovery.

---

## Installing Release Binaries (`v0.1.0`)

Prebuilt packages attach to each [GitHub Release](https://github.com/ferromicro/ferroschem/releases):

| Platform | Formats | Notes |
|---|---|---|
| **Web / PWA** | Hosted static site / `FerroSchem_web.tar.gz` | Runs locally in-browser with WebAssembly `ngspice 47` |
| **macOS** (`arm64`) | `.dmg`, `.tar.gz` | Apple Silicon (`macOS 11+`); includes CLI & bundled `ngspice` fallback |
| **Windows** (`x64`) | `.msi`, `.zip` | Windows installer & portable archive |
| **Linux** (`x64`) | `.deb`, `.AppImage`, `.tar.gz` | Ubuntu 22.04+ / compatible glibc distributions |

Intel Macs, Windows on Arm and arm64 Linux (Raspberry Pi) are still being tested and have no official release yet. Use the web app there, or
build from source at your own risk: [Systems we have not tested yet](https://docs.ferromicro.org/install/untested/).

### Opening Unsigned `0.1.0` Installers

`v0.1.0` installers are unsigned while signing infrastructure is set up:

- **macOS:** Control-click (right-click) **FerroSchem.app** in Finder -> choose **Open** -> click **Open** in the confirmation prompt (or approve via *System Settings -> Privacy & Security*).
- **Windows:** When the SmartScreen prompt appears, click **More info** -> **Run anyway**.

Verify archive integrity against `SHA256SUMS` published on each release page.

---

## Building from Source

Prerequisites: **Rust** (stable, edition `2024` / MSRV `1.88+`) and standard OS build dependencies (`gtk3`, `libxkbcommon` on Linux for native UI).

```bash
# Desktop app & CLI
cargo build --release -p ferroschem-desktop -p ferroschem-cli

# Full workspace check suite
cargo fmt --check
cargo clippy --workspace --all-targets
cargo test --workspace
cargo xtask layers && cargo xtask brand-check && cargo xtask ui-components

# Web / PWA bundle (stage dist/ with Emscripten-built ngspice-wasm when available)
cargo xtask ngspice-wasm
cargo xtask web --release
```

To package the opt-in **SkyWater 130A Analog Core Pack** (the PDK files are downloaded, about 20 MB):

```bash
python3 scripts/build-sky130-pack.py --download
```

`cargo xtask web` copies the pack into the web app. Both apps accept only the pack whose SHA-256 is in
`crates/engine/src/library/pdk_pack.rs`.

---

## Architecture

Every crate enforces strict one-way layering checked in CI by `cargo xtask layers`:

- **`L0 core` / `toolpaths`:** Canonical `Document` model (`Schematic`, `Symbol`, `Pin`, `Graphics`) and multi-layer tool path lookup.
- **`L1 format` / `netlist` / `render` / `sim` / `hdl` / `script` / `verify`:** `.fsch`/`.fsym` + `.sch`/`.sym` codecs, SPICE/Verilog/VHDL netlisters, ERC, 2D vector renderer, SPICE/external-model runtime, script evaluators, and DRC/LVS adapters (`wasm32`-clean core crates).
- **`L2 engine`:** Deterministic command dispatcher (`Session::execute` JSON -> JSON), snapshot history, review staging, library catalog, and starter/PDK packs.
- **`L3 mcp` / `assistant`:** Headless MCP server, loopback control channel, and BYOA assistant protocol layer.
- **`L4 ui-egui` & `apps`:** Swappable `egui` shell (`ferroschem-desktop`, `ferroschem-cli`, `ferroschem-web`).

---

## License & Non-Affiliation

FerroSchem is free software under **GPL-3.0-or-later** ([`LICENSE`](./LICENSE)); see [`NOTICE`](./NOTICE) and [`ATTRIBUTION.md`](./ATTRIBUTION.md) for third-party notices and source attributions.

FerroSchem is an independent project and is not affiliated with, sponsored by, or endorsed by the `xschem` project—please file FerroSchem issues in this repository rather than upstream.
