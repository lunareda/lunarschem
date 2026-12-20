# macOS ARM64 (Apple Silicon) — Setup & Toolchain Guide

Tested environment:
- **OS / Arch:** macOS 27.2.1 (`Darwin arm64`)
- **Last updated:** 2026-12-20

---

## 1. Build & Install FerroSchem (Without Bundled `ngspice`)

Status: **Tested**

Builds the native desktop app, CLI, and macOS `.app` / `.dmg` package without running
`scripts/build-ngspice-native.sh`, so you can test clean zero-toolchain behavior first.

```sh
# 1. Build release binaries for Apple silicon
cargo build --release --locked --target aarch64-apple-darwin -p ferroschem-desktop -p ferroschem-cli

# 2. Generate app icons
cargo xtask icons --no-window

# 3. Install cargo-packager (pinned version used in CI)
cargo install --locked cargo-packager --version 0.11.8

# 4. Build .app bundle and .dmg installer
cargo packager --release --target aarch64-apple-darwin -p ferroschem-desktop --formats app,dmg --out-dir dist/packages
```

Install `FerroSchem.app` into `/Applications` (drag from `dist/packages/FerroSchem.app` or mount
`dist/packages/FerroSchem_0.1.0_aarch64.dmg`). Because local/v0.1.0 builds are unsigned, first
launch may require right-click → **Open**.

*(Alternative fast dev install without packaging: copy `target/release/ferroschem-desktop` and
`target/release/ferroschem-cli` into `~/.local/bin/`.)*

---

## 2. Install `ferroschem-cli` Globally

Status: **Tested**

The `.app` bundle already ships `ferroschem-cli` inside `Contents/MacOS/`. Symlink it into a
directory on your `PATH` (no `sudo` required with `~/.local/bin`, and it stays in sync when
`/Applications/FerroSchem.app` is replaced):

```sh
ln -sf /Applications/FerroSchem.app/Contents/MacOS/ferroschem-cli ~/.local/bin/ferroschem-cli

# Verify
which ferroschem-cli
ferroschem-cli doctor
```

*(System-wide alternative: `sudo ln -sf /Applications/FerroSchem.app/Contents/MacOS/ferroschem-cli /usr/local/bin/ferroschem-cli`.)*

---

## 3. Baseline Clean State (No Simulation Toolchains)

Status: **Tested**

- Verified no existing FerroSchem config in `~/Library/Application Support/` or `~/.config/`.
- Verified app installs and launches cleanly without `ngspice`.
- System tools already present on macOS (detected by FerroSchem):
  - `cc` → `/usr/bin/cc` (Xcode Command Line Tools)
  - `tclsh` → `/usr/bin/tclsh`
  - `python3` → `/Users/me/.pyenv/shims/python3` (also `/usr/local/bin/python3` Python 3.13 framework and `/usr/bin/python3`)

---

## 4. `ngspice` (Homebrew)

Status: **Tested**

```sh
brew install ngspice
# (Also provides/pairs with `libngspice` for code models & HDL co-sim bridge)
```

Verified installed paths (`ngspice-47`, KLU solver):
- Binary: `/opt/homebrew/bin/ngspice` → **Detected** by FerroSchem.
- Scripts folder: `/opt/homebrew/share/ngspice/scripts` (contains `spinit`, `vlnggen`, `ghnggen`, `ciderinit`, `spectrum`, `setplot`, `devload`, `devaxis`).
- Code models & co-sim libraries: `/opt/homebrew/lib/ngspice` (from `libngspice`: `analog.cm`, `digital.cm`, `spice2poly.cm`, `table.cm`, `tlines.cm`, `xtradev.cm`, `xtraevt.cm`, `ivlng.so`, `ivlng.vpi`).

### Known Issue (SETUP-001) — *Fixed on `main` (`422b720`), verify after rebuild*

