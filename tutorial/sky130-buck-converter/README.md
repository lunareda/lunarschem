# Sky130A Mixed-Signal Synchronous Buck Converter — Tutorial & Progress Log

A complete, from-scratch mixed-signal PMIC design built in **FerroSchem** using the open-source
**SkyWater `sky130A`** PDK (`ciel` snapshot `354ca965b3ea7bc881dc849e27f00d1e1d7a2376`),
`ngspice-47`, and **XSPICE / Icarus Verilog** for digital control blocks.

Designed as both:
1. A **pro-level end-to-end verification** of FerroSchem (PDK loading, hierarchy, DC/AC/tran
   sweeps, corners, FerroWave probing, and mixed-signal co-simulation).
2. A structured **YouTube tutorial series** — from bare transistor characterization to a
   closed-loop Peak Current-Mode Control (PCMC) buck converter.

> **Style note:** Adapted from a 5 V/10 V GF180MCU PMIC buck architecture into a clean `sky130A`
> **1.8 V core logic / 5.0 V power domain** mixed-signal design using a **PMOS high-side** and
> **NMOS low-side** power stage (no bootstrap required; full PVT corner coverage with
> `g5v0d10v5`).

---

## Core System Specifications

| Parameter | Symbol | Target Value | Unit | Condition / Note |
| :--- | :--- | :---: | :---: | :--- |
| **Process / PDK** | PDK | **`sky130A`** | — | `ciel` snapshot `354ca965b3ea7bc881dc849e27f00d1e1d7a2376` |
| **Input Supply Rail** | `VIN` | **5.0** | V | `g5v0d10v5` 5 V IO domain (safe SOA, no 10 V boot stress) |
| **Output Target Voltage** | `VOUT` | **3.3** | V | Nominal buck output (`D ≈ 0.66`) |
| **Low-Voltage Logic Supply** | `VDDL` | **1.8** | V | Core control domain (`nfet_01v8` / `pfet_01v8`) |
| **System Ground** | `VSS` | **0.0** | V | Shared control and power ground reference |
| **Power Stage Topology** | — | **PMOS HS + NMOS LS** | — | `pfet_g5v0d10v5` HS, `nfet_g5v0d10v5` LS (no bootstrap) |
| **Switching Frequency** | `f_sw` | **2.2** | MHz | Period `T_sw ≈ 454.55 ns` |
| **Load Current Range** | `I_LOAD` | **0.1 – 0.5** | A | Continuous Conduction Mode (CCM) |
| **Inductor** | `L` | **4.7** *(TBD after Phase 2)* | µH | Target `ΔI_L ≈ 30–40%` of `I_LOAD,max` (`~160–200 mA`) |
| **Output Capacitor** | `C_OUT` | **10 – 22** *(TBD after Phase 2)* | µF | Target `ΔV_OUT ≤ 33 mV` (1% of 3.3 V) |
| **Output Voltage Ripple** | `ΔV_OUT` | **≤ 33** | mV | Steady-state CCM at 500 mA |
| **Target Peak Efficiency** | `η` | **≥ 85** *(refine after Phase 2)* | % | Full transistor power stage + driver loss |
| **Level Shifter Delay** | `t_pd` | **≤ 2.0** | ns | `1.8 V → 5.0 V` avg `(t_pd,r + t_pd,f)/2` |
| **HS vs. LS Delay Mismatch** | `|Δt_pd|` | **< 0.3** | ns | Matched via replica/dummy LS in low-side path |
| **Dead-Time Tuning Range** | `t_dead` | **0.5 – 5.0** | ns | Non-overlapping HS/LS break-before-make |
| **UVLO Threshold** | `V_UVLO` | **~1.4–1.5 (`VDDL`) / ~3.8–4.2 (`VIN`)** | V | Holds power switches OFF during power-up |
| **Loop Bandwidth / Phase Margin** | `f_c / PM` | **150 – 250 kHz / ≥ 55°** | — | Type-II compensator with slope compensation |

### Initial First-Order Buck Math (`VIN = 5.0 V`, `VOUT = 3.3 V`, `f_sw = 2.2 MHz`)

- Duty cycle (ideal): `D = VOUT / VIN = 3.3 / 5.0 = 0.66` (`t_ON ≈ 300 ns`, `t_OFF ≈ 154.5 ns`)
- Inductor ripple with `L = 4.7 µH`:
  `ΔI_L = (VIN - VOUT) · D / (L · f_sw) = (1.7 × 0.66) / (4.7e-6 × 2.2e6) ≈ 108.5 mA`
  - That is `~21.7%` of `500 mA` (great low-ripple CCM margin even down to `~55 mA` load!).
  - If you prefer `~35%` ripple (`~175 mA`), `L = 2.2–3.3 µH` gives a smaller inductor and faster load step.
- Output cap voltage ripple (ideal, ignoring ESR) for `L = 4.7 µH`, `C = 10 µF`:
  `ΔV_OUT = ΔI_L / (8 · f_sw · C) = 0.1085 / (8 × 2.2e6 × 10e-6) ≈ 0.6 mV` (ESR dominates in practice — we will model ESR explicitly in Phase 2!).
- Note on **Peak Current-Mode Control (PCMC)**: Because `D = 0.66 > 0.5`, **slope compensation is mandatory** to prevent subharmonic oscillation! (Fantastic teaching moment for the YouTube video.)

---

## Mixed-Signal Architecture (Analog PDK + XSPICE / Icarus Verilog)

