# FerroSchem M10B QA Report — Real-PDK & Large-Circuit Torture Testing

> **Milestone:** **M10B — Real-PDK & Large-Circuit Break-Debug-Fix-Repeat Loop**  
> **Repo Root:** `/Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem`  
> **Baseline Commit:** `d826b1a` (`M10A` Complete)  
> **QA Workspace / Artifacts:** `/tmp/ferroschem-m10b-qa/`  
> **PDK Corpus Root:** `/Users/me/pdks` (`sky130A`, `ihp-sg13g2`, `gf180mcuD`)  
> **Status:** `M10B COMPLETE — ALL BATCHES VERIFIED` (Update this header and the Phase Dashboard as each batch completes)

---

## QA Agent Operating Rules (Mandatory)

1. **Read-only on product source code & Git history:**
   - **ONLY write to** `plan/m10b-qa-report.md` and scratch files inside `/tmp/ferroschem-m10b-qa/`.
   - **NEVER edit** `crates/`, `apps/`, `python/`, `xtask/`, `docs/`, `Cargo.toml`, or any other file in the repo. If you hit a bug, log it with a minimal reproducer—do NOT fix it yourself.
   - **NEVER run** `git commit`, `git push`, `git tag`, `git checkout`, `git reset`, or `git clean`.
2. **Update this report phase-by-phase:**
   - Execute phases in order: `QA-0` → `QA-1` → `QA-2` → `QA-3` → `QA-4` → `QA-5` → `QA-6`.
   - At the start of a phase, mark its row `IN PROGRESS` in the Phase Dashboard below.
   - At the end of **every phase**, fill in that phase's **Observations / Repro Details**, update the **Phase Dashboard**, append all issues to the **Detailed Findings Log**, and populate **Suspicious / Retest Queue** before moving on.
3. **No fabricated or guessed results:**
   - Never report a command as `PASS` unless you ran it in this session and observed exit code `0` and expected output.
   - Every finding or metric MUST record: exact command, exit code, observed stdout/stderr snippet (verbatim), elapsed timing where relevant, and `/tmp/ferroschem-m10b-qa/...` artifact path.
   - Keep `cargo test` commands aware of local OS sandbox rules if running sandboxed: loopback TCP crates (`ferroschem-mcp`, `ferroschem-cli`, `ferroschem-desktop`) and local EDA binaries outside the workspace may require unsandboxed execution—report clearly if anything was blocked by permissions.
4. **Severity & Tagging Classification:**
   - `[P0-CRASH]`: Panic, segfault, OOM, infinite loop / hang (`timeout`), `unwrap()` crash, corrupted output file.
   - `[P1-WRONG-OUTPUT]`: Silent wrong SPICE/Verilog/VHDL connectivity, dropped instance/net, wrong simulation numbers, failed ERC on valid circuit, broken `Undo`/`Redo`.
   - `[P2-PARITY-DIFF]`: Semantic divergence vs. `/opt/xschem/bin/xschem` (missing subcircuit port, wrong `tcleval`/param expansion, formatting mismatch that changes netlist meaning).
   - `[P3-UX-PERF]`: Noticeable frame/load slowdown, UI clipping/overlap, unclear error diagnostic, or rough workflow ergonomics.
   - `[SUSPICIOUS-RETEST]`: Intermittent failure, ambiguous oracle comparison (e.g., PDK fixture quirk vs. real FerroSchem bug), or partially verified case needing a second check by the developer.
5. **Vendor-neutral terminology only:**
   - Never mention commercial or closed-source EDA/CAD product names or trademarks anywhere in `plan/m10b-qa-report.md` (checked by `cargo xtask brand-check`). Use vendor-neutral terms (`xschem`, `ngspice`, `Magic`, `KLayout`, `Netgen`, "Verilog-A / OSDI", "behavioral SPICE model").
6. **Autonomous Overnight Execution Policy:**
   - Run all phases (`QA-0` → `QA-6`) continuously end-to-end **without pausing** to ask questions, check in, or request approval between phases.
   - Because macOS does not ship GNU `timeout` by default, wrap batch sweeps (`263` PDKs, `xschem` diffs, `ngspice` sims, fuzz inputs) in small Python runner scripts under `/tmp/ferroschem-m10b-qa/` using `subprocess.run(..., timeout=30)` (or `60` for large `ngspice` runs) so no single test can ever hang overnight.
   - If a specific tool/GUI/socket test hits a permission, display, or environment block, **never wait for interactive user action**—tag it `[ENV-BLOCKED-OVERNIGHT]` in the **Suspicious / Retest Queue** with exact error output and immediately continue to the next check/phase.
   - Once `QA-6` is logged and verified with `cargo xtask brand-check`, update the report header `Status:` to `COMPLETE (OVERNIGHT RUN)`.

---

## Verified Local Environment Reference

- **FerroSchem repo:** `/Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem`
- **PDK root (`PDK_ROOT=/Users/me/pdks`):**
  - `sky130A`: `/Users/me/pdks/sky130A/libs.tech/xschem` (`96` `.sch`, `684` `.sym`, `libs.tech/ngspice/spinit`)
  - `ihp-sg13g2`: `/Users/me/pdks/ihp-sg13g2/libs.tech/xschem` (`108` `.sch`, `156` `.sym`, `libs.tech/ngspice/.spiceinit` with `6` `.osdi` models)
  - `gf180mcuD`: `/Users/me/pdks/gf180mcuD/libs.tech/xschem` (`59` `.sch`, `194` `.sym`, `libs.tech/ngspice/.spiceinit`)
- **Reference `xschem` corpus:** `reference/xschem/xschem_library/` (`rom8k`, `xTAG`, `logic`, `binto7seg`, `examples`, `ngspice`, `generators`, `analyses`, `xschem_simulator`)
- **Local binaries:**
  - Golden `xschem`: `/opt/xschem/bin/xschem`
  - Native `ngspice`: `/opt/homebrew/bin/ngspice`
  - Python 3: `/usr/bin/python3`
  - Node.js: `/opt/homebrew/bin/node`

---

## Phase Dashboard

| Phase | Scope | Status | Pass / Total | Open Bugs (`P0/P1/P2/P3`) | Retest Queue | Last Updated |
|---|---|---|---|---|---|---|
| **QA-0** | Release build & local tool/corpus inventory | `DONE` | `6/6` | `0/0/0/0` | `0` | `2026-12-08 00:33 IST` |
| **QA-1** | All 263 PDK `.sch` netlists + golden `xschem` diff + round-trip | `DONE` | `6/8` | `0/3/4/0` | `3` | `2026-12-08 01:05 IST` |
| **QA-2** | Large `xschem_library` circuits (`rom8k`, `xTAG`, `logic`, `binto7seg`, SPICE/Verilog/VHDL/ERC/Render) | `DONE` | `6/10` | `0/1/3/2` | `3` | `2026-12-08 01:35 IST` |
| **QA-3** | Live `ngspice` PDK sims + Multi-Corner (`tt`/`ff`/`ss`) + Large Streaming `.raw` Torture | `DONE` | `7/9` | `0/1/1/2` | `2` | `2026-12-08 01:58 IST` |
| **QA-4** | Desktop app + Control Channel + MCP stdio + RPC + Python SDK + 1,500-inst BVH/LOD | `DONE` | `8/8` | `0/0/0/2` | `0` | `2026-12-08 02:10 IST` |
| **QA-5** | Web PWA + **Chrome DevTools MCP** live visual/console QA + `ngspice-wasm` + `sim-bridge` | `DONE` | `11/12` | `1/0/0/2` | `3` | `2026-12-08 02:30 IST` |
| **QA-6** | Hostile-input, crash-resistance, & security sandbox fuzzing | `DONE` | `4/4` | `0/0/1/1` | `0` | `2026-12-08 02:40 IST` |

---

## Detailed Test Phases

### QA-0: Release Binary Build, Workspace Baseline & Tool Inventory
**Goal:** Build release binaries once, capture exact binary versions, and verify scratch paths without trusting stale docs.

**Checks to run:**
1. Create `/tmp/ferroschem-m10b-qa/{logs,diffs,raw,plots,screenshots,fuzz,web}` and record `git log -1 --oneline` and `git status -s`.
2. Build release CLI + Desktop binaries (`cargo build --release -p ferroschem-cli -p ferroschem-desktop`) and note build duration + warnings.
3. Record exact versions:
   - `./target/release/ferroschem-cli --help`
   - `/opt/xschem/bin/xschem --version`
   - `/opt/homebrew/bin/ngspice --version`
   - `python3 --version`, `node --version`
4. Count exact `.sch`/`.sym` files under `/Users/me/pdks/{sky130A,ihp-sg13g2,gf180mcuD}` and `reference/xschem/xschem_library`.
5. Run baseline gate check: `cargo xtask layers && cargo xtask brand-check`.

**QA-0 Recorded Observations:**
- **Workspace created:** `/tmp/ferroschem-m10b-qa/{logs,diffs,raw,plots,screenshots,fuzz,web}` — all present.
- **Git state** (`git log -1 --oneline` / `git status -s`, logged to `/tmp/ferroschem-m10b-qa/logs/qa0_git.txt`): HEAD = `d826b1a` (`M10A` Phase 5B, matches baseline). Working tree clean except untracked `plan/m10b-qa-handover-prompt.md` and `plan/m10b-qa-report.md` (QA artifacts, expected).
- **Release build:** `cargo build --release -p ferroschem-cli -p ferroschem-desktop` → exit `0`, wall-clock **21.07 s** (warm dependency cache; workspace crates recompiled). No compiler warnings in captured output. Binaries:
  - `target/release/ferroschem-cli` (7,562,608 B, built 2026-12-08 00:33:33 IST)
  - `target/release/ferroschem-desktop` (17,902,304 B, same build)
  - `./target/release/ferroschem-cli --help` → exit `0`, full usage banner printed (see `/tmp/ferroschem-m10b-qa/logs/qa0_cli_help.txt`).
- **Tool versions** (`/tmp/ferroschem-m10b-qa/logs/qa0_tool_versions.txt`):
  - Golden oracle: `/opt/xschem/bin/xschem --version` → `XSCHEM V3.4.7` ⚠️ (note: `plan/baseline-pdk-audit.md` recorded `3.4.8RC` on 2026-12-04; oracle binary appears to have been downgraded/changed since — flagged in Retest Queue for developer awareness, not a FerroSchem bug).
  - `/opt/homebrew/bin/ngspice --version` → `ngspice-47` with `KLU Direct Linear Solver` (matches audit).
  - `/usr/bin/python3` → `Python 3.9.6`; `/opt/homebrew/bin/node` → `v26.12.1`.
  - Toolchain: `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1`.
- **Corpus file counts** (`find … -name '*.sch' | wc -l`, logged to `/tmp/ferroschem-m10b-qa/logs/qa0_file_counts.txt`) — all match audit expectations:
  | Corpus | `.sch` | `.sym` |
  |---|---:|---:|
  | `sky130A/libs.tech/xschem` | 96 | 684 |
  | `ihp-sg13g2/libs.tech/xschem` | 108 | 156 |
  | `gf180mcuD/libs.tech/xschem` | 59 | 194 |
  | `reference/xschem/xschem_library` | 194 | 1722 |
  - PDK `.sch` total = 96 + 108 + 59 = **263** ✓
- **Baseline gates:** `./target/debug/xtask layers` → exit `0` (0.03 s); `./target/debug/xtask brand-check` → exit `0` (0.05 s). Both clean on baseline.

---

### QA-1: All 263 Real-PDK Schematics — Netlist + Golden `xschem` Diff + `.sch`/`.fsch` Round-Trip
**Goal:** Stress-test every `.sch` across `sky130A` (96), `ihp-sg13g2` (108), and `gf180mcuD` (59) in both default and `--strict` modes, plus structural comparison against `/opt/xschem/bin/xschem -n -s -q -x`.

**Checks to run:**
1. **Batch SPICE Netlist Audit (`ferroschem-cli netlist`):**
   - For each PDK (`sky130A`, `ihp-sg13g2`, `gf180mcuD`), run `ferroschem-cli netlist <file.sch>` with `--rcfile <pdk>/libs.tech/xschem/xschemrc --lib <pdk>/libs.tech/xschem --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices` twice:
     - Default mode (record exit code, unresolved `tcleval(`/ `$::` / `lua(` leaks, warnings).
     - `--strict` mode (note failures such as missing interactive vars like `$IGNORE` vs. real bugs).
2. **Golden `xschem` Netlist Diff:**
   - Run `/opt/xschem/bin/xschem -n -s -q -x --rcfile <pdk>/libs.tech/xschem/xschemrc -o /tmp/ferroschem-m10b-qa/diffs/<pdk>_xschem <file.sch>` across representative and complex schematics in each PDK (`sky130A`: `top.sch`, `test_carry_lookahead.sch`, `test_multisim.sch`, `tb_bandgap.sch`, `test_lvs_ignore.sch`, `test_nmos.sch`; `ihp-sg13g2`: `sg13g2_tests/sp_mim_cap.sch`, `sg13g2_tests_xyce/IHP_testcases.sch`, HBT/PSP103 testbenches; `gf180mcuD`: `tests/0_top.sch`, `test_nfet_*`, `test_npn_*`), plus any schematic where FerroSchem emitted errors or warnings.
   - Normalize comment formatting (`**`/`*` timestamps) and compare topology: instances, pin ordering, `.subckt` headers & `extra=` ports, `.save`/`@savecurrent`, `.lib`/`.include` resolved paths, and evaluated `expr(...)`/`tcleval(...)` values.
