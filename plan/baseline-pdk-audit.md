# Baseline PDK Audit Report (Phase 0)

> **Date:** 2026-12-04  
> **Scope:** Read-only empirical inventory of local open-source PDKs (`/Users/me/pdks`), local EDA binaries, and baseline `ferroschem-cli netlist` + golden `xschem` diffs prior to M9–M12 implementation.

---

## 1. Local EDA Tool Inventory

| Tool | Location | Observed Version / Notes | Role in FerroSchem |
|---|---|---|---|
| `xschem` | `/opt/xschem/bin/xschem` | `3.4.7` (previously `3.4.8RC` on 2026-12-04; confirmed `XSCHEM V3.4.7` on 2026-12-08) | Golden netlist & symbol/Tcl oracle |
| `ngspice` | `/opt/homebrew/bin/ngspice` | `47` (Homebrew; `versions.txt` lists `43`) | Native SPICE simulator + OSDI host |
| `magic` | `/opt/magic/bin/magic` | `8.3.589` (`ext2spice`, `ext2sim`) | DRC, LVS extraction, PEX |
| `klayout` | `/opt/homebrew/bin/klayout` | `0.30.5` | DRC/LVS decks, `.lyrdb`, GDSII |
| `netgen` | `/Users/me/.local/bin/netgen` | Installed | LVS comparison (`comp.out`) |
| `tclsh` | `/usr/bin/tclsh` | System Tcl | Optional Desktop fallback reference |
| `python3` | `/usr/bin/python3` | System Python (`versions.txt` lists `3.10.12`) | Python SDK / Desktop script runner |
| `docker` | `/usr/local/bin/docker` | Installed | Reproducible `ngspice-wasm` / CI containers |
| `openvaf` | *(not in `PATH`)* | Listed in `versions.txt` (`23.5.0`) | Verilog-A → `.osdi` compilation |

---

## 2. Local PDK Corpus Inventory (`/Users/me/pdks`)

| PDK | `.sym` Files | `.sch` Files | `tcleval(` Hits | Unique `tcleval` Prefixes | Key Config / Signoff Files |
|---|---:|---:|---:|---:|---|
| `sky130A` | 684 | 96 | 73 | 45 | `libs.tech/xschem/xschemrc`, `libs.tech/ngspice/spinit`, `libs.tech/netgen/{setup.tcl,sky130A_setup.tcl}` |
| `ihp-sg13g2` | 156 | 108 | 95 | 21 | `libs.tech/xschem/xschemrc`, `libs.tech/ngspice/.spiceinit` (`6` `.osdi` models), `libs.tech/netgen/ihp-sg13g2_setup.tcl` |
| `gf180mcuD` | 194 | 59 | 136 | 4 | `libs.tech/xschem/xschemrc`, `libs.tech/ngspice/.spiceinit`, `libs.tech/netgen/{setup.tcl,gf180mcuD_setup.tcl}` |
| **Total** | **1,034** | **263** | **304** | **70** | Full 3-PDK xschem + ngspice + netgen stack |

### Notable Large & Complex PDK Testbenches Found
- `sky130A`: `top.sch` (220,118 B), `test_carry_lookahead.sch` (126,364 B), `test_multisim.sch` (115,942 B), `test_hvl_cells.sch` (55,106 B), `test_comparator.sch` (28,141 B), `tb_bandgap.sch`, `test_lvs_ignore.sch`, `test_generators.sch`, `test_stdcells.sch`.
- `ihp-sg13g2`: `sg13g2_tests_xyce/IHP_testcases.sch`, `sg13g2_tests/sp_mim_cap.sch`, RF/HBT/MOS/varactor/OSDI-backed testbenches (`psp103.osdi`, `psp103_nqs.osdi`, `r3_cmc.osdi`, `mosvar.osdi`, `cap_cmomi.osdi`, `cap_cmomf.osdi`).
- `gf180mcuD`: `tests/0_top.sch`, `test_nfet_*`, `test_cap_*`, `test_diode_*`, `test_npn_*`, and `display_fet_params` annotator testbenches.