```mermaid
flowchart LR
    subgraph CTRL_DIG["Digital Control (XSPICE / Icarus Verilog, 1.8 V)"]
        SR["PWM SR Latch &amp; Clock"]
        DT["Programmable Dead-Time<br/>&amp; Shoot-Through Guard"]
    end

    subgraph CTRL_ANA["Analog Control (sky130A 1.8 V / 5.0 V)"]
        ERR["Error Amp + Type-II Comp<br/>&amp; Soft-Start"]
        CMP["PWM Comparator +<br/>Slope Compensation"]
        UVLO["UVLO Startup<br/>Protection"]
    end

    subgraph HV_DRV["Domain Crossing &amp; Drivers (sky130A 1.8 V -> 5.0 V)"]
        UPLS["Up Level Shifter (HS)<br/>+ Matched Dummy (LS)"]
        DRV["Skewed Tapered<br/>5 V Gate Drivers"]
    end

    subgraph PWR["Synchronous Power Stage (5.0 V -> 3.3 V)"]
        HS["PMOS High-Side<br/>pfet_g5v0d10v5"]
        LS["NMOS Low-Side<br/>nfet_g5v0d10v5"]
        LC["L / C_OUT / ESR / Load"]
    end

    LC -->|"FB Divider"| ERR
    ERR --> CMP
    LC -->|"Current Sense"| CMP
    CMP --> SR
    UVLO -->|"EN"| DT
    SR --> DT
    DT -->|"HS_LV / LS_LV"| UPLS
    UPLS --> DRV
    DRV --> HS
    DRV --> LS
    HS --> LC
    LS --> LC
```

**Why this split is awesome for both learning and testing FerroSchem:**
- **Transistor-level `sky130A`:** Power FETs, gate drivers, `1.8 V → 5.0 V` up level shifter (+ matched dummy), UVLO, error amp/comparator (and an optional transistor-level `1.8 V` INV/NAND/NOR reference check).
- **XSPICE / Icarus Verilog digital blocks:** SR latch, dead-time state machine, configurable delay counter, and enable/UVLO gating logic — exercising `iverilog`, `vvp`, `ivlng`, and XSPICE bridges (`adc_bridge` / `dac_bridge`) inside FerroSchem!

*(Note: verify `iverilog` + `vvp` installation when we reach Phase 4 and log the steps in [macos-arm64.md](../../plan/setup-guides/macos-arm64.md).)*

---

## Roadmap & Progress Tracker

| Phase | Guide | Goal | Digital / Analog Split | Status |
| :--- | :--- | :--- | :--- | :--- |
| **Phase 0** | [macos-arm64.md](../../plan/setup-guides/macos-arm64.md) | Fresh FerroSchem + `ngspice` + `sky130A` (`ciel`) | Tool setup | **Done** |
| **Phase 1** | [docs/phase-01-characterization.md](./docs/phase-01-characterization.md) | Characterize `01v8` & `g5v0d10v5` FETs (`V_th`, `I_D`, `R_on`, `Q_g`) across `tt`/`ss`/`ff` | Analog PDK | **In progress** |
| **Phase 2** | *phase-02-power-stage.md (to create)* | Ideal buck → real PMOS/NMOS `sky130A` power stage, `L`/`C` + ESR, efficiency | Analog PDK | Pending |
| **Phase 3** | *phase-03-gate-drivers.md (to create)* | Tapered/skewed `5 V` gate drivers sized from Phase 1 `Q_g` & `t_r`/`t_f` | Analog PDK | Pending |
| **Phase 4** | *phase-04-level-shifter-and-digital.md (to create)* | `1.8 V → 5.0 V` Up LS (+ dummy), UVLO, + XSPICE/Icarus Verilog dead-time & SR latch | Mixed-Signal (`sky130A` + XSPICE/Verilog) | Pending |
| **Phase 5** | *phase-05-closed-loop-pcmc.md (to create)* | Closed-loop PCMC (`D > 0.5` slope comp!), soft-start, load step, loop stability | Full Mixed-Signal | Pending |

---

## YouTube Tutorial Episode Outline

1. **Ep 1 — Zero to `sky130A` in FerroSchem:** Installing FerroSchem, `ngspice`, and `sky130A` via `ciel`; exploring `g5v0d10v5` vs `01v8`.
2. **Ep 2 — Sizing Real Silicon Switches (Phase 1):** DC curves, `R_on` vs. width, `Q_g` trade-off, and PVT corners (`tt`/`ss`/`ff`).
3. **Ep 3 — Building the 5 V → 3.3 V Synchronous Power Stage (Phase 2):** Ideal vs. real FETs, switching node dead-time, ripple, and efficiency.
4. **Ep 4 — Gate Drivers Without Shoot-Through (Phase 3):** Sizing tapered inverter chains for fast edges and minimal switching loss.
5. **Ep 5 — Crossing Voltage Domains + Mixed-Signal Digital (Phase 4):** `1.8 V → 5.0 V` level shifter, dummy matching, UVLO, and **Icarus Verilog / XSPICE** dead-time controller co-simulation.
6. **Ep 6 — Closing the Loop with Peak Current-Mode Control (Phase 5):** Why `D = 0.66` oscillates without slope compensation, Type-II loop tuning, soft-start, and load transients.

---

## Workspace & Golden-File Discipline

- Keep your design workspace in its own folder (e.g. `~/ferroschem-projects/sky130_buck/`).
- Organize sheets cleanly:
  - `char/` — Phase 1 testbenches (`char_nmos_01v8.fsch`, `char_pmos_g5v0.fsch`, etc.)
  - `blocks/` — reusable subcircuits & symbols (`power_stage.fsch`, `gate_driver.fsch`, `up_ls.fsch`, `uvlo.fsch`, `digital_ctrl.v`)
  - `tb/` — block testbenches and `top_buck_pcmc_tb.fsch`
- Record every measured value in the corresponding `phase-XX-*.md` file so the tutorial numbers stay 100% real and reproducible.
