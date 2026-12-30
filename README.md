<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<div align="center">

<img src=".github/readme/logo.svg" width="112" alt="">

# LunarSchem

**An integrated environment for open-source circuit and chip design.**

Draw schematics, simulate analog and digital circuits together, and check the physical layout.<br>
Compare waveforms before and after extraction to see how the wiring affects your circuit.

Built in Rust for macOS, Linux and Windows. You can also draw and simulate in your browser.

[![Checks](https://github.com/lunareda/lunarschem/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/lunareda/lunarschem/actions/workflows/check.yml)
[![PDK checks, nightly](https://github.com/lunareda/lunarschem/actions/workflows/pdk-full.yml/badge.svg?branch=main)](https://github.com/lunareda/lunarschem/actions/workflows/pdk-full.yml)
[![Latest release](https://img.shields.io/github/v/release/lunareda/lunarschem?color=8ec07c)](https://github.com/lunareda/lunarschem/releases/latest)
[![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-fabd2f)](LICENSE)
[![Platforms: macOS, Windows, Linux, web](https://img.shields.io/badge/runs%20on-macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20web-83a598)](#install)

[Download](https://github.com/lunareda/lunarschem/releases/latest) ·
[Web app](https://schem.lunareda.org) ·
[Docs](https://docs.lunareda.org) ·
[Tutorials](https://docs.lunareda.org/start/tutorials/) ·
[Examples](https://github.com/lunareda/lunarschem-examples)

<img src=".github/readme/demo.gif" width="960" alt="LunarSchem, sped up, making one PWM LED driver: a new project, a Verilog block typed in and laid out, transistors placed and wired around it, one simulation of both, the chip layout wired together, DRC and LVS that pass, and the waveforms before and after layout plotted together">

<sub>From a new project to a checked chip layout on SKY130: Verilog and transistors in one simulation, then the layout, its checks, and a run with the layout's wires. Recorded in the app, sped up, with one wait cut.</sub>

</div>

## Design and verify a circuit

LunarSchem brings the [LunarEDA](https://github.com/lunareda) tools together in one application.
Follow the [PWM LED driver tutorial](https://docs.lunareda.org/start/mixed-led-driver/) to simulate
a Verilog controller with a transistor output stage and check the layout. Then run the circuit
[with and without the wiring capacitance](https://docs.lunareda.org/guides/layout/#simulate-with-the-layouts-wires)
and compare the output waveforms.

- **Capture schematics.** Place and wire parts, build hierarchies and check electrical connections.
  Plain-text design files are easy to review in a diff. Open and save xschem `.sch` and `.sym` files too.
- **Simulate mixed signals.** Use the included ngspice simulator with Icarus Verilog, Verilator or GHDL
  to run Verilog or VHDL alongside transistors on one time axis.
- **Analyze results in [LunarWave](https://github.com/lunareda/lunarwave).** Compare runs, measure delays
  with cursors, plot expressions and inspect gain and phase on a Bode plot.
- **Check physical designs in [LunarLayout](https://github.com/lunareda/lunarlayout).** Select a device
  in the schematic to locate it in the layout. Run design rule checks (DRC), layout versus schematic
  (LVS) and parasitic extraction with Magic, KLayout and Netgen.
- **Build digital blocks.** Write and test Verilog, then generate a standard-cell layout with LibreLane.
- **Compare operating conditions.** Use installed SKY130, GF180MCU or IHP SG13G2 process design kits
  and simulate across process corners and temperatures.
- **Automate repeatable work.** Use the command line, Lua, Tcl, Python or AI agents to run editor commands.
  AI edits wait for your review by default. One switch turns off all AI features.

<table>
  <tr>
    <td width="50%"><img src=".github/readme/schematic-and-layout.webp" alt="An amplifier's schematic beside its chip layout, with the same transistor marked in both and the simulated step response below"><br><sub>Schematic, layout and simulation side by side</sub></td>
    <td width="50%"><img src=".github/readme/mixed-signal.webp" alt="A Verilog block and transistors on one schematic, the Verilog source beside it, and the waveforms of one mixed simulation below"><br><sub>Verilog and transistors in one simulation</sub></td>
  </tr>
  <tr>
    <td><img src=".github/readme/waveforms.webp" alt="Three waveform panes of a switching converter with two cursors and their readouts"><br><sub>Waveforms, cursors and measurements</sub></td>
    <td><img src=".github/readme/layout-checks.webp" alt="A chip layout with the layer list, and a Layout Checks panel saying that the layout matches the schematic"><br><sub>Layout checks: this one matches its schematic</sub></td>
  </tr>
</table>

## Install

| System | Download from the [latest release](https://github.com/lunareda/lunarschem/releases/latest) | Guide |
| :--- | :--- | :--- |
| **macOS** 11 or newer, Apple silicon | `.dmg` or `.tar.gz` | [macOS](https://docs.lunareda.org/install/macos/) |
| **Windows** 10 or 11, x64 | `.msi` or portable `.zip` | [Windows](https://docs.lunareda.org/install/windows/) |
| **Linux** x64, Ubuntu 22.04 or as new | `.deb`, `.AppImage` or `.tar.gz` | [Linux](https://docs.lunareda.org/install/linux/) |
| **Any browser**, phones too | Nothing to install: [open the web app](https://schem.lunareda.org) | [Web app](https://docs.lunareda.org/install/web/) |

Every download holds the app, `lunarschem-cli` and ngspice. `SHA256SUMS` on the release page lists the hash of each file.
For other systems, see [Systems not tested yet](https://docs.lunareda.org/install/untested/).

> [!NOTE]
> The installers are not signed yet, so your system warns the first time. On macOS, choose **Open Anyway** in
> **System Settings > Privacy & Security**. On Windows, choose **More info**, then **Run anyway**.

Verilog, VHDL, PDKs and layout checks use open-source tools that you install once:
[Toolchains](https://docs.lunareda.org/toolchains/) shows how, and `lunarschem-cli doctor` says what was found.

## Quick start

1. Start LunarSchem and open one of the 17 ready-made designs in **Home > Examples**.
2. Press <kbd>F5</kbd>. ngspice runs, and the waveforms open beside the schematic.
3. Draw your own: <kbd>Ctrl</kbd>+<kbd>N</kbd> starts a sheet, <kbd>A</kbd> places a part, <kbd>W</kbd> draws a wire and
   <kbd>S</kbd> sets up a simulation. On macOS, use <kbd>Cmd</kbd> for <kbd>Ctrl</kbd>.

[Your first schematic](https://docs.lunareda.org/start/first-schematic/) goes through it step by step, and the
[mixed-signal tutorial](https://docs.lunareda.org/start/mixed-led-driver/) builds a design like the one in the recording.

The same work without a window:

```sh
lunarschem-cli erc inverter.lsch                    # electrical rules check
lunarschem-cli netlist inverter.lsch -o inverter.spice
lunarschem-cli render inverter.lsch -o inverter.svg
```

The [command line reference](https://docs.lunareda.org/reference/cli/) has every command.

## Reproduce a design

The [two-stage op-amp](https://github.com/lunareda/lunarschem-examples/tree/main/two-stage-opamp)
includes device characterization, testbenches, specifications and results across seven corners.
Try reducing the compensation capacitor and measure how the output settles.
The [PDK compatibility report](https://docs.lunareda.org/reference/pdk-compatibility/) records
the tools and versions tested, discrepancies and known limitations.

## Build from source

You need [Rust](https://rustup.rs) 1.88 or newer.

```sh
git clone https://github.com/lunareda/lunarschem
cd lunarschem
cargo run --release -p lunarschem-desktop
```

LunarSchem is new and this is one of its first public versions. Expect rough edges, and please
[report them](https://github.com/lunareda/lunarschem/issues). [`CHANGELOG.md`](CHANGELOG.md) lists what is in it.

## Project direction

Our first priority is reliability on real circuits. The [LunarEDA roadmap](https://github.com/lunareda/.github/blob/main/ROADMAP.md)
then explores interactive design trade-offs and locally trained models for transistor sizing.
We plan to compare their suggestions with conventional optimization and verify them in SPICE.

## Contributing

Bug reports, fixes, examples and docs are welcome. [`CONTRIBUTING.md`](CONTRIBUTING.md) has the workflow and the checks to
run, and [`plan/architecture.md`](plan/architecture.md) explains how the crates fit together. Report security problems
privately, as [`SECURITY.md`](SECURITY.md) describes.

## Licence

LunarSchem is free software under [GPL-3.0-or-later](LICENSE). [`NOTICE`](NOTICE) and [`ATTRIBUTION.md`](ATTRIBUTION.md)
list the work it builds on. It has no accounts and no analytics; [`PRIVACY.md`](PRIVACY.md) says when it connects to the internet.
The LunarEDA names and logos follow the [trademark policy](TRADEMARK.md).

<div align="center"><br><sub>Part of <a href="https://github.com/lunareda">LunarEDA</a>:
<b>LunarSchem</b> · <a href="https://github.com/lunareda/lunarwave">LunarWave</a> ·
<a href="https://github.com/lunareda/lunarlayout">LunarLayout</a></sub></div>