3. **LVS Mode (`--lvs-netlist --top-is-subckt`) & Cross-Codec Round-Trip:**
   - Test `--lvs-netlist --top-is-subckt` on at least 5 multi-sheet schematics per PDK.
   - Run `ferroschem-cli export` (`xschem -> native .fsch -> xschem`) on representative complex PDK `.sch`/`.sym` files and verify `netlist` output remains identical after round-trip.
4. **ERC Across Real PDKs:**
   - Run `ferroschem-cli erc --hierarchy --json` on `tb_bandgap.sch`, `test_lvs_ignore.sch`, `top.sch`, `0_top.sch`, and log false positives vs. genuine schematic issues.

**QA-1 Recorded Observations:**

**1. Batch SPICE netlist audit (263 files × default + `--strict`)** — runner `/tmp/ferroschem-m10b-qa/qa1_sweep.py`, raw results `logs/qa1_results.jsonl`, console `logs/qa1_sweep_output2.txt`. Per-file timeout 30 s (`subprocess.run`), per-PDK env `PDK=<pdk> PDK_ROOT=/Users/me/pdks`:

| PDK | Default Clean / Total | Strict Clean / Total | Timeouts | Slowest file | Notes |
|---|---:|---:|---:|---|---|
| `sky130A` | 96/96 | 95/96 | 0 | `xschem_verilog_import/spm.sch` 0.2 s | strict fail = known GUI-interactive `$IGNORE` (`test_short_option.sch`: `can't read "IGNORE"`) — matches Post-M10A tracker |
| `ihp-sg13g2` | 108/108 | 108/108 | 0 | `IHP_testcases.sch` 0.2 s | — |
| `gf180mcuD` | 59/59 | 59/59 | 0 | `tests/0_top.sch` 0.1 s | — |
| **Total** | **263/263** | **262/263** | **0** | max 0.4 s | matches Post-M10A baseline exactly |

- **Leak scan:** 0 non-comment `tcleval(`/`$::`/`lua(`/`[ev`/`[to_eng`/`[if {` leaks in all 526 runs.
- **Env caveat (important):** the QA shell had a stale `PDK=sky130A` export. The `ihp-sg13g2`/`gf180mcuD` `xschemrc` files `source $PDK_ROOT/$PDK/libs.tech/xschem/xschem-menu` when `env(PDK)` exists; with the stale value every one of those 167 files hard-failed with `error: script error: evaluation error: couldn't read file ".../sky130A/.../xschem-menu"` (exit 1, clean error, no crash — first sweep run `logs/qa1_sweep_output.txt`). After setting `PDK` per-PDK (the intended usage), results above. FerroSchem propagating an rcfile `source` failure as a fatal error is defensible, but flagged for adjudication (RQ-002).
- **Diagnostics on "clean" (exit-0) runs** — 8 files carry non-fatal diagnostics: `all_sky130_gates.sch` (181 `UnresolvedSymbol`, `sky130_stdcells/mux4_4.sym` etc. — `type=primitive` symbols), `test_generators.sch` (6 `UnresolvedSymbol`, Tcl `*.tcl` generator symbols), `test_short_option.sch` (9 `ScriptEvalError` `$IGNORE` + 1 `NetShort`), `audiodac.sch` (4256), `counter.sch` (119), `sky130_fd_sc_hvl__lsbuflv2hv_1.sch` (20), `spm.sch` (1188), `sg13g2_io_Gallery.sch` (7 `UnresolvedSymbol`, sheets legitimately in `libs.ref` not on `--lib` path). **Critically, the largest netlist-loss cases (below) emit NO diagnostics at all.**

**2. Golden `xschem` diff (16 representative/complex targets)** — runners `qa1_golden_diff.py` (textual) + `qa1_semantic_diff.py` (joins `+` continuations, multiset compare); diffs in `diffs/*.diff` + `diffs/*.semantic.diff`. Golden invocation confirmed headless: `xschem -n -s -q -x --rcfile … -o <dir> <sch>` writes `<dir>/<cell>.spice` (0.05–0.7 s per file). Semantically identical: **1/16** (`gf180mcuD test_nfet_03v3`); `tb_bandgap` differs only by 4 `* noconn` comment lines (effectively identical). All other 14 targets have real semantic gaps, root-caused to:

| Root cause (source-level) | Evidence | Findings |
|---|---|---|
| Sheet-backed subcircuit symbols **without `B` pin boxes** in the `.sym` are silently dropped: `crates/netlist/src/connectivity.rs:74` `_ if sym.pins.is_empty() => Self::Ignored` → `connectivity.rs:378` `continue` with **no diagnostic** | `top.sch` loses all 6 `x1..x6` instances + 88 subckt defs (5,664 golden lines missing, ferro 192 L vs golden 6,270 L); `IHP_testcases.sch` 100% empty (1 L vs 659 L); `gf180mcuD 0_top.sch` 324 L missing; `test_carry_lookahead` 1,429 L missing. Census: **198 pinless subcircuit syms** (sky130A 46, ihp 94, gf180 58). `bandgap.sym` survives only because it happens to carry `B` pin boxes | **M10B-001** |
| Legacy `G {type=subcircuit …}` in `.sym` files (xschem 2.9.x era, no `K`) not honored: `crates/format/src/xschem/parser.rs:250` stores `G` only as a VHDL block; xschem's own `src/save.c:3719-3727` swaps `G`→symbol-props for `.sym` files lacking `K` | 23 sky130A syms are `G`-only (`test_nmos.sym`, `bandgap.sym`, adder chain…); `test_nmos.sym` has no pins → dropped even though its sheet exists | folded into **M10B-001** (secondary root cause) |
| `global=ground` symbol property ignored: golden emits `.GLOBAL GND` for every `devices/gnd.sym` label (`K {type=label … global=ground}`, xschem `netlist.c:703 record_global_node`); FerroSchem emits `.global VDD` (handles `global=1`) but never `GND` | `sp_mim_cap` golden-only=`.GLOBAL GND`; `test_npn_00p54x02p00` same; `test_lvs_ignore` golden `.GLOBAL GND`+`.GLOBAL VDD` vs ferro `.global VDD` only. Census: **139/263** PDK `.sch` directly reference `gnd.sym`/`global=ground` | **M10B-002** |
| `type=primitive` symbols (`K {type=primitive format="@name @@A0 …"}`, open_pdks stdcell mechanism) not netlisted | `audiodac` 4,260 golden lines missing; `counter` 120; `all_sky130_gates` 190. Diagnostics emitted (`UnresolvedSymbol`) so not silent | **M10B-006** |
| Bus `@savecurrent`/save-current emission concatenates all bus bits into one malformed line **in addition to** correct per-bit `.save v(a[255])` lines | `test_carry_lookahead`: `.save v(a[255]a[254]…a[0])` ×7 buses (a, b, s0-s3, carry0/1). Verified ngspice-47 **tolerates** the junk line (exit 0, `qa1_ngspice_probe/probe.cir`) → parity/cleanliness bug, not sim-abort | **M10B-003** |
| `netlist_commands`-type symbol `value` payload never emitted | `test_multisim.sch`: golden emits full `.control save all/tran 1n 20u uic/write/acct/quit 0/.endc` from `devices/simulator_commands_shown.sym` instance `value="…"`; ferro drops it (classified `Ignored` at `connectivity.rs:61`). Note: rcfile user-architecture `.control` (tb_bandgap) **is** emitted correctly | **M10B-004** |
| Tcl generator symbols (`sky130_tests/tier.tcl(@lab\)`, `res.tcl(@value\)`) unresolved → instances netlisted with wrong fallback nets | `test_generators.sch`: golden `R1 net2 net1 1k / C1 net3 net5 1p / C2 net4 net6 1p` vs ferro `R1 VDD VSS 1k / C1 net1 net2 1p / C2 VDD net3 1p`. 6 `UnresolvedSymbol` diagnostics emitted but netlist proceeds wrong | **M10B-005** |
| `test_short_option.sch` internal-net naming + `short=` semantics diverge (`#net1` vs `NET_A/NET_C` at identical instance pins) | golden `x10 NET_E NET_B NET_E …` vs ferro `x10 NET_E NET_A NET_E …`; `* short x5 : #net1 <--> #net1` vs `NET_C <--> NET_C` | **M10B-007** (retest RQ-003) |
| Cosmetic only | golden wraps continuation lines ~132 cols vs ferro ~80; ferro omits `* noconn` marker comments; JSON `top_name` reports `top.sch` (with extension) while netlist header correctly says `.subckt top` | notes, no finding |

**3. LVS mode (`--lvs-netlist --top-is-subckt`)** — `qa1_lvs_rt_erc.py`, log `logs/qa1_lvs_rt_erc_output.txt`: **11/11 rc=0** across 5 sky130A + 3 ihp + 3 gf180 targets; top wrapped as `.subckt`; `test_lvs_ignore` LVS output contains `lvs_ignore` filtering (24 lines). Caveat: targets affected by M10B-001 (`IHP_testcases` 3 lines, `0_top` 4 lines) inherit the drop bug.

**4. Cross-codec round-trip (`xschem → native .fsch → xschem`)** — first attempt flagged false diffs caused by my harness renaming files (top cell name derives from filename, matching xschem semantics). With basenames preserved (`qa1_rt2/`): **5/5 netlists byte-identical** (`test_lvs_ignore` 1109 B, `tb_bandgap` 13,804 B, `test_nmos` 4,460 B, `sp_mim_cap` 518 B, `test_nfet_03v3` 639 B). Sym round-trip (3 syms): all `K` props (`type/format/template/extra`) preserved; writer normalizes (adds empty `G{}/V{}/S{}/F{}`, reflows multi-line `K`) — **pass**.

**5. ERC (`--hierarchy --json`)** — 4 targets, **0 errors** everywhere: `tb_bandgap` 1 warning (`floating_net`, 8 sheets checked), `test_lvs_ignore` 1 (`floating_net` `STARTUP`), `0_top` 2 (`unconnected_pin`), `top.sch` **245 `unconnected_pin` warnings** — a partial ERC-visible cascade of the M10B-001 dropped instances (ports of dropped subcircuits float). Raw JSON: `qa1_rt/erc_*.json`.

---

### QA-2: Large Reference Circuits (`rom8k`, `xTAG`, `logic`, `binto7seg`, `examples`) — SPICE/Verilog/VHDL/Render
**Goal:** Stress multi-level hierarchy, vector/bus expansion, Verilog-1995/2001, VHDL, offscreen rendering, and symbol generation on the largest `xschem_library` designs.

**Checks to run:**
1. **`rom8k` (`reference/xschem/xschem_library/rom8k/rom8k.sch` or top testbench) & `xTAG`:**
   - Run `ferroschem-cli netlist` (SPICE flat & hierarchical) and diff against `/opt/xschem/bin/xschem -n -s -q -x`. Measure wall-clock runtime.
   - Run `ferroschem-cli render` to both `.svg` and `.png` at `1920x1080`, verify zero panics/NaNs, inspect file sizes, and **visually inspect the rendered `.png` files via `read_file`** for missing symbols, flipped text, clipped pins, or overlapping labels.
2. **HDL Parity (`logic/testbench.sch`, `logic/ram_tb.sch`, `binto7seg/top.sch`, `logic/test_mos_verilog.sch`):**
   - Run `ferroschem-cli netlist --format verilog` (1995 & `--verilog-2001`, `--bitblast`, `--split-files`) and diff against `/opt/xschem/bin/xschem -n -w -q -x`.
   - Run `ferroschem-cli netlist --format vhdl` (`--split-files`) and diff against `/opt/xschem/bin/xschem -n -V -q -x`.
3. **Make Symbol + `ngspice` Examples:**
   - Run `ferroschem-cli make-symbol` (`--layout classic` and `--layout power-tb`) on 3 hierarchical schematics; verify valid `.fsym` & `.sym` output.
   - Sweep `reference/xschem/xschem_library/examples/`, `ngspice/`, and `analyses/` for any parse/netlist failures.

**QA-2 Recorded Observations:**
Runners: `qa2_parity.py` (logs `logs/qa2_parity_output*.txt`), semantic diffs in `qa2/*.semantic.diff`, golden outputs in `qa2/golden_libpath/`, renders in `plots/qa2_*.svg|png`, symbols in `qa2/symbols/`. Golden invocations: `xschem -n {-s|-w|-V} -q -x -i -o <dir> <sch>`; **important harness lesson:** golden xschem resolves same-directory symbols from CWD/`XSCHEM_LIBRARY_PATH`, FerroSchem resolves them from `--lib` — golden must be run from the schematic's directory for fair comparison (first xTAG run falsely showed 4× `IS MISSING` from golden; with `cwd=xTAG/` golden resolves everything).

