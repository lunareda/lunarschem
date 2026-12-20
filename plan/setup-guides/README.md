# Cross-Platform Setup & Toolchain Guides

Working notes capturing **tested, end-to-end setup steps** across every target platform as we
install FerroSchem from scratch, verify toolchain detection one by one, and run real PDK designs.
These guides are intended to be migrated into `docs.ferroeda.org` once verified on real hardware.

> Keep entries honest: mark commands and observations as **Tested** only after running them on that
> OS/architecture. Leave unverified sections clearly marked **Pending**.

## Platform Matrix

| Platform | Guide | Status | App & CLI | `ngspice` | `sky130A` (`ciel`) | HDL / Verify Tools |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| macOS ARM64 (Apple silicon) | [macos-arm64.md](./macos-arm64.md) | In progress | Tested | Tested (Homebrew `ngspice` 47) | Tested (`ciel` `354ca965...`) | Partial (`magic`, `klayout` ok) |
| Windows ARM64 (VM) | *Pending* | Not started | Pending | Pending | Pending | Pending |
| Windows x86_64 | *Pending* | Not started | Pending | Pending | Pending | Pending |
| Ubuntu x86_64 | *Pending* | Not started | Pending | Pending | Pending | Pending |
| Ubuntu ARM64 (Raspberry Pi) | *Pending* | Not started | Pending | Pending | Pending | Pending |

## Shared Tooling Notes

### Open-Source PDK Downloads (`ciel`, formerly `volare`)

Use [`fossi-foundation/ciel`](https://github.com/fossi-foundation/ciel) (the maintained successor
to `volare`). Note that the CLI flag changed from `--pdk` to `--pdk-family`.

```sh
# Install ciel
python3 -m pip install --user --upgrade ciel

# If migrating from volare:
# python3 -m pip uninstall volare
# rm -rf ~/.volare

# Choose PDK_ROOT (ciel defaults to ~/.ciel if unset)
# Set PDK_ROOT to the PARENT folder that contains sky130A/, not sky130A/ itself.

# List available snapshots
ciel ls-remote --pdk-family sky130

# Download and enable a snapshot
ciel enable --pdk-family sky130 <OPEN_PDKS_COMMIT_HASH>
```

### Cross-Platform QA Findings (synced with GitHub Issues)