In earlier builds (`522aaac`), **Preferences → Tools** displayed both `ngspice scripts folder`
and `ngspice code model folder` as **`not found`** (`none (found automatically)`) on a standard
Homebrew install even though both folders existed above. Commit `422b720` added automatic folder
discovery next to `ngspice` — rebuild and re-verify in **Preferences → Tools**.

---

## 5. `sky130A` PDK via `ciel`

Status: **Tested** (snapshot `354ca965b3ea7bc881dc849e27f00d1e1d7a2376`)

```sh
# 1. Install ciel (successor to volare)
python3 -m pip install --user --upgrade ciel

# 2. Configure PDK_ROOT (must point to the PARENT folder containing sky130A/)
export PDK_ROOT="$HOME/pdks"
mkdir -p "$PDK_ROOT"
# IMPORTANT on macOS zsh: add to ~/.zprofile so login shells see it too
# (interactive terminals also read ~/.zshrc):
echo 'export PDK_ROOT="$HOME/pdks"' >> ~/.zprofile

# 3. List available sky130 snapshots
ciel ls-remote --pdk-family sky130

# 4. Enable the desired snapshot hash
ciel enable --pdk-family sky130 <OPEN_PDKS_COMMIT_HASH>

# 5. Verify layout and FerroSchem detection
ls "$PDK_ROOT/sky130A/libs.tech/xschem/sky130_fd_pr/" | head
ls "$PDK_ROOT/sky130A/libs.tech/ngspice/sky130.lib.spice"
ferroschem-cli doctor
```

Verified installed layout under `$HOME/pdks`:
- `sky130A` → `ciel/sky130/versions/354ca965b3ea7bc881dc849e27f00d1e1d7a2376/sky130A`
- `sky130B` → `ciel/sky130/versions/354ca965b3ea7bc881dc849e27f00d1e1d7a2376/sky130B`
- `libs.tech/` includes `xschem`, `ngspice`, `magic`, `klayout`, `netgen`, `librelane`, `irsim`, `qflow`, `xcircuit`, `combined`
- `libs.ref/` includes `sky130_fd_pr`, `sky130_fd_sc_hd`, `sky130_fd_sc_hvl`, `sky130_fd_io`, `sky130_ml_xx_hd`, `sky130_sram_macros`
- Key `sky130_fd_pr` devices confirmed:
  - Core `1.8 V`: `nfet_01v8`, `pfet_01v8` (+ `lvt`/`hvt`/`_nf`) — full PVT corners
  - IO `5.0 V / 10.5 V`: `nfet_g5v0d10v5`, `pfet_g5v0d10v5` (+ `_nf`) — full PVT corners
  - HV `5.0 V / 16.0 V`: `nfet_g5v0d16v0`, `pfet_g5v0d16v0` — subcircuit/`tt` models only
  - HV `20.0 V`: `nfet_20v0`, `pfet_20v0` — subcircuit models only

### Known Issue (SETUP-003) — *Fixed on `main` (`422b720`), verify after rebuild*

On macOS `zsh`, `export PDK_ROOT="$HOME/pdks"` placed only in `~/.zshrc` is **not** loaded by
login shells (`zsh -lc`). Putting it in `~/.zprofile` ensures login shells see it too. Commit
`422b720` updated FerroSchem to discover `PDK_ROOT` from the login shell or home directory and
resolve `ngspice` per run — rebuild and re-verify launching `FerroSchem.app` from Finder/Spotlight.

---

## 6. Optional Additional Toolchains (Pending)

To be tested one by one and recorded here with exact commands, paths, and FerroSchem detection
status:

- [ ] `iverilog` + `vvp` (Icarus Verilog + ngspice `ivlng` co-sim)
- [ ] `verilator`
- [ ] `ghdl`
- [ ] `openvaf` (Verilog-A / OSDI)
- [ ] `netgen` (LVS)
- [ ] `magic`, `xschem`, `klayout` verification with FerroSchem UI & CLI