**1. SPICE parity (large circuits), ferro vs golden (semantic comparator):**

| Target | Ferro | Golden | Semantic diff | Verdict |
|---|---:|---:|---|---|
| `rom8k/rom8k.sch` (hier) | 11,434 L (0.10 s, 2 diag) | 12,068 L (0.34 s) | 945/311 | **FAIL** — dominated by malformed bus `.save` (M10B-003, ×10+ sampled) + param/parasitic expansion gaps + bus-tap net naming (**M10B-008**) |
| `rom8k/rom8k.sch` (`--flat`) | **437 L, 0 device lines** | 12,068 L fully flattened | 11,646 golden-only | **FAIL — M10B-009 (P1):** `--flat` emits unexpanded subcircuit references (`xcdec[15] … rom2_coldec`) with zero `R/C/M/L/X` device lines; deck would fail ngspice with unknown subcircuits |
| `xTAG/xTAG.sch` | 88 L | 101 L (cwd-corrected) | 23/10 | **PASS-with-notes** — diffs are `*connector … ?1` comment markers and `.subckt` line-wrap style; Ferro resolves `xTAG-*` subcells that golden only finds with CWD set |
| `logic/testbench.sch` (spice) | **exit 1** | 3,726 B OK | — | **FAIL — M10B-010:** `invalid bus expression 'A[max:0]': invalid integer 'max'` hard error; golden netlists fine |
| `logic/ram_tb.sch` | 13 L | 14 L | 2/1 | PASS (comment-only) |
| `binto7seg/top.sch` | 417 L | 418 L | 13/12 | PASS (port-doc comment style: `ibin[7:0]` vs per-bit lists) |
| `ngspice/and_ngspice.sch` | 12 L | 12 L | 0/0 | **IDENTICAL** |

**2. Verilog / VHDL parity:**

| Target | Verilog (ferro/golden, diff) | VHDL (ferro/golden, diff) | Verdict |
|---|---|---|---|
| `logic/testbench.sch` | 435/397 L, 102/140 (4 `InvalidBusLabel` diags) | 530/549 L, 27/8 — **all comment lines** (abs vs rel `sch_path`, `-- noconn` markers) | VHDL PASS; Verilog diffs tied to M10B-010/M10B-012 |
| `logic/ram_tb.sch` | 158/143 L, 24/39 | 108/109 L, 3/2 (comments) | PASS-with-notes |
| `binto7seg/top.sch` | 499/464 L, 32/67 | 492/495 L, 8/5 | **M10B-012**: Ferro default = Verilog-1995 bare port-list + body declarations; golden `-w` emits `module top⏎(⏎output reg [6:0] oseg2,…` style — dialect divergence, dev to adjudicate |
| `logic/test_mos_verilog.sch` | 32/32 L, 4/4 (path comments + `module …(` wrap) | 108/109 L, 14/13 | **M10B-011 (P3):** VHDL float formatting `w => 4.9999999999999996e-6` vs golden `w => 5.0e-06` (same value, unrounded double) |
| `--verilog-2001` / `--bitblast` smoke | rc=0, 6,059 B / 6,651 B, `InvalidBusLabel` diags | — | PASS (no crash; parametric buses degrade to diagnostics) |

**3. Corpus sweeps (`ferroschem-cli netlist`, `--no-rcfile`, 30 s timeout each):** `examples/` **57/57** clean (3.3 s), `ngspice/` **33/33** clean (1.9 s), `analyses/` **1/1** clean (0.1 s). Zero panics/timeouts.

**4. Render (`--format svg|png --width 1920 --height 1080`, dark_ic):** `rom8k`, `xTAG`, `logic/testbench` — **6/6 exit 0, <1 s each**, sizes 24–396 KB, no NaN/panic in stderr. Visual inspection via image read:
- `qa2_rom8k.png`: complete & legible (all `rom2_*`/`rom3_*` blocks, launcher arrows, current monitors, CP/PRECH timing, title). The large empty magenta frames on the right **are faithful to the source** — verified `rom8k.sch` contains six large `B` boxes at x∈[1840,2890] with **zero** `T`/content records inside them.
- `qa2_xTAG.png`: complete (4 subcircuits, all wires/labels, GPL text, logo). P3 notes: GPL license text lines slightly overlap (tight line spacing); `pon_reset_` pin labels render ellipsized as `pon_reset…`.
- `qa2_testbench.png`: complete (gates, latches, `sync_reg width=8`, `ram` with raw parametric pin text `DOUT[width-1:0]` faithful to file). P3 note: the dense left noconn cluster's instance designators (`x10`…`x9`) overlap the net labels — readability defect.
- Golden headless PNG export (`xschem -x -q --png`) silently produces no file (exit 0, no output) → visual golden comparison not possible overnight → retest queue (RQ-006).

**5. `make-symbol`:** 3 hierarchical schematics (`xTAG`, `rom8k`, `binto7seg/top`) × `--layout classic|power-tb` × `--format native|xschem` = **12/12 rc=0**, all `.fsym` re-export to `.sym` rc=0 with structurally valid output (`v{}`, `G{}`, `K{type=subcircuit format=…}`, pin `L` records; power-tb adds power pins, sizes 232 B–2,162 B).

---

### QA-3: Live `ngspice` Simulation, Multi-Corner PVT (`tt`/`ff`/`ss`) & Large Streaming `.raw` Torture
**Goal:** Run real simulations end-to-end (not just netlisting) across built-ins and real PDKs, verify multi-corner overlays, and stress-test M10A Phase 5B's 2 GiB streaming decimation engine.

**Checks to run:**
1. **Built-in & Local `ngspice` Circuits:**
   - Run `ferroschem-cli sim` on at least 5 real simulatable circuits (including `reference/xschem/xschem_library/ngspice/` RC/opamp/oscillator circuits and at least 1–2 runnable `sky130A`/`gf180mcuD` testbenches—plus check `ihp-sg13g2` `.osdi` behavior & error diagnostics cleanly if `psp103.osdi` matches or lacks binary/platform compatibility on macOS arm64!).
   - Verify `.op` summary, `.ac` Bode measurements (`--measure`), `.tran` measurements, and SVG/PNG `--plot` generation.
2. **Multi-Corner (`--corner`) & `--overlay-raw` End-to-End:**
   - Run `ferroschem-cli sim <tran_or_ac_circuit> --corner tt:27:tt --corner ff:-40:ff --corner ss:125:ss --plot /tmp/ferroschem-m10b-qa/plots/corners.png --measure v(out) --json` (and `.svg`).
   - **Visually inspect `/tmp/ferroschem-m10b-qa/plots/corners.png`** (plus `.svg`) to confirm `[tt]`, `[ff]`, `[ss]` labels, Smart Color vs. `Dashed`/`Dotted` styles, clean union X ticks across differing corner timesteps, non-overlapping legend chips, and verify JSON per-corner measurements.
   - Run `ferroschem-cli sim --raw <c1.raw> --overlay-raw <c2.raw> --overlay-raw <c3.raw> --plot ... --measure ... --json`.
3. **Large Streaming `.raw` Torture (`> 100k` to `1M+` points):**
   - Generate or simulate a synthetic/real Binary + ASCII multi-signal `.raw` file with **500,000+ points** containing single-sample positive/negative glitches (`9.5 V` / `-4.2 V` 1-sample impulses).
   - Run `ferroschem-cli sim --raw <large.raw> --max-points 4096 --signals v(out),i(v1) --plot /tmp/ferroschem-m10b-qa/plots/large.png --measure v(out) --json`.
   - **Visually inspect `large.png`** and check JSON: verify peak RSS stays bounded, `downsampled: true`, `source_points` matches source, `point_count <= 4096`, min/max envelope retains the exact injected spike amplitudes visually & numerically, and `--signals` dropped all unselected nets.

**QA-3 Recorded Observations:**
Runners: `qa3_sims.py`, `qa3_part2.py`, `qa3_part3.py` (+ inline follow-ups), logs `logs/qa3_*_output*.txt`, artifacts `qa3/`, plots `plots/qa3_*.png|svg`. All runs wrapped in `subprocess.run(timeout=…)` (60 s sims, 300 s corners) with `resource.getrusage(RUSAGE_CHILDREN)` RSS sampling.

**1. Live `ngspice` sims (8 circuits):**

| Circuit | Result | Notes |
|---|---|---|
| `ngspice/colpitts_xschem.sch` tran 10 µs | **PASS** 0.13 s | 10,121 pts × 18 signals; `--measure v(out)` stats OK; PNG 251 KB + SVG; visually verified oscillator startup envelope |
| `ngspice/amp_xschem.sch` ac dec 50 1 Hz–10 MHz | **PASS** | `--measure v(out)` → Bode object (`mag_db_stats` max 39.2 dB, `is_complex: true`, bode fields populated; cutoff nulls plausible for band) |
| `gf180mcuD tests/test_nfet_03v3.sch` op + tran | **PASS** 0.09 s | with `--spiceinit .spiceinit`; op summary present |
| `sky130A sky130_tests/tb_bandgap.sch` op | **PASS** 3.37 s, child RSS ≤212 MB | real sky130 models via `spinit` |
| `ihp-sg13g2 sg13g2_tests/sp_mim_cap.sch` op | **PASS** 0.06 s | IHP init OK (no OSDI needed for this cell) |
| `ngspice/and_ngspice.sch`, `inv_ngspice.sch`, `tb_diff_amp.sch` tran | rc=1 | **Fixture limitation, NOT a bug:** schematics reference undefined params `VCC`/`ROUT` (no `.param` anywhere in the `.sch`); manual `ngspice -b` on the identical Ferro deck fails the same way (`Undefined parameter [vcc]`). BUT the CLI hides ngspice's stderr → **M10B-014 (P3)** |

**2. Multi-corner (`--corner tt:27:tt --corner ff:-40:ff --corner ss:125:ss`, sky130 tb_bandgap tran 30 µs):** **PASS** — 10.8 s; JSON measurements carry per-corner stats blocks (`[tt]`, `[ff]`, `[ss]`); 3 overlay plots with differing point counts (370/373/360 — distinct corner timesteps unioned cleanly); `plots/qa3_corners.png` (209 KB) + `.svg` (107 KB). **Visual:** corner tags on legend chips, solid (tt) vs dashed/dotted (ff/ss) styles, correct `s/µs` X axis, physically plausible bandgap inrush + 25 µs temperature-step dips. P3 nits → M10B-018.

**3. `--overlay-raw` (3 real raws: sky130 tb raw + 600 k-pt synthetic binary + ASCII):** rc=0; JSON retains 3 labeled plots (`tb_nocorner` 80 pts, `large_binary` 32,768, `large_ascii_v3` 32,768 — default cap 32,768 when `--max-points` omitted); PNG renders primary plot; the two synthetic raws share no signal names with the tb raw so they don't visually merge (expected merge-by-signal-name semantics for disjoint sets; same-circuit multi-corner merge is proven by the native corner run above). Caveat logged: same-circuit `--overlay-raw` couldn't be exercised because the corner path won't emit raws (M10B-015).