### Observed `tcleval(...)` & Tcl Patterns Across the 3 PDKs
1. **Model/include blocks:** `format="tcleval( @value )"` containing `$::SKYWATER_MODELS`, `$::SKYWATER_STDCELLS`, `$::MODELS_NGSPICE`, `$::PDK_ROOT`, `$::GF180MCU_MODELS`.
2. **Computed device geometry/parasitics:** `[to_eng [ev { ... }]]`, `[ev7 { ... }]`, referencing `@W`, `@L`, `@MF`, `@VM`, `@mult`, `@rw`, `@El`.
3. **Conditional netlisting:** `[if {$IGNORE == 1} {return {true}} else {return {false}}]`.
4. **Symbol/instance property queries & annotations:** `[xschem getprop symbol @symref @model]`, `[display_fet_params @ref ]`, `[to_eng [ngspice::get_node [subst -nocommand ...]]]`.
5. **`xschemrc` setup:** `set XSCHEM_LIBRARY_PATH`, `append`, `array unset dircolor`, `set dircolor(...)`, `[file dirname [file normalize [info script]]]`, `[info exists ::env(...)]`, `proc sky130_sch_expand`, `proc sky130_save_fet_params`, `proc sky130_display_fet_params`, `proc sky130_menupdk`, `set user_startup_commands`.

---

## 3. Baseline `ferroschem-cli netlist` Break-Test Results

Command run across all 263 `.sch` files with `--lib <pdk>/libs.tech/xschem --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices`:

| PDK | Tested `.sch` | Clean | Failing / Gaps | Clean % | Failure / Gap Breakdown |
|---|---:|---:|---:|---:|---|
| `sky130A` | 96 | 56 | 40 | 58.3% | `37` `unexpanded_tcleval,unexpanded_tcl_var`; `2` `unexpanded_tcleval`; `1` bus width mismatch (`C3[255:0]` pin `p`: expected 256, got 32) |
| `ihp-sg13g2` | 108 | 6 | 102 | 5.6% | `38` `unexpanded_tcleval,unexpanded_tcl_var`; `36` `unexpanded_tcleval`; `27` + `1` subcircuit syntax error: `unclosed double quote '"' in property string` |
| `gf180mcuD` | 59 | 1 | 58 | 1.7% | `58` `unexpanded_tcleval,unexpanded_tcl_var` |
| **Total** | **263** | **63** | **200** | **24.0%** | **200 schematics blocked before simulation** |

---

## 4. Eight Root-Cause Compatibility Gaps Surfaced by Golden `xschem` Diffs

Golden diffs compared `/opt/xschem/bin/xschem -n -s -q -x --rcfile <sky130A>/xschemrc` against `ferroschem-cli netlist` on `sky130_tests/tb_bandgap.sch`, `sky130_tests/test_nmos.sch`, and `sky130_tests/test_lvs_ignore.sch`, plus direct inspection of `ihp-sg13g2/libs.tech/xschem/sg13g2_tests/sp_mim_cap.sch`:

| # | Root Cause | Concrete Evidence Observed | Target Milestone |
|---|---|---|---|
| **1** | **Unexpanded `tcleval(...)`, Tcl vars & PDK procs** | `171` schematics emit literal `tcleval( @value )`, `$::SKYWATER_MODELS`, `$::MODELS_NGSPICE`, `[ev ...]`, `[ev7 ...]`, `[to_eng ...]`, `[if ...]`. `xschemrc` is never loaded. | **M9** (`crates/script`) |
| **2** | **Non-recursive `@token` & missing `expr(...)` evaluation** | In `test_lvs_ignore.sch`, FerroSchem emitted `ad=expr('int((@nf + 1)/2) * @W / @nf * 0.29')` verbatim, whereas `xschem` expanded `@nf`/`@W` inside `expr(...)` to `ad='int((1 + 1)/2) * W_N / 1 * 0.29'`, and in `test_nmos.sch` evaluated constant expressions to `ad=0.29`. | **M10A** (also assisted by M9 `ev`/`expr`) |
| **3** | **Subcircuit `extra=` ports omitted & `m=1` leaking into `.subckt`** | In `test_lvs_ignore.sch`, `xschem` emitted `.subckt not y a VCCPIN VSSPIN     W_N=1 L_N=0.15 W_P=2 L_P=0.15` (including `extra="VCCPIN VSSPIN"` ports, omitting `m=1`), whereas FerroSchem emitted `.subckt not y a m=1 W_N=1 L_N=0.15 W_P=2 L_P=0.15`. | **M10A** (`crates/netlist`) |
| **4** | **`v { ... }` header parser rejecting quotes in license comments** | `28` IHP SG13G2 `.sch` files (e.g. `sp_mim_cap.sch`, `IHP_testcases.sch`) have Apache-2.0 `"License"` / `"AS IS"` comments inside `v { ... }`, triggering `syntax error: unclosed double quote '"' in property string` when properties are parsed from `v`. | **M10A** (`crates/format`) |
| **5** | **Modulo array-instance bus distribution mismatch** | `sky130A` fails with `bus width mismatch on C3[255:0] pin p: expected 256, got 32`. `xschem` maps narrower bus nets modulo-repeatedly onto wider vectorized instances when widths are integer multiples. | **M10A** (`crates/netlist`) |
| **6** | **`@savecurrent` / `lab_pin` whitespace & casing normalization** | In `tb_bandgap.sch` / `test_nmos.sch` / `test_lvs_ignore.sch`, FerroSchem emits `.save v( DP )` and `.save I(Vmeas)` while `xschem` emits `.save v(dp)` and `.save i(vmeas)`. | **M10A** (`crates/netlist`) |
| **7** | **Missing `lvs_ignore` / `lvs_netlist` top-level `.subckt` mode** | `test_lvs_ignore.sch` and LVS signoff require filtering `lvs_ignore` elements and wrapping top-level schematics cleanly for Netgen/Magic/KLayout LVS. | **M10A / M11** |
| **8** | **PDK `.spiceinit` / `spinit` & OSDI auto-staging missing in `crates/sim`** | Sky130 requires `ngbehavior=hsa`, `skywaterpdk`, `ng_nomodcheck`, `option klu`; IHP SG13G2 requires `sourcepath` and `osdi` pre-loads (`psp103.osdi`, `r3_cmc.osdi`, etc.). | **M9** (`crates/sim`) |

