# Phase 1: `sky130A` Device Characterization

> **Goal:** Before placing a single power switch or gate driver, measure the real behavior of our
> `sky130A` transistors across corners (`tt`, `ss`, `ff`) so every width `W`, length `L`, and
> driver ratio in Phases 2–5 is grounded in real data — not guesses.

---

## 0. Setup Check Inside FerroSchem

1. Open **FerroSchem Desktop** → **Preferences → Tools**.
2. Confirm **PDK root folder** points to `/Users/me/pdks` (or is detected from `PDK_ROOT` in `~/.zprofile`).
3. Create a dedicated workspace folder (e.g. `~/ferroschem-projects/sky130_buck/` with subfolders `char/`, `blocks/`, `tb/`).
4. Open the **Component Picker** and verify you can browse and place `sky130_fd_pr` symbols:
   - `nfet_01v8`, `pfet_01v8` (1.8 V core logic / analog)
   - `nfet_g5v0d10v5`, `pfet_g5v0d10v5` (5.0 V power stage, drivers, HV side of level shifter)
   - `corner.sym` (selects `sky130.lib.spice` corner, e.g. `tt`)

*(Log any UI/PDK-discovery quirks you notice while doing this — real UX feedback helps v0.1.0!)*

---

## 1. Devices to Characterize

| Device | Domain | Typical `L` | Purpose in Buck Converter |
| :--- | :--- | :---: | :--- |
| `sky130_fd_pr__nfet_01v8` | 1.8 V | `0.15 µm` (min) / `0.5 µm` (analog) | Core logic reference, comparator/error amp, LV side of level shifter |
| `sky130_fd_pr__pfet_01v8` | 1.8 V | `0.15 µm` (min) / `0.5 µm` (analog) | Core logic reference, current mirrors, error amp |
| `sky130_fd_pr__nfet_g5v0d10v5` | 5.0 V | `0.50 µm` (min for 5 V!) | **Low-side power FET**, 5 V gate driver pull-down, HV level shifter pull-down |
| `sky130_fd_pr__pfet_g5v0d10v5` | 5.0 V | `0.50 µm` (min for 5 V!) | **High-side power FET**, 5 V gate driver pull-up, HV cross-coupled latch |

> **Remember the `sky130A` minimum length:** Core `01v8` devices go down to `L = 0.15 µm`, while
> thick-oxide `g5v0d10v5` devices start at **`L = 0.50 µm`**. Always check the symbol's default
> `L` and `W` properties after placing!

---

## 2. Testbenches to Build (You Drive!)

### 1A. Transfer Curves (`I_D` vs. `V_GS`) — Find `V_th` and Mobility Ratio

Schematic: `char/char_vgs_sweep.fsch`
- Place one `nfet_g5v0d10v5` (e.g. `W=10, L=0.5, nf=1`) with:
  - `S = 0`, `B = 0`
  - `D = vdd_d` (`5.0 V` for `g5v0d10v5`, `1.8 V` for `01v8`)
  - `G = vgs` (`DC 0`)
- Add `corner.sym` set to `tt` (pointing to your `sky130.lib.spice`).
- Add simulation directive:
  ```spice
  .dc Vgs 0 5 0.02
  ```
- Repeat for `pfet_g5v0d10v5` (`S = B = 5.0 V`, sweep `V_SG` from `0` to `5 V`, i.e., `Vg` from `5` down to `0`).
- **What to check:**
  - Read `V_th` (e.g. from `gm_max` intercept or `I_D = 1 µA · W/L` criterion).
  - Compare `I_D` of NMOS vs. PMOS at equal `W/L` and `|V_GS| = 5.0 V` → this ratio (`μ_n / μ_p`) tells you how much **wider** the high-side PMOS must be than the low-side NMOS for balanced `R_on`!
- **Repeat at `ss` and `ff` corners** (watch `I_D` drop at `ss`!).

### 1B. Output Curves (`I_D` vs. `V_DS`) & Power FET `R_on` Extraction

Schematic: `char/char_rds_on.fsch`
- Fix `V_GS = 5.0 V` (full drive) for `nfet_g5v0d10v5` (and `|V_GS| = 5.0 V` for `pfet_g5v0d10v5`).
- Sweep `V_DS` from `0` to `0.5 V` in `5 mV` steps (deep triode region, where power switches operate when ON!):
  ```spice
  .dc Vds 0 0.5 0.005
  ```
- Compute normalized **on-resistance × width** (a super useful PMIC metric!):
  `R_on · W = (V_DS / I_D) · W_total` (in `Ω·mm` or `Ω·µm`)
- **Target sizing rule of thumb for `500 mA` load:**
  - Suppose you budget **`R_on ≈ 150–250 mΩ`** per switch (`I²R` loss at `0.5 A` is `37.5–62.5 mW`, which is `~2–4%` of `1.65 W` output power!).
  - From your measured `R_on · W`, immediately compute required total width:
    `W_total ≈ (R_on · W) / R_on_target`
  - **YouTube tip:** Also compute `P_cond = I_LOAD² · R_on` vs. `P_sw ≈ C_g · V_G² · f_sw` to show the classic **PMIC optimal-width U-curve**!

### 1C. Gate Charge (`Q_g`) / Effective Gate Capacitance (`C_g`)