**4. Large streaming `.raw` torture (600,000 pts, 3 vars, 1-sample glitches 9.5 V @12,345 and −4.2 V @456,789):**
- **Binary** (14.4 MB): **PASS** — 0.04 s; `downsampled: true`, `source_points: 600000`, `point_count: 4096`; `--signals v(out),i(v1)` kept exactly those + time; measurement stats **max=9.5, min=-4.2, peak_to_peak=13.7** (spikes preserved exactly through decimation); child RSS ≤212 MB (bounded); `plots/qa3_large_binary.png` visually shows both single-sample spikes.
- **ASCII** (32.9 MB): **PASS** after fixing my fixture — ngspice's real ASCII layout is `Values:` marker + one value per line with the point index prefixing the first value of each point (`raw_stream.rs:800-844` confirms). Two earlier rejections (`invalid variable index`, `invalid ASCII point index`) were **my malformed fixtures, retracted as bugs**; with the correct layout: same 4096/600000/downsampled result, identical spike stats, PNG 148 KB.
- **Retraction (X-axis units):** `qa3_large_binary.png` X axis showed `V/µV` — traced to my synthetic header typing the time variable `voltage` (ngspice's own raws type it `time`, see `strings tb_nocorner.raw`); Ferro's parser was faithful. **No bug.**

**5. `--op-summary` / deck-out:** op summaries present on all op runs; `--deck-out` works on the non-corner path (`tb_nocorner.deck` 13 KB inspected) but is **silently ignored with `--corner`** → M10B-015.

**6. The `.save v(...)` drop (M10B-016, P1):** plain `ferroschem-cli netlist` emits 18 `.save v(...)` lines for tb_bandgap; the **sim-prepare deck contains 0** (only `.save i(...)` from `@savecurrent` sources) → ngspice restrictive-save mode → plots contain **437 currents / 0 voltages** and `--measure v(vbg)` fails with `signal not found`. Reproduced on both the corner and non-corner sim paths; colpitts (no save directives) unaffected. Evidence: `qa3/tb_nocorner.deck` vs CLI netlist; `qa3/corner_probe.json`.

---

### QA-4: Desktop App, Control Channel, MCP, Stdio RPC, Python SDK & Large-Circuit BVH/LOD
**Goal:** Verify all headless/interactive control planes and desktop scale behavior.

**Checks to run:**
1. **MCP JSON-RPC 2.0 (`ferroschem-cli mcp`):**
   - Send `initialize`, `tools/list`, open/build a schematic, `erc_run`, `netlist_spice`, `sim_run` / `sim_corners_set` + `sim_corners_prepare` + `sim_plot_render` (confirm PNG `image` block), undo/redo, and `shutdown`.
2. **Stdio RPC + Python SDK (`ferroschem-cli rpc` + `python/ferroschem`):**
   - Drive a stateful session from Python using `ferroschem.headless()` (`PYTHONPATH=python`): `with session.atomic(...)`, netlist Verilog + VHDL + SPICE, run `sim.corners.set`, `sim.load_raw`, `Waveform`, verify `ai_review_before_apply` staging & one-step undo.
3. **Desktop App & Control Channel (`ferroschem-desktop` headless/live check if GUI available):**
   - Verify `--open` on a large schematic (e.g., `rom8k` or `sky130A/top.sch`), verify `session.json` discovery creation (`0600`) and cleanup, test `ferroschem-cli connect` `--ping` and read/render commands against the running Desktop session if window server is available (if headless without Display/WindowServer, log `[SUSPICIOUS-RETEST]` note cleanly rather than faking a GUI pass).

**QA-4 Recorded Observations:**
Runners: `qa4_mcp_discover.py`, `qa4_mcp_drive.py` (+ follow-ups), `qa4_sdk.py`, logs `logs/qa4_*`. Artifacts `qa4/` (session.json, big1500.sch, mcp_plot.png 665,938 B, mcp_corners.png absent — see note), `plots/qa4_big1500*.png`.

**1. MCP JSON-RPC 2.0 over stdio (`ferroschem-cli mcp`):** newline-delimited JSON-RPC (`crates/mcp/src/server.rs:194,211`). `initialize` → `serverInfo {name: ferroschem, version: 0.1.0}`; **`tools/list` → 112 tools** (saved `qa4/mcp_tools.json`). Drove with `--open colpitts_xschem.sch`:
- `erc_run` 0 ms (0 issues), `netlist_spice` 0 ms (1,125 ch), `netlist_verilog` 5 ms, `netlist_vhdl` 0 ms.
- `sim_config_get/set` round-trip; `sim_run` (auto→`.op`) 71 ms; `sim_op_summary` (branch currents listed); `sim_signals`; `sim_measure v(out)`; **`sim_plot_render {format:png}` → `IMAGE[image/png]` block, decoded to 665,938 B PNG** (`qa4/mcp_plot.png`).
- `sim_corners_set` (fast/nom/slow) → `sim_corners_prepare` (3 decks) → `sim_corners_run` 198 ms. (`sim_plot_render {corners:[…]}` then returned `no compatible plot for corner 'fast'` because this session's last `sim_run` was an OP analysis with no transient plot — sequencing artifact of my driver, not a bug; corner PNG rendering already proven via CLI in QA-3.)
- `sch_instance_place` → `edit_undo` → `edit_redo` → `edit_history_list` all consistent (cursor/can_undo/can_redo correct).
- **AI review-before-apply full cycle: PASS** — `ai_proposal_stage` (target `{kind:"instance", index:N}` after discovering `Rb0` via `doc_instances`) → `pending_count:1` → `ai_proposal_list` → `ai_proposal_approve {id:1}` → `approved:true` + diff object → `2k2` appears in `netlist_spice` → `edit_undo` (one step, back to `doc.load`) → `2k2` gone. `review_before_apply: true` is the default in `ai_proposal_list`.
- `sym_generate_from_schematic {format:xschem}` OK; `script_eval {code:"return 1+1"}` OK (lua); process exits cleanly on stdin EOF. **Note:** there is no `shutdown` tool in the 112; EOF shutdown is the mechanism.
- Schema discoveries (for docs): `sch.prop.set` target requires `{kind: wire|instance|pin|line|rect|arc|polygon|text|document, index: <non-negative>}`; `ai_proposal_stage` takes `commands:[{id,params}]`; `script_eval` param is `code`.

**2. Stdio RPC + Python SDK (`python/ferroschem`):**
- **Own test suite: `python3 -m unittest ferroschem.tests.test_sdk` → 3/3 OK in 0.64 s** (headless atomic+lua+render+undo+optional ngspice; loopback discovery+auth; transport guards).
- My drive (`qa4_sdk.py`, all PASS): `ping {ok,pid,version}`; **atomic rollback verified** (failing step aborts batch, instance count 21→21 unchanged); place→atomic(set_prop+add_wire) → `22k` applied; **one-step undo** removes it; redo restores; `netlist.verilog`/`netlist.vhdl` modules/entities; `sim.corners.set/prepare/run` (3 decks, 978 ch each); `sim.load_raw` (tb raw → 1 plot, 80 pts); `Session.waveform(["i(v.x1.vc1)"])` → `Waveform` (80 x-points, ys keyed); `to_numpy()` raises clean `ImportError` without numpy (optional extra behaves as designed); **AI staging + approve + one-step undo cycle PASS** via SDK (`33k` applied then removed).
- Ergonomics nits → M10B-018.

**3. Desktop app + control channel:** `ferroschem-desktop <sky130A/top.sch> --control-session qa4/session.json` launched (PID alive, RSS 133 MB, empty log). `session.json` created **mode `0600`** with `{pid, addr: 127.0.0.1:51527, token: 64-hex, version, started_unix_secs}`. `ferroschem-cli connect --session … --ping` → `{ok:true, pid}`; live `doc.instances` (150 instances) and `netlist.spice` (with known `UnresolvedSymbol` launcher/primitive diagnostics) OK. SDK `ferroschem.connect(session_file=…)` → ping + 150 instances. SIGTERM → clean exit. **Stale-file behaviour:** `session.json` is **not removed on exit** (M10B-019); connecting to a stale file fails cleanly (`FerroSchemError … Connection refused`).

**4. 1,500-instance BVH/LOD scale (`qa4/big1500.sch`, 1,500 `devices/res.sym` in a 50×30 grid, 82 KB):** `netlist` **109 ms** (1,504 lines, 0 diagnostics), `erc --json` **81 ms** (0 errors, 2,000 warnings — unconnected-pin class), `render` PNG 1920×1080 **160 ms** (1.34 MB) and 640×480 **121 ms**; visual: complete dense grid of all 1,500 symbols, no culling blanks, no artifacts, zero panics.

---

### QA-5: Web IDE / PWA (`wasm32`, `ngspice-wasm`, `sim-bridge`) + Chrome DevTools MCP Live Visual QA
**Goal:** Stress-test the freshly built Web PWA in a real Chrome browser via **Chrome DevTools MCP**, catch visual/layout/contrast/z-order bugs across themes & responsive viewports, verify zero browser console errors or 404s, verify in-browser `ngspice-wasm` & multi-corner FerroWave, and harden `sim-bridge` Local Power Mode.

**Checks to run:**
1. **Fresh Web PWA Build & Baseline Bridge Tests:**
   - Rebuild freshly via `cargo xtask web` (or `cargo xtask web --release`), verifying `apps/ferroschem-web/dist/` + `sw.js` cache-busted asset list. Note whether `wasm-bindgen-cli` / `wasm-opt` succeeded.
   - Run `cargo test -p ferroschem-web` and `node` smoke on `ngspice-wasm` if `apps/ferroschem-web/dist/sim/ngspice.js` exists.
2. **Launch Local Static Server & Chrome DevTools MCP Visual Sweep:**
   - Start a background HTTP server serving `apps/ferroschem-web/dist` strictly on `127.0.0.1` (for example `python3 -m http.server 4173 --bind 127.0.0.1 --directory apps/ferroschem-web/dist`) and track its PID so you kill it cleanly at the end of QA-5!
   - Open `http://127.0.0.1:4173/` using Chrome DevTools MCP (`new_page` / `navigate_page`), wait until `typeof window.ferroschem?.dispatch === "function"` in `evaluate_script`.
   - Capture screenshots into `/tmp/ferroschem-m10b-qa/screenshots/` (`take_screenshot`), **visually inspect every screenshot image (`read_file`)**, and check `list_console_messages` + `list_network_requests` after each scenario:
     - `01_home.png` (`1440x900`): Home view sample cards, typography, alignment, zero 404s or console errors.
     - `02_workspace_dark.png` & `03_workspace_paper.png`: `load_sample` (`rc_lowpass`, `diff_pair`, or complex sample) across `set_theme("dark")` + `set_palette("dark_ic")` and `set_theme("ferro_light")` + `set_palette("paper")`. Check contrast, floating Browser/Inspector layout, top bar badges, and canvas fit.
     - `04_ngspice_wasm_sim.png`: Trigger live in-browser `ngspice-wasm` via `run_sim` (`wait_for` / poll `window.ferroschem.state()` until `!sim_running`), open `set_waveform_mode("split_right")`, inspect FerroWave curves, DC OP badges on canvas, and Browser/Inspector clearance.
     - `05_ferrowave_multi_corner.png`: Load 3 corners (`tt`, `ff`, `ss`) via `window.ferroschem.dispatch({ action: "execute", cmd: "sim.load_raw", params: { ... append, corner ... } })`, verify `waveform_overlay_count == 3` in snapshot, and inspect `full_page` + `floating` FerroWave views (corner strip chips, smart color vs. dashed/dotted line styles, Legend chips, `Downsampled` badge when triggered).
     - `06_symbol_editor.png`: Call `make_symbol` / `new_symbol`, verify `(0, 0)` origin crosshairs, Symbol Inspector layout, and pin rendering.
     - `07_panels_and_preview.png`: Open Netlist Preview (`export_netlist`), Script Console (`set_script_console` Lua/Tcl), Component Picker (`open_component_picker`), `erc_run`, `find`, and `highlight_net`. Visually verify panel clearance & syntax highlighting readability.
     - `08_narrow_640x740.png`: Resize viewport (`resize_page` width `640`, height `740`) and confirm responsive auto-collapse leaves a usable canvas with no clipped/overlapping controls.
   - Terminate the temporary HTTP server when finished.
3. **`ferroschem-cli sim-bridge` Local Power Mode Verification:**
   - Start `ferroschem-cli sim-bridge` transiently on a free loopback port (`--port ... --token ... --sandbox-includes ...`), verify `/health`, CORS rejection for evil origins, bearer auth rejection on `/v1/sim/run`, `.include` sandbox path rejection, and live `ngspice` execution, then shut down cleanly.
   - Always log exact console warnings/errors, network 404s/500s, and every visual defect (`screenshot` path + coordinates/element) into **Detailed Findings Log**. If Chrome DevTools MCP cannot connect to a browser in the overnight session, tag as `[ENV-BLOCKED-OVERNIGHT]` and move on immediately.

**QA-5 Recorded Observations:**
Runners/artifacts: `qa5/` (raws, sandbox, pids), `screenshots/01_home.png … 08_narrow_640x740.png` (+ `diag_*.png`), logs `logs/qa5_*`. Chrome DevTools MCP driven against `http://127.0.0.1:4173/` (python `http.server` on `apps/ferroschem-web/dist`, PID tracked, killed at phase end; CORS raw server on 4174 likewise killed; sim-bridge on 4319 likewise killed — all ports verified closed afterwards).

**1. Fresh web build:** `cargo xtask web` → exit 0, **16.0 s** (warm), staged `dist/` with cache version `1f2cbf30719acaa5`, ngspice-wasm runtime staged from `target/ngspice-wasm`; `wasm-opt` **not installed** (xtask treats it optional — noted). `cargo test -p ferroschem-web` → **28 lib + 10 bridge tests, 0 failed**.

**2. Chrome DevTools visual/console sweep** (bridge API is `window.ferroschem.dispatch(cmd, params)` — two positional args, per `dist/index.html:137`; the handover prompt's `{action:…}` object form is **wrong** and traps — see M10B-020):
- `01_home.png` (1440×899 popup): Home view clean; zero console messages, zero 404s.
- `02_workspace_dark.png` / `03_workspace_paper.png`: `load_sample rc_lowpass` + `set_theme dark|ferro_light` + `set_palette dark_ic|paper` — both themes clean, good contrast, panels aligned, no clipping. (R1's vertical label is faithful: sample source uses `C {res.sym} … 3 0` rot=3.)
- `04_ngspice_wasm_sim.png`: in-browser **ngspice-wasm** `run_sim` produced a real AC Bode (|v(vout)| 0→−35 dB, ∠v(vout) 0→−90°, log-X 10 Hz–10 MHz — physically correct RC low-pass), **DC OP badges** (`1V`/`0V` cyan chips on canvas), FerroWave docked `split_right` with mode chips + `Overlay .raw…`/`Export`.
- `05_ferrowave_multi_corner_fullpage.png` / `05b_ferrowave_floating.png`: three corner raws (tt/ff/ss, 1,500 pts each, corner-scaled amplitudes + glitches) fetched via a transient CORS server and loaded with `execute sim.load_raw {append, corner}` ×3 — `sim.signals` confirms plots `Transient Analysis [tt]/[ff]/[ss]` (1,500 pts each) alongside the AC plot. **However `waveform_overlay_count` stays 1**: overlay membership is opt-in per plot via the canvas `Overlay` chip and there is **no bridge command** to toggle it or switch the active plot (a11y tree is canvas-only: `RootWebArea > Canvas + textbox`), so the `== 3` assertion is not reachable headlessly → M10B-021 + RQ-010. (Bonus functional confirm: synthetic canvas clicks work on a live page — FerroWave cursor readout tooltip `x = 29Hz | |v(vin)| = 0.00 dB …` rendered.)
- `06_symbol_editor.png`: `make_symbol` → `rc_lowpass.sym` tab; **(0,0) origin crosshairs** visible; full Symbol Inspector (metadata pins/L/R/A/T, type dropdown, SPICE/Verilog/VHDL format, template, ordered pins, netlist blocks, properties editor); Browser shapes list. Observation: generated symbol has **0 pins** — faithful (sample has no `ipin/opin` port symbols); dev to confirm intended.
- `07_panels_and_preview.png`: Component Picker (32 results, categories, symbol preview, pre-placement params, Import Library), Script Console with **syntax-highlighted Lua** (`ferroschem.place(...)` with colored numerals) + Run/Clear, ERC Diagnostics panel (0 errors/warnings/info, "1 sheet(s)"), Netlist preview footer (`rc_lowpass.sch - 10 lines - 0 subckts`), `highlight_net VOUT` lights the VOUT net chip. Observations: repeated `load_sample` opens **duplicate tabs**; `find C1` produced no visibly distinct UI state.
- `08_narrow_640x740.png` (640×739 popup): responsive auto-collapse active (`browser_collapsed/inspector_collapsed: true`, canvas 640×665), schematic legible, zoom/history bars fit. **P3 defect:** top-bar status pills overlap the truncated second tab and the `Ferro Light` badge at this width → M10B-022.
- **Console/network audit (healthy page):** console shows only (a) a browser a11y *issue* hint (form field id/name) and (b) one `warn` from my intentional `sim.corners.run` probe (correctly surfaced by the bridge error path). Network: **18 requests, zero 404/5xx** — incl. `pkg/ferroschem_web.js`, `sim/ngspice.js`, `sim/ngspice_worker.js`, `sim/ngspice.wasm` all `[200]`; three `[304]` revalidations are from my own double-dispatch artifact (see M10B-020 repro notes).

**3. `sim-bridge` Local Power Mode (port 4319, token, `--sandbox-includes qa5/sandbox`):** **all pass** — `GET /health` 200 `{status: ok, backend: ngspice-native, ngspice_version: ngspice-47…, max_deck_bytes: 2097152, max_raw_bytes: 67108864, openvaf_available: false}`; evil `Origin: https://evil.example` → **403**; missing token → **401**; wrong token → **401**; `OPTIONS` preflight with allowed origin → **204**; `.include /etc/passwd` → **400** `include path '/private/etc/passwd' at line 2 is outside --sandbox-includes` (path canonicalized); `.include` of a file **inside** the sandbox → 200 live ngspice op run (33 ms); live `.tran` RC deck → 200 (15 ms, transient executed). Bridge killed cleanly at phase end.

---

### QA-6: Hostile Input, Crash Resistance & Security Sandbox Fuzzing
**Goal:** Deliberately try to crash FerroSchem or bypass safety checks using malformed inputs (testing the `"Never crash"` rule from `AGENTS.md`).

**Checks to run (all test inputs placed under `/tmp/ferroschem-m10b-qa/fuzz/`):**
1. **Malformed Schematics & Symbols (`.sch` / `.sym` / `.fsch` / `.fsym`):**
   - Deeply nested `[...]` embedded symbols (`100+` levels), deeply nested S-expressions (`(list ...)`), unclosed `{...}` / quotes, `NaN`/`Inf`/`1e308` coordinates, 0-point wires/polygons, invalid UTF-8 bytes, oversized single lines, cyclic subcircuit references (`A -> B -> A`).
   - Feed into `ferroschem-cli netlist`, `render`, `erc`, `export`, `make-symbol`, and `exec`. Expect **clean non-zero errors**, ZERO panics/SIGABRT/SIGSEGV/hangs!
2. **Malformed `.raw` & Corner Overrides:**
   - Truncated Binary `.raw` mid-double, mismatched `No. Points` / `No. Variables`, negative/huge `No. Points: 9999999999`, `NaN`/`Inf` doubles, zero-variable `.raw`, malicious `--corner` names/sections/params (`"tt; !whoami"`, ``"`id`"``, `-999°C`).
   - Feed into `ferroschem-cli sim --raw` / `--corner`. Expect clean errors, ZERO panics.
3. **Hostile Tcl / Lua / `.control` Injection:**
   - Test `.control\nshell id\n.endc`, `.control\n!ls\n.endc`, `codeload`, `pipe`, infinite recursion in `tcleval(...)`, infinite loop in `lua(...)` passed to `exec` `script.eval` and `sim-bridge`. Expect fuel exhaustion / `UnsafeDeck` error within `< 1s`.
4. **Full Regression Suite Verification Check:**
   - Confirm whether `cargo test` across non-loopback crates + unsandboxed `mcp`/`cli`/`desktop` stays 100% clean or note any flakes.

**QA-6 Recorded Observations:**
Runner: `qa6_make_fuzz.py` (corpus, 26 files) + `qa6_fuzz.py` (80 checks, per-check 15–30 s timeouts); full log `logs/qa6_fuzz_output.txt`, machine-readable `logs/qa6_fuzz_results.jsonl`. Panic-marker scan on every stdout/stderr (`panicked at`, `unreachable`, unwrap/overflow/index messages, SIGSEGV/abort signals).

**Result: 80/80 checks produced either a clean non-zero error or a safe exit-0; ZERO panics, ZERO hangs, ZERO SIGABRT/SIGSEGV.**

| Battery | Checks | Outcome |
|---|---:|---|
| Malformed `.sch`/`.sym` × {netlist, render, erc, export, make-symbol}: 120-level embedded-`[` nesting, 600-deep S-expressions, unclosed `{`, unclosed `"`, `nan`/`inf`/`1e308` coords, zero-point wire/poly/arc, invalid UTF-8, 4 MB single line, cyclic A↔B | 60 | Clean format errors for nesting/sexp/braces/quotes/NaN/UTF-8 (exact messages, e.g. `non-finite coordinate 'nan' is not allowed`, `unterminated '{...}' string`, `input is not valid UTF-8`); 4 MB line accepted (netlist 0.11 s, render 4.04 s bounded); **cyclic A↔B silently drops the instance, exit 0, no diagnostic → M10B-023** |
| Malformed `.raw` × `sim --raw`: truncated mid-double, `No. Points: 9999999999`, var-count mismatch, `nan`/`inf` doubles, zero variables, negative points | 6 | All clean errors: `truncated Binary payload`, `point count exceeds MAX_POINTS_PER_SIGNAL`, `declared 7 variables, but parsed 3 entries`, `plot X axis contains non-finite values`, `plot must declare at least 1 variable`, `invalid No. Points ' -5'` |
| Hostile `--corner` on live colpitts: `tt; !whoami`, `` `id` ``, `tt:-999:tt`, `../../etc/passwd`, `` | 5 | No shell execution or traversal effect (names treated literally, exit 0); temp range validated (`-999 out of range (-273.15..=1000.0)`); empty name clean error. Safe but permissive → observation |
| Hostile `.control` decks via `sim-bridge` (token + sandbox): `shell id`, `!ls`, `codeload`, `pipe`, `while true` loop | 5 | `shell`/`codeload`/`pipe` → **400** `dangerous .control command rejected at line 3`; `!ls` → **400** `shell escape '!' rejected`; `while true` → **504 at exactly the 5,000 ms `timeout_ms`** (wall-clock bound only, no fuel → M10B-024) |
| Lua fuel via `exec script.eval`: infinite loop, infinite recursion, `os.execute("id")` | 3 | `script limit exceeded: lua script exceeded fuel limit` in **0.02–0.03 s** for both loops; `os.execute` blocked (`expected table, found nil` — sandbox has no `os`) |
| `cargo test --workspace` (full regression, unsandboxed) | 463 tests / 26 binaries | **EXIT 0, 463 passed, 0 failed** — log `logs/qa6_cargo_test_full.txt`; no flakes observed |

**Security posture confirmed:** sim-bridge rejects dangerous `.control` commands and out-of-sandbox `.include`s (QA-5), bearer auth and CORS allowlist enforced (QA-5); Lua sandbox denies `os`; corner names never reach a shell; hostile coordinates/UTF-8/structures rejected at the format layer with precise messages.

---

## Detailed Findings Log

> Log every discovered bug, parity difference, crash, or UX issue below using sequential IDs (`M10B-001`, `M10B-002`, ...).

| ID | Phase | Severity | Area (`crate` / `app`) | Summary | Minimal Repro Command / File | Observed vs. Expected | Status |
|---|---|---|---|---|---|---|---|
| M10B-001 | QA-1 | `[P1-WRONG-OUTPUT]` | `netlist` + `format` | Sheet-backed subcircuit symbols with no `B` pin boxes silently dropped (no diagnostic, exit 0); legacy `G {type=…}` `.sym` fallback also missing | `env PDK=sky130A PDK_ROOT=/Users/me/pdks ./target/release/ferroschem-cli netlist /Users/me/pdks/sky130A/libs.tech/xschem/sky130_tests/top.sch --rcfile …/xschemrc --lib …/xschem --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices` | Ferro 192 L, 0 subckt defs, `x1..x6` gone vs golden 6,270 L / 88 subckts; 198 pinless syms affected across PDKs. *Verified fix:* `top.sch` emits 4,980 L / 85 subckts (`x1 test_nmos` + `mips_cpu/top` via two-pass `find_asset_file`); `IHP_testcases.sch` 455 L / 38 subckts / 0 diags; `0_top.sch` 485 L / 58 subckts / 0 diags. (`G`-fallback was already present; regression test added.) | `FIXED (VERIFIED)` |
| M10B-002 | QA-1 | `[P1-WRONG-OUTPUT]` | `netlist` | `global=ground` symbol property ignored → `.GLOBAL GND` never emitted (hierarchical GND connectivity change) | same cmd on `/Users/me/pdks/ihp-sg13g2/libs.tech/xschem/sg13g2_tests/sp_mim_cap.sch` (PDK=ihp-sg13g2) | golden ends `.GLOBAL GND` + `.end`; ferro omitted GND global. *Verified fix:* `sp_mim_cap` emits `.GLOBAL GND`; `test_lvs_ignore` emits `.GLOBAL GND` + `.GLOBAL VDD` | `FIXED (VERIFIED)` |
| M10B-003 | QA-1 | `[P2-PARITY-DIFF]` | `netlist` | Malformed bus save line `.save v(a[255]a[254]…a[0])` (bits concatenated, no separators) emitted in addition to correct per-bit saves | same cmd on `sky130_tests/test_carry_lookahead.sch`; grep `^\.save` | *Verified fix:* `try_split_save_probes` in `crates/netlist/src/spice_format.rs` now splits on both `','` and ASCII whitespace; covered by `splits_space_and_comma_separated_bus_save_probes`. | `FIXED (VERIFIED)` |
| M10B-004 | QA-1 | `[P2-PARITY-DIFF]` | `netlist` | `netlist_commands`-type symbol `value` payload (`.control` blocks) never emitted into netlist | same cmd on `sky130_tests/test_multisim.sch` | *Verified fix:* Built-in `sim_is_ngspice`/`sim_is_xyce`/`sim_is_Xyce`/`sim_is_vacask` Tcl procs (default `ngspice`, overridable by `xschemrc` or `--simulator`/`netlist.spice { simulator }`). Retest on `test_multisim.sch`: emits `.control ... .endc` by default and switches to `.print tran ... .tran` with `--simulator xyce`. | `FIXED (VERIFIED)` |
| M10B-005 | QA-1 | `[P2-PARITY-DIFF]` | `netlist`+`script` | Tcl generator symbols (`*.tcl` with `(@param\)`) unresolved → instances netlisted with wrong fallback nets | same cmd on `sky130_tests/test_generators.sch` | *Verified fix:* Sandboxed Tcl generator interpreter + `cmd_scan` + `resolve_instance_symbol` + pass-through duplicate-pin shorting + `.tcl` autoloading (`core`/`script`/`render`/`netlist`/`engine`/CLI/Desktop). Retest on both `reference/.../generators/test_generators.sch` and `sky130_tests/test_generators.sch`: emits `R1 VDD VSS 1k m=1`, `C1 net1 VSS 1p m=1`, `C2 VDD VSS 1p m=1`, `R2 VDD net1 100 m=1`, `* shorted: R3 VDD <--> VDD 0.1` with `diagnostics: []`. | `FIXED (VERIFIED)` |
| M10B-006 | QA-1 | `[P1-WRONG-OUTPUT]` | `netlist` | `type=primitive` / extensionless / >256 stdcell symbols not netlisted → mass instance loss | same cmd on `xschem_verilog_import/audiodac.sch` / `counter.sch` / `sky130_tests/all_sky130_gates.sch` | *Verified fix:* pinless `primitive` classified as `Device`, extensionless `.sym`/`.fsym` fallback in `find_asset_file`, `MAX_AUTOLOAD_FILES=4096` + `ensure_all_sheet_symbols_loaded`. Retest: `all_sky130_gates` 441 L / 0 diags, `counter` 128 L / 0 diags, `audiodac` 4,274 L / 0 diags | `FIXED (VERIFIED)` |
| M10B-007 | QA-1 | `[P2-PARITY-DIFF]` | `netlist` | `test_short_option.sch`: internal unnamed-net naming (`#net1` vs label-derived) and `short=` net assignment diverge from golden at identical instance pins | same cmd on `sky130_tests/test_short_option.sch` | *Adjudicated against `reference/xschem/src/netlist.c`:* `type=short` + `spice_ignore=short` already match `xschem`. Remaining diff on `test_short_option.sch` stems from stale cached `N {lab=NET_B}`/`N {lab=NET_C}` wire attributes from an earlier `$IGNORE=0` save; FerroSchem intentionally honors explicit wire `lab=` while `xschem` clears wire caches on netlist. | `CLOSED (BY DESIGN — RQ-003)` |
| M10B-008 | QA-2 | `[P2-PARITY-DIFF]` | `netlist` | rom8k: some device instances keep unexpanded template params (`w=wp l=lp`, no `ad/as/pd/ps`) where golden expands (`w=24u l=2.4u ad={24u*4.4u}…`); golden taps internal bus (`net1[12]`) where ferro uses untapped `net1` | `./target/release/ferroschem-cli netlist reference/xschem/xschem_library/rom8k/rom8k.sch --no-rcfile --lib reference/xschem/xschem_library --lib …/devices` vs golden (run from `rom8k/` cwd); `qa2/rom8k_v2.v2.semantic.diff` | *Verified fix:* `w=wp l=lp` in `rom8k/lvnot.sch` matches golden `xschem` (`wp`/`lp` are `.subckt lvnot` params). Fixed `infer_unnamed_bus_width` + `record_claimed_net_name` in `crates/netlist/src/connectivity.rs`: `rom8k.sch` now emits `x0[12] LDA[12] LDCP_B VCC net1[12] VCC VSS VCC VSS LD2QHDX4stef` matching golden. | `FIXED (VERIFIED)` |
| M10B-009 | QA-2 | `[P1-WRONG-OUTPUT]` | `netlist` | `--flat` does not flatten: rom8k flat output = 437 L with **0 device lines**, unexpanded subcircuit refs remain | `./target/release/ferroschem-cli netlist reference/xschem/xschem_library/rom8k/rom8k.sch --no-rcfile --lib … --flat` | *Verified fix:* `crates/netlist/src/spice_flatten.rs` recursively inlines subcircuits + autoloads hierarchy under `--flat`. Retest: `rom8k --flat` emits 24,342 L, 1,837 device lines, 0 unexpanded `rom2_*` calls | `FIXED (VERIFIED)` |
| M10B-010 | QA-2 | `[P2-PARITY-DIFF]` | `netlist` | SPICE mode hard-fails (exit 1) on parametric bus ranges `A[max:0]`/`DOUT[width-1:0]`; verilog/vhdl modes only emit `InvalidBusLabel` diagnostics; golden netlists fine | `./target/release/ferroschem-cli netlist reference/xschem/xschem_library/logic/testbench.sch --no-rcfile --lib … ` (spice) vs `--format verilog` (rc=0) vs golden `-s` (3,726 B OK) | *Verified fix:* Added `resolve_symbolic_pin_expr`, `eval_symbolic_bound`, balanced `[...]` `@@pin` scanning, and graceful `InvalidBusLabel` fallback in `crates/netlist/src/spice_format.rs`. Retest on `logic/testbench.sch`: exit 0, emits `x1 [ A B ] Y_NOR nor`, `x2 [ A B ] Y_NAND nand`. | `FIXED (VERIFIED)` |
| M10B-011 | QA-2 | `[P3-UX-PERF]` | `netlist` | VHDL float formatting emits unrounded doubles: `w => 4.9999999999999996e-6` vs golden `w => 5.0e-06` | netlist `logic/test_mos_verilog.sch --format vhdl`; `qa2/test_mos_verilog.vhdl.semantic.diff` | *Verified fix:* `format_clean_hdl_float` in `crates/netlist/src/hdl.rs` now rounds through a 12-sig-fig buffer; retest on `test_mos_verilog.sch --format vhdl` emits `w => 5e-6`, `l => 1.8e-7`. | `FIXED (VERIFIED)` |
| M10B-012 | QA-2 | `[P2-PARITY-DIFF]` | `netlist` | Default Verilog port-declaration style diverges from golden `xschem -w` (1995 bare port-list + body decls vs golden's `output reg [6:0] …` in port list) | netlist `binto7seg/top.sch --format verilog` vs golden `-w`; `qa2/binto7seg_top.verilog.semantic.diff` | *Verified fix:* Flipped `VerilogOptions.verilog_2001` default to `true` (`crates/netlist/src/verilog.rs`, `crates/engine/src/query.rs`, CLI `netlist`) matching `xschem -w`, and added `--verilog-1995` opt-out. Retest on `binto7seg/top.sch`: emits Verilog-2001 `output reg [6:0] oseg2,` header by default and reverts cleanly with `--verilog-1995`. | `FIXED (VERIFIED)` |
| M10B-013 | QA-2 | `[P3-UX-PERF]` | `render` | Text layout nits: xTAG GPL block line spacing overlaps; `pon_reset_` labels ellipsized (`pon_reset…`); testbench noconn-cluster instance designators overlap net labels | `./target/release/ferroschem-cli render reference/xschem/xschem_library/xTAG/xTAG.sch -o … --format png --width 1920 --height 1080 --lib …`; inspect `plots/qa2_xTAG.png`, `plots/qa2_testbench.png` | *Verified fix:* Increased multi-line spacing to `1.45` (`stroke_font.rs`), emitted SVG `<tspan x="..." dy="1.45em">` (`svg.rs`), and added Unicode stroke glyphs (`•`, `—`, `…`, `Ω`, etc.). Verified `xTAG` SVG output uses `dy="1.45em"`. | `FIXED (VERIFIED)` |
| M10B-014 | QA-3 | `[P3-UX-PERF]` | `cli`/`sim` | Sim failures hide ngspice stderr: reports only `ngspice exited with code 1 without readable .raw`, never the actual `Undefined parameter [vcc]` lines | `./target/release/ferroschem-cli sim reference/xschem/xschem_library/ngspice/and_ngspice.sch --no-rcfile --lib … --tran 1n 100n` vs manual `ngspice -b` on same deck | *Verified fix:* `format_ngspice_failure_log` in `crates/sim/src/native.rs` filters blank lines, prioritizes error/undefined/cannot/fatal lines from `stderr`/`stdout`, and caps excerpt at 30 lines; covered by unit test and live `and_ngspice.sch`. | `FIXED (VERIFIED)` |
| M10B-015 | QA-3 | `[P2-PARITY-DIFF]` | `cli`/`sim` | `--corner` silently ignores `--deck-out` and `--raw-out` (flags handled only in the non-corner branch, `apps/ferroschem-cli/src/sim.rs:432-458` vs `:474-494`) | `sim tb_bandgap.sch --corner tt:27:tt --tran 100n 30u --deck-out F --raw-out G --json` → rc=0, neither file created, no diagnostic | *Verified fix:* Added `sanitize_corner_filename`, `resolve_corner_output_path`, and `run_corners_and_write_outputs` (`apps/ferroschem-cli/src/sim.rs`). Retest on `colpitts_xschem.sch` (`tt:27`, `ff:-40`, `ss:125`): writes all 3 `.cir` & `.raw` files, reports `deck_out`/`raw_out` in JSON, and overlay merge (`RQ-009`) succeeds across all 3 corners. | `FIXED (VERIFIED)` |
| M10B-016 | QA-3 | `[P1-WRONG-OUTPUT]` | `sim`/`netlist` | Sim-prepare deck drops `.save v(...)` when `--lib .../devices` omitted or `.control` `save` active under Quick-Sim override | `sim tb_bandgap.sch … --rcfile … --lib …/sky130A/libs.tech/xschem --spiceinit … --tran 100n 5u --deck-out D --measure v(vbg) --json` | *Verified fix:* added `devices/spice_probe.sym` + `devices/vsource_arith.sym` to builtins, forwarded `netlist.diagnostics`, and preserved `.control` `save` in Quick-Sim mode. Retest without `--lib devices`: 18 `.save v(...)` lines, `E5 TEMPERAT` present, `ngspice` measures `v(vbg)` (`last=1.132 V`, `max=1.318 V`) | `FIXED (VERIFIED)` |
| M10B-017 | QA-3 | `[P3-UX-PERF]` | `render`/`waveform` | Plot title separator glyph falls back (`•` renders as `⧠`/`⌀`-like box in PNG/SVG titles); legend truncated on high-signal-count plots (6 chips of 1300+ traces); measured trace not visually highlighted among overlays | inspect `plots/qa3_corners.png`, `qa3_large_binary.png`, `qa3_overlay.png`, `qa2_*.png` titles | *Verified fix:* Added Unicode stroke glyphs (`—`, `–`, `•`, `·`, `°`, `±`, `µ`, `μ`, `Ω`) in `stroke_text.rs`, added `+{remaining} more` overflow indicator in SVG/PNG legends (`crates/waveform/src/render.rs`), and prioritized `--measure` signals when `--signal` is omitted in `apps/ferroschem-cli/src/sim.rs`. | `FIXED (VERIFIED)` |
| M10B-018 | QA-4 | `[P3-UX-PERF]` | `python` SDK / `engine` | `sch.prop.set` target requires numeric `index` (no name resolution); SDK `place(name=…)`/`set_prop({…,"name":…})` silently ignore the unsupported `name` option instead of erroring or resolving it | `qa4_sdk.py` v1 trace: `Batch aborted … missing non-negative 'target.index'`; `place(name="QR1")` created instance auto-named `R1` | *Verified fix:* Added `target.name` resolution for instances/pins (`crates/engine/src/edit.rs`), top-level `name` alias in `sch.instance.place` (`edit_instance.rs`), strict `_ALLOWED_PLACE_OPTS` `TypeError` checks and `_resolve_prop_target` across `Session`/`BatchBuilder` (`python/ferroschem/session.py`); covered by engine & Python SDK tests. | `FIXED (VERIFIED)` |
| M10B-019 | QA-4 | `[P3-UX-PERF]` | `desktop` | Desktop leaves stale `session.json` (0600) behind after clean exit; stale-file `connect` fails cleanly with `Connection refused` but the leftover file is clutter | launch desktop with `--control-session F`, kill it, `ls F` | *Verified fix:* Implemented `eframe::App::on_exit` and `Drop` on `DesktopApp` (`apps/ferroschem-desktop/src/main.rs`) to drop `ControlServer` cleanly on exit; verified by `on_exit_cleans_up_control_session_discovery_file`. | `FIXED (VERIFIED)` |
| M10B-020 | QA-5 | `[P0-CRASH]` | `web` bridge | `window.ferroschem.dispatch(<non-string cmd>)` traps the wasm module (`Error: unreachable`), killing eframe's render loop | `window.ferroschem.dispatch({ action: 'set_view' })` in console of a live page | *Verified fix:* `JsValue` validation in `ferroschem_dispatch` + `parse_dispatch_inputs` + JS boundary checks in `index.html`. Live Chrome DevTools test on freshly staged `dist/` returns `{ok:false,error:...}` with 0 console panics and subsequent `set_view` drains cleanly | `FIXED (VERIFIED)` |
| M10B-021 | QA-5 | `[P3-UX-PERF]` | `web`/`ui-egui` | No bridge command to join plots to the FerroWave overlay strip or switch the active plot; `waveform_overlay_count` stays 1 with 3 corner-tagged plots loaded; a11y tree is canvas-only so UI-only controls can't be driven headlessly | load 3 corner raws via `sim.load_raw {append,corner}`, read `state().waveform_overlay_count` | *Verified fix:* Added `WaveformUiState::{select_plot,set_overlay_plots}`, `waveform_active_plot`/`waveform_overlay_plots` snapshot fields, and `"set_waveform_plot"` / `"set_waveform_overlays"` bridge commands; verified by `bridge_controls_multi_corner_waveform_overlays_and_active_plot`. | `FIXED (VERIFIED)` |
| M10B-022 | QA-5 | `[P3-UX-PERF]` | `web` responsive | At 640×740 the top-bar status pills (`Saved locally`, `Ferro Light`) overlap the truncated document tab and each other | open app in 640×740 popup, `load_sample`, inspect `screenshots/08_narrow_640x740.png` top bar | *Verified fix:* Responsive top bar (`crates/ui-egui/src/shell.rs`) reserves right-control width, bounds tabs + `+` in a clipped `ScrollArea`, switches controls to icons `<840 px` and persistence pill to compact dot `<760 px`; verified overlap-free at `640×740` by `narrow_640x740_top_bar_controls_and_tabs_do_not_overlap`. | `FIXED (VERIFIED)` |
| M10B-023 | QA-6 | `[P2-PARITY-DIFF]` | `netlist`/`format` | Cyclic subcircuit references (A→B→A) silently drop the cyclic instance (exit 0, zero diagnostics) instead of a clean error/warning; recursion is safely bounded (no hang) but the drop is silent | `./target/release/ferroschem-cli netlist /tmp/ferroschem-m10b-qa/fuzz/cyc_a.sch --no-rcfile --lib … ` | *Verified fix:* Seeded `active_sheet_stack` with top sheet via `sheet_cycle_key` across SPICE/Verilog/VHDL so `A -> B -> A` returns `Err(NetlistError::SubcircuitCycle)`, while `ErcRule::SubcircuitCycle` reports an `Error`-severity ERC finding without aborting. Verified `sky130_tests/top.sch` still emits 86 `.subckt`s with zero false cycles. | `FIXED (VERIFIED)` |
| M10B-024 | QA-6 | `[P3-UX-PERF]` | `sim`/`cli` | `.control` infinite loops on `sim-bridge` are bounded only by wall-clock `timeout_ms` (504 after exactly 5,000 ms in test), unlike the Lua fuel limit (0.03 s); a hostile deck can hold the single bridge job lock for the whole timeout (concurrent requests get 429) | POST `/v1/sim/run` with `fuzz/ctl_loop.cir` | *Verified fix:* `validate_deck_safety` rejects unconditionally infinite `.control` loops/jumps, and `validate_bridge_control_safety` rejects `.control` loops on `sim-bridge` `POST /v1/sim/run` immediately with HTTP `400 Bad Request`; covered by unit & `sim_cli` HTTP tests. | `FIXED (VERIFIED)` |

### Finding Details & Artifacts

#### M10B-001: Subcircuit symbols without pin boxes silently dropped from netlists (P1, highest priority)
- **Repro:** `env PDK=sky130A PDK_ROOT=/Users/me/pdks ./target/release/ferroschem-cli netlist /Users/me/pdks/sky130A/libs.tech/xschem/sky130_tests/top.sch --rcfile /Users/me/pdks/sky130A/libs.tech/xschem/xschemrc --lib /Users/me/pdks/sky130A/libs.tech/xschem --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices` → exit 0, **zero diagnostics**, 192-line netlist.
- **Observed:** all six hierarchical instances (`x1 test_nmos … x6 test_diode`) and all 88 `.subckt` definitions absent; golden `xschem` emits 6,270 lines. Artifacts: `diffs/ferro_top.spice`, `diffs/sky130A__sky130_tests__top.sch{.diff,.semantic.diff}`, `diffs/sky130A__sky130_tests__top.sch/golden/top.spice`.
- **Blast radius (census script inline in QA-1 observations):** 198 subcircuit `.sym` files with zero `B` pin boxes — sky130A 46, ihp-sg13g2 94, gf180mcuD 58. Confirmed-gutted netlists: `top.sch` (−5,664 L), `test_carry_lookahead.sch` (−1,429 L), `IHP_testcases.sch` (−658 L, 100% empty), `gf180mcuD tests/0_top.sch` (−324 L), adder chain (`adder_4/16/64/256bit`, `tb_bandgap` partially spared only because `bandgap.sym` has pin boxes).
- **Root cause 1 (primary):** `crates/netlist/src/connectivity.rs:74` — `SymbolRole::classify` maps any symbol without a recognized `type=` **and** empty `pins` to `Ignored`; `connectivity.rs:378-380` then `continue`s with no diagnostic. xschem netlists these via the backing `.sch` sheet regardless of symbol pin boxes (pins come from sheet ports).
- **Root cause 2 (secondary, legacy):** `crates/format/src/xschem/parser.rs:250-255` stores `G {…}` only as a VHDL netlist block. xschem `src/save.c:3719-3727` swaps `G` into symbol props when the file is a `.sym`, `K` is absent, and `G` carries `type=`. 23 sky130A symbols (xschem 2.9.8-era) are `G`-only.
- **Expected:** sheet-backed subcircuit instances netlist via their `.sch` (as golden does); at minimum, an unresolvable/dropped instance must raise a diagnostic — silent hierarchy loss violates the netlist-trust contract. ERC partially detects the fallout (245 `unconnected_pin` warnings on `top.sch`) but netlist/export/sim consumers do not.

#### M10B-002: `.GLOBAL GND` never emitted (`global=ground` ignored) (P1)
- **Repro:** `env PDK=ihp-sg13g2 PDK_ROOT=/Users/me/pdks ./target/release/ferroschem-cli netlist /Users/me/pdks/ihp-sg13g2/libs.tech/xschem/sg13g2_tests/sp_mim_cap.sch --rcfile …` → semantic diff shows sole golden-only line `.GLOBAL GND` (`diffs/ihp-sg13g2__sg13g2_tests__sp_mim_cap.sch.semantic.diff`).
- **Mechanism:** `reference/xschem/xschem_library/devices/gnd.sym` carries `K {type=label … global=ground …}`; xschem `netlist.c:703 record_global_node(4,…)` records ground labels and prints `.GLOBAL <net>` (netlist.c:757). FerroSchem models `GlobalKind::{Global, Ground}` (`connectivity.rs:95-100`) and emits `.global VDD` for `global=1` labels, but `global=ground` labels (all `gnd.sym` instances) produce nothing.
- **Impact:** 139/263 PDK `.sch` files directly reference `gnd.sym`/`global=ground` (sky130A 14, ihp 98, gf180 27) plus transitive hierarchy. In hierarchical netlists GND becomes subcircuit-local instead of global → different simulation connectivity than xschem output.

#### M10B-003: Malformed concatenated bus `.save` lines (P2)
- **Repro:** netlist `test_carry_lookahead.sch` (cmd above) → `.save v(a[255]a[254]…a[0])` (×7 buses) alongside correct `.save v(a[255])` per-bit lines. Golden emits only per-bit lines.
- **ngspice check:** `qa1_ngspice_probe/probe.cir` (deck containing the junk line) → ngspice-47 exit 0, sim completes — tolerated, so P2 not P1; still invalid SPICE text and a parity break (risk in stricter simulators/LVS decks).

#### M10B-004: `netlist_commands` symbol payload dropped (P2)
- **Repro:** netlist `test_multisim.sch` → golden-only 7 lines: the whole `.control … .endc` block sourced from `C {devices/simulator_commands_shown.sym} … {name=COMMANDS1 simulator=ngspice value="….control…}"`.
- **Mechanism:** `connectivity.rs:61` classifies `type=netlist_commands` as `Ignored`; no code path emits the instance `value` into the netlist. rcfile user-architecture `.control` (as in `tb_bandgap.sch`) **is** emitted correctly — the gap is specific to the symbol path.

#### M10B-005: Tcl generator symbols → wrong nets (P2)
- **Repro:** netlist `test_generators.sch` → 6 `UnresolvedSymbol` diagnostics (`sky130_tests/tier.tcl(@lab\)`, `res.tcl(@value\)`) and instance nets differ from golden (`R1 VDD VSS 1k` vs `R1 net2 net1 1k`). Diagnostics are present but the CLI still exits 0 and writes a wrong netlist — consumers diffing against golden see silently wrong connectivity.

#### M10B-006: `type=primitive` symbols not netlisted (P1)
- **Repro:** netlist `xschem_verilog_import/audiodac.sch` (4,256 `UnresolvedSymbol` for `sky130_stdcells/diode_2` etc.), `counter.sch` (119), `all_sky130_gates.sch` (181, `mux4_4.sym`).
- **Mechanism:** open_pdks stdcell gallery symbols are `K {type=primitive format="@name @@A0 @@A1 … @prefix\\mux4_4" template=… extra=… verilogprefix=…}`; golden xschem expands the `format` template into device lines. FerroSchem has no primitive expansion → instances lost (diagnostics emitted). Affects the whole open_pdks stdcell/verilog-import flow.

#### M10B-007: `test_short_option` net naming / `short=` divergence (P2, needs adjudication)
- **Repro:** netlist `test_short_option.sch`; compare `diffs/sky130A__sky130_tests__test_short_option.sch.semantic.diff`. Golden names internal unnamed nets `#net1`; Ferro uses label-derived `NET_A/NET_C` and assigns different nets to identical instance pins (`x10` pin2 `NET_B` vs `NET_A`). Also 9 `ScriptEvalError` (`$IGNORE`) in default mode (known GUI-interactive var) + 1 `NetShort` diagnostic. May be benign naming philosophy or a real `short=` handling difference — developer to adjudicate (RQ-003).

#### M10B-008: rom8k partial param/parasitic expansion + bus-tap net naming (P2, possibly P1)
- **Repro:** `./target/release/ferroschem-cli netlist reference/xschem/xschem_library/rom8k/rom8k.sch --no-rcfile --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices` (golden: run `/opt/xschem/bin/xschem -n -s -q -x -i -o <dir> rom8k.sch` **from the `rom8k/` directory**).
- **Observed:** golden `m2 … cmosp w=24u l=2.4u ad={24u *4.4u} as={24u *4.4u} pd={24u *2 + 8.8u} ps={24u *2 + 8.8u} m=1` vs ferro `m2 DP a VCCPIN VCCPIN cmosp w=wp l=lp` (no expansion, no parasitics) — while other instances (`m7`, `m1`) **are** expanded identically, so the gap is per-symbol/per-template. Golden also taps the internal array bus per bit (`x0[12] … net1[12] …`) where ferro emits untapped `net1` at the same position (13/13 tap counts match; naming/tapping differs). Artifacts: `qa2/rom8k_v2.v2.semantic.diff` (945/311).
- **Impact:** unexpanded `w=wp`/missing `ad…` change simulation semantics if `wp` is undefined; QA-3 will attempt a live sim to confirm. Marked P2 pending that evidence (RQ-005).

#### M10B-009: `--flat` emits unflattened, device-free netlist (P1)
- **Repro:** `./target/release/ferroschem-cli netlist reference/xschem/xschem_library/rom8k/rom8k.sch --no-rcfile --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices --flat` → 437 lines, `grep -cE '^[XRMCV]'` = **0**, still contains `xcdec[15] … rom2_coldec` subcircuit references. Golden `-f`: 12,068 lines fully flattened. Artifact: `qa2/ferro_rom8k_flat.spice`.
- **Impact:** any consumer requesting a flat SPICE deck (simulators, LVS flow) gets a deck that fails with unknown-subcircuit errors; silent (exit 0, no diagnostics).

#### M10B-010: SPICE mode hard-fails on parametric bus ranges (P2)
- **Repro:** `./target/release/ferroschem-cli netlist reference/xschem/xschem_library/logic/testbench.sch --no-rcfile --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices` → exit 1, `error: netlist error: invalid bus expression 'A[max:0]': invalid integer 'max' in bus range 'max:0'`. Same file with `--format verilog`/`vhdl` → rc=0 with `InvalidBusLabel` diagnostics. Golden `xschem -n -s` netlists it to 3,726 B without error.
- **Note:** inconsistent strictness across output formats for the same input condition.

#### M10B-011: VHDL unrounded double formatting (P3)
- **Repro:** `--format vhdl` on `logic/test_mos_verilog.sch` → `w => 4.9999999999999996e-6` (×12) vs golden `w => 5.0e-06`. Numerically equal; text-diff/noise issue and a golden-diff stability hazard.

#### M10B-012: Default Verilog port-declaration dialect divergence (P2, adjudicate)
- **Repro:** `--format verilog` on `binto7seg/top.sch` vs golden `xschem -n -w`. Ferro: `module top (` + bare port names + body declarations (Verilog-1995 style). Golden: `module top⏎(⏎output reg [6:0] oseg2,…`. 32/67-line structural diff (`qa2/binto7seg_top.verilog.semantic.diff`). Decide which dialect the default should target (xschem `-w` default behavior is the compatibility anchor per AGENTS.md).

#### M10B-013: Render text-layout nits (P3)
- **Evidence:** `plots/qa2_xTAG.png` (GPL text line overlap; `pon_reset_` → `pon_reset…` ellipsis on pin labels), `plots/qa2_testbench.png` (noconn-cluster instance designators overlapping net labels). rom8k render verified faithful (empty right-side frames match source `B` boxes with zero content records). Golden headless PNG export produces no file (exit 0, silent) so no oracle comparison was possible overnight (RQ-006).

#### M10B-014: Sim CLI hides ngspice stderr on failure (P3)
- **Repro:** `./target/release/ferroschem-cli sim reference/xschem/xschem_library/ngspice/and_ngspice.sch --no-rcfile --lib reference/xschem/xschem_library --lib reference/xschem/xschem_library/devices --tran 1n 100n` → `error: simulation execution failed: ngspice exited with code 1 without readable .raw (…)`. Manual `ngspice -b` on the identical deck prints `Undefined parameter [vcc]` / `Cannot compute substitute` — the actionable diagnosis never reaches the CLI user. (The underlying circuit limitation itself is a fixture issue, not a bug.)

#### M10B-015: `--corner` silently ignores `--deck-out` / `--raw-out` (P2)
- **Repro:** `sim <tb_bandgap> --rcfile … --spiceinit … --corner tt:27:tt --tran 100n 30u --deck-out /tmp/x.cir --raw-out /tmp/x.raw --json` → exit 0, **neither file created**, no diagnostic.
- **Root cause:** `apps/ferroschem-cli/src/sim.rs:432-458` — with `--corner` the CLI routes through `sim.corners.set` + `sim.corners.run`; the `deck_out`/`raw_out` writes live only in the `else` (non-corner) branch at `:474-476` and `:492-494`.
- **Impact:** blocks inspecting/debugging corner decks and blocks producing same-circuit per-corner raws for `--overlay-raw` (the overlay test therefore used cross-circuit raws; see QA-3 observations).

#### M10B-016: Sim-prepare deck drops `.save v(...)` → zero voltage traces (P1)
- **Repro:** `env PDK=sky130A PDK_ROOT=/Users/me/pdks ./target/release/ferroschem-cli sim /Users/me/pdks/sky130A/libs.tech/xschem/sky130_tests/tb_bandgap.sch --rcfile …/xschemrc --lib …/xschem --spiceinit …/spinit --tran 100n 5u --deck-out /tmp/ferroschem-m10b-qa/qa3/tb_nocorner.deck --json`.
- **Observed:** prepared deck (`qa3/tb_nocorner.deck`) contains only `.save i(...)` lines; the CLI `netlist` for the same schematic emits 18 `.save v(...)` lines. Result: plot has 437 current vectors / **0 voltage vectors**; `--measure v(vbg)` → `signal 'v(vbg)' not found in plot 0`. Reproduced on corner and non-corner paths; colpitts (no save directives) unaffected.
- **Impact:** for real PDK testbenches that save voltages (most of them), requested voltage measurements/plots silently fail or omit traces — simulation output contradicts FerroSchem's own netlist. The sim netlist entry point diverges from the CLI netlist entry point; developer to locate the filtering step (prepare path vs netlist options).

#### M10B-017: Plot title glyph fallback / legend truncation / no measured-trace highlight (P3)
- **Evidence:** titles in `plots/qa3_corners.png` (`tb_bandgap⌀sch ⌀ Transient Analysis [tt] [tt, ff, ss]`), `qa3_large_binary.png`, `qa3_overlay.png` show a fallback glyph where `•` separators belong; `qa3_corners.png` legend shows 6 chips for 1,300+ traces with the measured signal not among them and not visually highlighted; same truncation pattern in `qa3_colpitts.png` (6 of 18 signals).

#### M10B-020: Web bridge traps on non-string `dispatch` cmd and freezes the app (P0 per taxonomy)
- **Repro:** serve `apps/ferroschem-web/dist`, open the app, then in the page console run `window.ferroschem.dispatch({ action: 'set_view' })` (object instead of string cmd).
- **Observed:** the call throws `Error: unreachable` (wasm trap); console then shows a second panic from eframe's panic handler: `panicked at wasm-bindgen-0.2.130/src/rt/mod.rs:843:5: assertion failed: old_size > 0` with a stack through `eframe::web::panic_handler`. After that the render loop is dead: `lastResult()` stays `null`, dispatched commands never drain (`lib.rs:108` drains inside `eframe::App::update`), the canvas freezes on the last frame (`screenshots/diag_frozen.png`), and even real CDP key events don't recover it; only a page reload does. On a freshly loaded page the same dispatch sequence drains normally (verified), isolating the trap as the cause.
- **Expected:** validate `cmd` at the glue boundary and return `{ok:false, error:…}` exactly as the `params_json` path already does (`apps/ferroschem-web/src/lib.rs:219-231`); a malformed automation call must not be able to kill the frame loop.
- **Notes:** my first (malformed) attempt also double-fired three `sim.load_raw` dispatches, which is why the corner dataset temporarily held 7 plots — an artifact of this bug's blast radius, not an app bug.

#### M10B-021: Overlay/active-plot control not reachable from the automation bridge (P3)
- **Repro:** load three corner raws (`execute sim.load_raw {raw_base64, append:true, corner}` ×3) → `sim.signals` shows `[tt]/[ff]/[ss]` plots, but `state().waveform_overlay_count` remains `1`; `waveform_state.rs:375-388 effective_overlay_plots` only counts plots the user toggled via the canvas `Overlay` chip, and no bridge command calls `toggle_overlay_plot`/active-plot selection; the a11y snapshot is `RootWebArea > Canvas + textbox` only, so headless UI driving is coordinate-guessing.
- **Impact:** the documented agent workflow ("verify `waveform_overlay_count == 3`") is impossible without a GUI; also blocks regression tests of the corner strip.

#### M10B-022: Top-bar badge/tab overlap at 640 px width (P3)
- **Evidence:** `screenshots/08_narrow_640x740.png`: the `Saved locally` pill and `Ferro Light` badge overlap the truncated second document tab (`rc_lowp…`) at 640×739; everything else (collapsed Browser/Inspector chips, canvas, zoom/history bars) lays out correctly.

#### M10B-023: Cyclic subcircuit references silently dropped (P2)
- **Repro:** `fuzz/cyc_a.sch` (`C {cyc_b.sym} …`) + `cyc_b.sym`/`cyc_b.sch` (`C {cyc_a.sym} …`) — `./target/release/ferroschem-cli netlist fuzz/cyc_a.sch --no-rcfile --lib <lib>` → exit 0, spice = `**.subckt cyc_a` / `**.ends` with **no instance and no diagnostic**.
- **Expected:** clean non-zero error or at least an `UnresolvedSymbol`-class diagnostic (fuzz contract). The recursion guard prevents hangs (good), but silently emitting an empty subcircuit is the same trust violation as M10B-001.

#### M10B-024: `.control` loops bounded only by wall clock on sim-bridge (P3)
- **Repro:** POST `/v1/sim/run` with `fuzz/ctl_loop.cir` (`.control while true … end .endc`) → HTTP 504 after exactly the requested `timeout_ms: 5000`.
- **Contrast:** the Lua script path rejects infinite loops in 0.02–0.03 s via fuel limit; `.control` promotion/execution has no iteration bound, so a hostile deck occupies the bridge's single job lock for the full timeout (other requests get 429).

---

## Suspicious / Retest Queue

> Flag anything uncertain here (e.g., unclear PDK setup assumptions, differences that may be benign formatting vs. real bugs, environment-dependent checks, or flaky runs) so the main developer can re-test and adjudicate before fixing.

| ID | Phase | Area | Why It Looks Suspicious | Exact Re-Test Command for Main Dev | Decision |
|---|---|---|---|---|---|
| RQ-001 | QA-0 | Golden oracle version | `plan/baseline-pdk-audit.md` (2026-12-04) recorded `/opt/xschem/bin/xschem` as `3.4.8RC`, but today it reports `XSCHEM V3.4.7`. Oracle binary changed between the audit and this run; golden diffs in QA-1/QA-2 are against 3.4.7. Not a FerroSchem bug, but dev should confirm the intended oracle version. | `/opt/xschem/bin/xschem --version` | `CLOSED (CONFIRMED 3.4.7)` |
| RQ-002 | QA-1 | rcfile `source` failure semantics | With a stale `PDK=sky130A` in the environment, every `ihp-sg13g2`/`gf180mcuD` netlist run hard-fails (exit 1) because their `xschemrc` does `source $PDK_ROOT/$PDK/.../xschem-menu`. Golden `/opt/xschem/bin/xschem` also fails (`exit 10`) on the same stale env. Decision: keep strict failure parity with `xschem` and append a PDK-mismatch hint in `load_xschemrc`. | `PDK=sky130A PDK_ROOT=/Users/me/pdks ./target/release/ferroschem-cli netlist /Users/me/pdks/gf180mcuD/libs.tech/xschem/tests/test_nfet_03v3.sch --rcfile /Users/me/pdks/gf180mcuD/libs.tech/xschem/xschemrc --lib /Users/me/pdks/gf180mcuD/libs.tech/xschem` | `CLOSED (MATCH XSCHEM + HINT)` |
| RQ-003 | QA-1 | M10B-007 adjudication | `test_short_option.sch` differences could be benign internal-net naming philosophy or a real `short=`/bus-mapping divergence; also file depends on GUI-interactive `$IGNORE`. | netlist + semantic diff commands in M10B-007 details | `CLOSED (BY DESIGN — RQ-003)` |
| RQ-004 | QA-1 | ERC cascade on `top.sch` | Verified `erc_sky130A__sky130_tests__top.sch.json`: the 245 `unconnected_pin` warnings were genuine unconnected showcase devices on `top.sch`. After fixing M10B-001 + two-pass `find_asset_file`, `erc --hierarchy` now descends across 19 sheets (`errors: 2, warnings: 1998, truncated: True`). | `./target/release/ferroschem-cli erc /Users/me/pdks/sky130A/libs.tech/xschem/sky130_tests/top.sch --rcfile … --lib … --hierarchy --json` | `CLOSED (VERIFIED)` |
| RQ-005 | QA-2 | M10B-008 severity | Unexpanded `w=wp` in `rom8k/lvnot.sch` matches golden `xschem` (subckt params); unnamed bus sizing fixed in `connectivity.rs` (`net1[12]`). | netlist rom8k (`cmd in M10B-008`) — emits `net1[12]` matching golden `xschem` | `CLOSED (VERIFIED)` |
| RQ-006 | QA-2 | Visual golden comparison | Improved multi-line line spacing (`1.45`) and SVG `<tspan dy="1.45em">` in `crates/render` for `xTAG.sch` GPL block readability; golden headless `xschem --png` remains a no-op upstream. | `render xTAG.sch -o xTAG.svg` (`dy="1.45em"` verified) | `CLOSED (IMPROVED — 1.45 LINE SPACING + TSPAN)` |
| RQ-007 | QA-2 | M10B-012 Verilog dialect | Flipped `verilog_2001` default to `true` (matching `xschem -w`) across `netlist`, `engine`, and `cli`, with `--verilog-1995` opt-out; verified on `binto7seg/top.sch`. | `netlist binto7seg/top.sch --format verilog` & `--verilog-1995` | `CLOSED (VERIFIED)` |
| RQ-008 | QA-3 | M10B-016 scope | Root-caused to 3 gaps: missing `spice_probe.sym`/`vsource_arith.sym` in builtins (QA-3 omitted `--lib .../devices`), discarded `netlist.diagnostics` in `sim.prepare`, and `override_mode` dropping `.control` `save`. All 3 fixed and verified on `tb_bandgap` without `--lib .../devices`. | `sim` + `--deck-out` on any PDK tb with `.save v(...)` without `--lib .../devices` | `CLOSED (VERIFIED)` |
| RQ-009 | QA-3 | Overlay same-circuit coverage | Re-tested after `M10B-015` fix with live `ngspice` on `colpitts_xschem.sch`: `--corner tt:27 ff:-40 ss:125 --deck-out ... --raw-out ...` wrote 3 `.cir`+`.raw` files and `sim --raw out_tt.raw --overlay-raw out_ff.raw --overlay-raw out_ss.raw --plot ... --measure 'v(out)' --json` merged all 3 corners cleanly. | `sim --raw out_tt.raw --overlay-raw out_ff.raw --overlay-raw out_ss.raw --plot … --json` | `CLOSED (VERIFIED)` |
| RQ-010 | QA-5 | Multi-corner overlay visual in GUI | Added `set_waveform_plot` & `set_waveform_overlays` bridge commands + `waveform_active_plot`/`waveform_overlay_plots` snapshot fields; verified 3-corner overlay count/list in `bridge_controls_multi_corner_waveform_overlays_and_active_plot`. | `apps/ferroschem-web/tests/bridge.rs` (`set_waveform_overlays { all: true }`) | `CLOSED (VERIFIED)` |
| RQ-011 | QA-5 | 640 px top-bar overlap | Added responsive `<840`/`<760` breakpoints + clipped tab `ScrollArea` in `crates/ui-egui/src/shell.rs`; verified zero intersection across all top-bar rects at `640×740`. | `crates/ui-egui/tests/ui_regressions.rs` (`narrow_640x740_top_bar_controls_and_tabs_do_not_overlap`) | `CLOSED (VERIFIED)` |
| RQ-012 | QA-5 | M10B-020 fix verification | Verified live in Chrome DevTools MCP against freshly built `apps/ferroschem-web/dist`: `dispatch({action:'set_view'})` returns `{ok:false,error:...}` with 0 console panics/traps, and subsequent `dispatch('set_view', {view:'home'})` drains cleanly. | `window.ferroschem.dispatch({ action: 'set_view' })` on a live page; then `dispatch('set_view',{view:'home'})` must drain | `CLOSED (VERIFIED)` |