---

## 5. Progress Tracker (Updated Each Fix Cycle)

| Milestone / Pass | `sky130A` Clean | `ihp-sg13g2` Clean | `gf180mcuD` Clean | Notes |
|---|---:|---:|---:|---|
| **Phase 0 Baseline (2026-12-04)** | `56 / 96` (58.3%) | `6 / 108` (5.6%) | `1 / 59` (1.7%) | Baseline prior to M9 (`63 / 263`, 24.0%); 8 root-cause gaps logged above |
| **Post-M9 Phase 3A (2026-12-04)** | `86 / 96` (89.6%) | `80 / 108` (74.1%) | `59 / 59` (100.0%) | **225 / 263 (85.6%)** with `--strict`; remaining: 28 `v { ... }` quote parse errors (`ihp-sg13g2`), 1 bus width (`C3[255:0]`), 9 `sky130A` missing `env(PDK_ROOT)`/`IGNORE` |
| **Post-M10A Phase 1 (2026-12-06)** | `95 / 96` (99.0%) `--strict`; `96 / 96` (100.0%) default | `108 / 108` (100.0%) | `59 / 59` (100.0%) | **262 / 263 (99.6%)** `--strict` (`263 / 263` default): fixed stray `"` property quotes, modulo bus mapping (`C3[255:0]`), recursive `@token` + `expr()`, `extra=`/`m=` filtering, `.save`/`@savecurrent` casing/spacing, `spice_sym_def`, `lvs_netlist`/`lvs_ignore`/`short`; only GUI-interactive `sky130_tests/test_short_option.sch` fails `--strict` on unset `$IGNORE` |
| **Post-M10B Batch 1 (2026-12-08)** | Targeted PDK + `ngspice` + Web QA (`top.sch`, `all_sky130_gates`, `counter`, `audiodac`, `tb_bandgap`) | Targeted PDK (`IHP_testcases`, `sp_mim_cap`) | Targeted PDK (`0_top.sch`) | Fixed all 6 `P0`+`P1` findings (`M10B-020`, `001`, `002`, `006`, `009`, `016`) + `RQ-002` hint; full 263-PDK sweep queued for Batch 3 Release Gate |
| **Post-M10B (Release Gate, 2026-12-08)** | `96 / 96` (100.0%) default; `94 / 96` (97.9%) `--strict` | `108 / 108` (100.0%) default & `--strict` | `59 / 59` (100.0%) default & `--strict` | **263 / 263 (100.0%)** default, **261 / 263 (99.2%)** `--strict` (`sky130_tests/test_short_option.sch` + `top.sch` fail `--strict` only on GUI-interactive `$IGNORE`); 2 IHP gallery sheets cleanly surface missing `sg13g2_Corner.sym` diagnostics; all 24 M10B findings (`P0`–`P3`) resolved |