| ID | Issue | Area | Finding | Platforms Seen | Status |
| :--- | :---: | :--- | :--- | :--- | :--- |
| CRASH-001 | #22 | Desktop / macOS (`rfd` + `winit`) | **P0 ABORT:** Export PNG (and potentially all 16 sync `rfd::FileDialog` calls in `apps/ferroschem-desktop/src/platform_io.rs`) crashes with `winit-0.30.13` `tried to handle event while another event is currently being handled` → non-unwinding panic → `abort()`. Triggered by `[NSSavePanel runModal]` spinning a nested event loop inside `eframe::App::update`. | macOS ARM64 | Fixed on `main` (`432ee5c`) — verify after rebuild |
| SETUP-001 | #9 | Tools UI / `toolpaths` | `Preferences -> Tools` shows `ngspice scripts folder` and `ngspice code model folder` as `not found` even when `/opt/homebrew/share/ngspice/scripts` and `/opt/homebrew/lib/ngspice` exist on disk. `crates/toolpaths` does not auto-discover folder tools; only `crates/hdl/src/native/cosim.rs` falls back to `<prefix>/share/ngspice/scripts` and `<prefix>/lib/ngspice` at runtime. | macOS ARM64 | Fixed on `main` (`422b720`) — verify after rebuild |
| SETUP-002 | #16 | Docs | Update setup docs to reference `ciel` (`--pdk-family`) instead of deprecated `volare` (`--pdk`). | All | Open (docs site; local guides already use `ciel`) |
| SETUP-003 | #9 | Setup / macOS env | On macOS `zsh`, putting `export PDK_ROOT=...` in `~/.zshrc` only applies to interactive shells, not login shells (`zsh -lc`) or double-clicked `.app` launches. Put `PDK_ROOT` in `~/.zprofile` (or configure `PDK root folder` explicitly in `Preferences -> Tools`). Note: `crates/toolpaths` `login_shell_path()` previously read `PATH` only, not arbitrary env vars like `PDK_ROOT`. | macOS ARM64 | Fixed on `main` (`422b720`) — verify after rebuild |
| SETUP-004 | #13 | Sim / Startup race (CRITICAL) | Double-clicked macOS `FerroSchem.app` fails with ``simulation backend unavailable: ngspice executable `ngspice` not found`` even though `ngspice` is installed and shown as found in `Preferences -> Tools`. Cause: `main.rs:222,262` constructed `NativeNgspiceBackend::default()` before `env_probe.rs:114` runs `ferroschem_toolpaths::init_search_dirs()`, permanently caching bare `"ngspice"` in `DesktopSimHost`. | macOS ARM64 | Fixed on `main` (`422b720`) — verify after rebuild |
| SETUP-005 | #14 | UI / Double-click | Double-clicking `sky130_fd_pr/corner.sym` opens `Edit Simulation Command / SPICE Directive` (with default `.tran 5u 5m` preview!) instead of component properties because `actions.rs:575` routed every `type=netlist_commands` instance to `open_directive_dialog` even when it is a parameterized PDK symbol (`corner=tt`, no `value` property). | All | Fixed on `main` (`03ab70a`) — verify after rebuild |
| SETUP-006 | #15 | UI / UX idea | `sky130_fd_pr/corner.sym` (100×110 units upstream) is huge on the canvas. Consider an optional display-only "Compact / Minimize" badge mode for `netlist_commands` helper symbols (without modifying `.sch`/`.sym` files). | All | Done on `feat/compact-helper-symbols`: View > Compact Helper Blocks (ADR 0033) |
| UI-001 | #8 | macOS Packaging | macOS Dock icon appears larger than neighboring system icons. | macOS ARM64 | Fixed on `main` (`e4d5c6f`) — verify after rebuild |
| UI-002 | #10 | Tools UI / CLI UX | Missing tools show both `not found`/`missing` and `found automatically` in both UI and `ferroschem-cli doctor`. | All | Fixed on `main` (`422b720`) — verify after rebuild |
| UI-003 | #11 | Workspace Dialog | New Workspace dialog forces a subfolder name, lacks validation error/warning feedback, and `Enter` does not submit. | All | Fixed on `main` (`fee5c43`) — verify after rebuild |
| UI-004 | #12 | Canvas UX | Request option to hide/toggle individual component parameter labels (e.g. long `sky130` FET annotations) from the UI without removing properties. | All | Fixed (per-label visibility, verified live on macOS ARM64) |
| SIM-001 | #17 | Sim / Probe [P] | Current `Probe [P]` on `sky130_fd_pr` subcircuit MOSFETs requests `i(M1:B)`/`i(M1:D)` instead of resolving to `ngspice`'s saved `i(@m.xm1.msky130_fd_pr__nfet_g5v0d10v5[id\|is\|ig\|ib])`, and shows a misleading error telling the user to enable `.option savecurrents` even when it is already enabled. | All (verified macOS ARM64) | Fixed on `main` (`a7333ca`) — verify after rebuild |
| WAVE-001 | #18 | FerroWave / Legend (`ferrowave-egui`) | Multi-corner overlay legend overflows/clips off the left edge of the plot with long `sky130A` signal names — even with just 1 signal × 3 corners (`[tt]` hidden). | All (verified macOS ARM64) | Fixed in `FerroWave v0.4.1` (`f255778`) — verified live on macOS ARM64 |
| WAVE-002 | #19 | FerroWave / UX (`ferrowave-egui`) | `Color by corner` toggle works but label/state is ambiguous; unitless `1/ΔX` on DC voltage sweep (`720.7m`); tall multi-corner top cursor HUD. | All (verified macOS ARM64) | Fixed on `main` (`7af98d9`) + `FerroWave v0.4.1` (`f255778`) — verified live on macOS ARM64 |
| WAVE-003 | #20 | FerroWave / Cursors (`ferrowave-egui`) | Left `Cursors` side panel shows only `[tt]` (without corner tag) and drops `[ff]` and `[ss]` in multi-corner overlays, even though top HUD and hover tooltip show all 3 corners. | All (verified macOS ARM64) | Fixed in `FerroWave v0.4.1` (`f255778`) — verified live on macOS ARM64 |
| SIM-002 | #21 | Sim / UX | Feature request: optional setting to automatically activate `Probe [P]` on the schematic after a simulation finishes with plottable waveforms. | All | Fixed on `main` (`33d1ea0`) — verify after rebuild |
| UI-005 | — | Canvas / Zoom | Overnight QA observed canvas zoom at `1%` after a GUI corner run (`F` / Fit did not restore via accessibility tree; not reproduced headlessly). | macOS ARM64 | Needs manual check after rebuild |

## Issue Tracking Recommendation

Track bugs and platform screenshots in **GitHub Issues** (private repo until public cutover) using
the `gh` CLI so both developers and coding assistants can read/create/label issues consistently
across macOS, Windows, and Linux:

- OS labels: `os:macos-arm64`, `os:windows-arm64`, `os:windows-x64`, `os:ubuntu-x64`, `os:ubuntu-arm64`
- Area labels: `area:ui`, `area:sim`, `area:pdk`, `area:hdl`, `area:setup`