Schematic: `char/char_qg.fsch`
- Drive the gate of your candidate power FET (with `D` connected to `5.0 V` through load or resistor / voltage source) using a constant current source `I_g = 1 mA` (or `100 µA`).
- Run a `.tran` until `V_G` reaches `5.0 V`.
- Plot `V_G` vs. **`t · I_g`** (total charge `Q_g` in `nC`!) — you'll see the classic **three regions**:
  1. `C_gs` ramp up to `V_th`
  2. **Miller plateau** (flat `V_G` while `V_DS` collapses!)
  3. Final ramp to `5.0 V`
- From `Q_g` at `V_G = 5.0 V`, you know the **exact gate-drive charge** needed in Phase 3:
  - Average gate-drive power: `P_drv = Q_g · V_G · f_sw`
  - Peak gate current for target edge time `t_r`: `I_drv ≈ Q_g / t_r`

### 1D. Quick `01v8` Sanity Sweep (for `1.8 V` logic & level shifter)

- Measure `I_D` and `V_th` for `nfet_01v8` and `pfet_01v8` at `V_DD = 1.8 V`, `L = 0.15 µm`, so you have the `1.8 V` `W_p / W_n` ratio ready for Phase 4.

---

## 3. Characterization Results Table *(fill in as you measure!)*

### `g5v0d10v5` (5.0 V Power & Driver Devices, `L = 0.50 µm`)

> **Corner naming:** First letter = **NMOS**, second letter = **PMOS** (`t` = typical, `f` = fast, `s` = slow).
> Standard PVT corners used here: `tt` @ `27°C`, `ff` @ `-40°C`, `ss` @ `125°C`.
> `V_th` extracted at `I_D = 1 µA · (W/L) = 20 µA` (`V_DS = 5.0 V`).

| Device | Corner / Temp | `W` (µm) | `V_th` (V) | `I_D` @ `|V_GS|=5V, |V_DS|=0.1V` (mA) | `R_on` (Ω) | `R_on · W` (Ω·µm) | `Q_g` @ 5 V (pC) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `nfet_g5v0d10v5` | `tt` / `27°C` | `10` | `0.795` | `0.607` | `164.7` | `1647` | *(pending 1C)* |
| `nfet_g5v0d10v5` | `ff` / `-40°C` | `10` | `0.790` | `0.840` | `119.0` | `1190` | *(pending 1C)* |
| `nfet_g5v0d10v5` | `ss` / `125°C` | `10` | `0.770` | `0.391` | `256.1` | `2561` | *(pending 1C)* |
| `pfet_g5v0d10v5` | `tt` / `27°C` | `10` | `1.038` | `0.211` | `474.0` | `4740` | *(pending 1C)* |
| `pfet_g5v0d10v5` | `ff` / `-40°C` | `10` | `1.051` | `0.293` | `341.7` | `3417` | *(pending 1C)* |
| `pfet_g5v0d10v5` | `ss` / `125°C` | `10` | `0.980` | `0.145` | `691.0` | `6910` | *(pending 1C)* |

> *Notes:* `V_th` is `|V_th|` at `I_D = 20 µA`, `V_SD = 5.0 V`. `I_D(5V, 5V)` for `pfet_g5v0d10v5`:
> `3.568 mA` (`tt`/`27°C`), `4.289 mA` (`ff`/`-40°C`), `2.847 mA` (`ss`/`125°C`).
> `R_on` (`|V_DS| = 0.1 V`) values pre-checked in `ngspice` — confirm on your `1B` sweep plot.

### Derived Power-Stage Width Estimates (Target `I_LOAD = 0.5 A`)

- Target `R_on,HS` (`pfet_g5v0d10v5`): `______ mΩ` → `W_total,HS = ______ mm` (e.g. `m × nf × W_finger`)
- Target `R_on,LS` (`nfet_g5v0d10v5`): `______ mΩ` → `W_total,LS = ______ mm`
- Mobility / `R_on` ratio (`R_on·W_p / R_on·W_n`): **`2.88×`** (`tt`/`27°C`), **`2.87×`** (`ff`/`-40°C`), **`2.70×`** (`ss`/`125°C`)

### `01v8` (1.8 V Core Logic Reference, `L = 0.15 µm`, `T = 27°C`)

| Device | Corner | `W` (µm) | `V_th` (V) | `I_D,sat` @ `1.8 V` (µA) | `W_p / W_n` ratio |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `nfet_01v8` | `tt` | | | | — |
| `pfet_01v8` | `tt` | | | | |

---

## 4. FerroSchem Features to Test in Phase 1

- [ ] Setting `PDK root folder` in **Preferences → Tools** and browsing `sky130_fd_pr` in Component Picker
- [ ] Placing `nfet_g5v0d10v5`, `pfet_g5v0d10v5`, `corner.sym`, and independent sources
- [ ] Running `.dc` sweeps and plotting `I_D` vs `V_GS` / `V_DS` in **FerroWave**
- [ ] Measuring slope/value directly with FerroWave **A/B cursors** and trace math (e.g. `v(vd)/abs(i(Vds))` for `R_on`!)
- [ ] Switching corners (`tt` → `ss` → `ff`) and comparing curves (multi-corner overlay if testing)
- [ ] Running `.tran` gate-charge sweep and checking `Q_g` Miller plateau

---

## 5. YouTube Shot List (Ep 2)

- [ ] Side-by-side `I_D`-`V_GS` curve showing `nfet_g5v0d10v5` vs `pfet_g5v0d10v5` (`tt`/`ss`/`ff`)
- [ ] FerroWave trace math plot computing `R_on` live from `V_DS / I_D`
- [ ] `Q_g` Miller plateau waveform explaining why power FET sizing balances conduction vs. switching loss
