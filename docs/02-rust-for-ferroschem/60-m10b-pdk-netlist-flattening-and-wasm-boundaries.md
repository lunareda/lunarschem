# Chapter 60: Real-PDK Netlist Parity, Flat SPICE Expansion, and WASM FFI Boundaries

In **M10B Batch 1**, real open-source PDKs (`sky130A`, `ihp-sg13g2`, `gf180mcuD`), large reference designs (`rom8k`), and live browser automation exposed six critical (`P0`/`P1`) defects. Fixing them cleanly teaches four core EDA and Rust lessons.

---

## 1. Hardening the JS <-> WASM FFI Boundary (`M10B-020`)

`wasm-bindgen` generates JS glue that assumes TypeScript-like parameter types unless told otherwise. When [`ferroschem_dispatch`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/lib.rs#L219-L250) took `(cmd: String, params_json: String)`, passing an object `{ action: 'set_view' }` from JS caused `wasm-bindgen`'s glue to trap (`Error: unreachable`) before Rust ever executed, unwinding inside `eframe::web::panic_handler` and freezing the render loop.

**Rust + WASM Pattern:**
- Accept raw `JsValue` at the exported `#[wasm_bindgen]` boundary and validate `.as_string()` / `.is_null()` / `.is_undefined()` explicitly.
- Keep validation logic in a pure, host-testable helper [`parse_dispatch_inputs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/bridge.rs#L1200-L1220) in `bridge.rs` so `cargo test -p ferroschem-web` tests every malformed case without needing a browser.
- Add symmetric type and `JSON.stringify` `try/catch` guards in [`apps/ferroschem-web/index.html`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/index.html#L137-L150) so malformed automation calls return `{ ok: false, error: "..." }`.

---

## 2. Pinless Subcircuits, Primitives, `.GLOBAL GND`, and Two-Pass Asset Lookup (`M10B-001`, `M10B-002`, `M10B-006`)

### Why Pinless Symbols Exist in Real PDKs
In `xschem`, test-runner subcircuit symbols (`sky130_tests/test_nmos.sym`, `sg13g2_tests/mc_hv_nmos_cs_loop.sym`) and power-only standard cells (`sky130_stdcells/decap_8.sym`, `fill_*.sym`) have **zero `B 5` pin boxes** in the `.sym` file:
- Subcircuits get their `.subckt` ports from the backing `.sch` sheet's `ipin`/`opin`/`iopin` ports (or zero ports for standalone testbenches).
- `type=primitive` stdcells pass power rails through `extra="VGND VNB VPB VPWR prefix"` and `format="@name @VGND @VNB @VPB @VPWR @prefix\\decap_8"`.

Previously, [`SymbolRole::classify`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/netlist/src/connectivity.rs#L51-L82) placed `_ if sym.pins.is_empty() => Self::Ignored` before handling `subcircuit` or `primitive`, silently dropping 198 PDK subcircuit symbols and pinless stdcells. Checking `Some("subcircuit" | "primitive") => Self::Device` first restores the full hierarchy without emitting spurious non-electrical graphics (like `title` or `launcher`).

### `.GLOBAL` Semantics (`global=ground` vs `"0"`)
In `xschem` (`reference/xschem/src/netlist.c:703`), both `global=1` (`VDD`) and `global=ground` (`GND`) record global nodes and emit `.GLOBAL <name>`, skipping only literal `"0"` (SPICE's built-in reference node). [`EmitState::collect_globals`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/netlist/src/spice.rs#L329-L343) now collects both `GlobalKind::Global` and `GlobalKind::Ground` (except `"0"`), emitting one `.GLOBAL <net>` line per global.

### Two-Pass Asset Lookup (`find_asset_file`) and Lazy Materialization
Real PDK schematics exposed two subtle lookup bugs in [`find_asset_file`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-cli/src/assets.rs#L48-L96):
1. **Extensionless references:** Verilog-imported sheets write `C {sky130_stdcells/decap_8}` without `.sym`. Checking `.sym`/`.fsym` variants fixes resolution.
2. **Same-basename shadowing:** Searching exact relative path *and* basename inside the same `search_dirs` loop caused `mips_cpu/top.sch` to match `sky130_tests/top.sch` (the top sheet itself!) in `search_dirs[0]`, triggering a false `tb -> top -> tb` cycle. Splitting lookup into **Pass 1** (exact relative paths across all `search_dirs`) followed by **Pass 2** (basename fallback across all `search_dirs`) eliminates cross-directory collisions, while raising `MAX_AUTOLOAD_FILES` to `4_096` and calling [`ensure_all_sheet_symbols_loaded`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/lib.rs#L265-L297) prevents large stdcell sheets (`all_sky130_gates.sch`, `audiodac.sch`) from hitting a silent cutoff.

---

## 3. Recursive Flat SPICE Expansion (`M10B-009`)

Setting `hierarchical = false` (`--flat`) previously omitted `.subckt` definitions without expanding `X...` calls. [`crates/netlist/src/spice_flatten.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/netlist/src/spice_flatten.rs) implements a clean-room, `wasm32`-clean port of `reference/xschem/src/flatten.awk`:
- **Pass 1 (`join_continuation_lines`):** Preserves `.control`/`.endc` verbatim and joins `+` continuation lines outside `.control`.
- **Pass 2 (`parse_hierarchy`):** Extracts `.GLOBAL` names (plus `"0"`), parses `.subckt`/`.ends` port lists and default parameters (case-insensitively), and retains top-level header/postlude code (`.lib`, `.options`, `.model`).
- **Pass 3 (`expand_subckt`):** Recursively expands defined `.subckt` calls with `_<path>` instance suffixes and `<path>_` local node prefixes, maps formal ports to caller nets, leaves `.GLOBAL` nets unprefixed, substitutes parameters inside both bare tokens and expressions (like `VOL=' GAIN * V(A) '` or `ad='... * W_N ...'`), rewrites `.save v(...)` / `.save i(...)` references, and leaves **undefined** `.subckt` calls (such as PDK MOSFET/stdcell models) intact—bounded by `MAX_SUBCKT_DEPTH` and `MAX_FLAT_LINES`.

---

## 4. Built-in Voltage Probes, Sim Diagnostics, and `.control save` (`M10B-016`, `RQ-002`)

1. **Built-in probes:** Added `devices/spice_probe.sym` (`.save @attrs v( @@p )`) and `devices/vsource_arith.sym` (`VOL=' @VOL '`) to [`builtin_fundamentals()`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/library/fundamentals.rs#L213-L240) so PDK testbenches keep voltage probes even when `--lib .../devices` is not passed explicitly.
2. **Diagnostic transparency:** [`Session::prepare_sim_deck`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/sim.rs#L575-L598) now forwards `netlist.diagnostics` (e.g. `UnresolvedSymbol`) into `prepared.diagnostics` instead of dropping them silently.
3. **Quick-Sim `.save` preservation:** [`prepare_deck`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/config.rs#L353-L359) promotes `.control` `save ...` commands even under Quick-Sim override mode (`--tran`/`--ac`) whenever `config.save_signals` is empty, preventing `ngspice` from entering restrictive-save mode with zero voltage traces.
4. **PDK mismatch hint (`RQ-002`):** [`load_xschemrc`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/xschemrc.rs#L35-L49) preserves `xschem`'s strict failure on broken `source` commands while adding an actionable hint when `env(PDK)` disagrees with the PDK inferred from `--rcfile`.
