# 61. SPICE Parity, Sandboxed Tcl Generators, Cyclic Hierarchy & Corner Outputs (M10B Batch 2)

After **M10B Batch 1** fixed the critical web bridge trap and missing-instance netlist gaps, **Batch 2** tackled the nine `P2` semantic-parity and CLI findings (`M10B-003`, `004`, `005`, `007`, `008`, `010`, `012`, `015`, `023`) plus the open retest items (`RQ-003`, `RQ-005`, `RQ-007`, `RQ-009`).

The overarching lesson in this chapter is how **deterministic canonical keys**, **sandboxed first-class interpreters**, **graceful degradation on symbolic widths**, and **path-safe corner serialization** eliminate subtle discrepancies between FerroSchem, `xschem`, and `ngspice`.

---

## 1. Bus `.save` Splitting & Unnamed Array Bus Inference (`M10B-003`, `M10B-008`)

### Whitespace and comma splitting in `.save` probes (`M10B-003`)
In `crates/netlist/src/spice_out/spice_format.rs`, `try_split_save_probes` normalizes expanded bus expressions inside `.save v(...)` directives so multi-bit buses become one scalar `.save` entry per net bit instead of concatenating all bits onto one invalid SPICE line. Splitting only on `','` missed space-separated vectors like `a[255] a[254] ... a[0]`. Updating `try_split_save_probes` to split on both `','` and ASCII whitespace handles comma- and space-delimited bus expansions uniformly.

### Inferring widths for unnamed buses (`M10B-008`)
When two vectorized instances (for example `x0[12]` and `x1[12]`) connect directly by wire with no explicit wire label, `ConnectivityGraph` assigns a generated name like `net1`. Without inferring width from the attached pins and instance slice multipliers (`infer_unnamed_bus_width`), the SPICE formatter emits scalar `net1` instead of `net1[12]`.

The clean Rust invariant in `crates/netlist/src/connect/connectivity.rs`:
1. Track every explicitly claimed base net name via `record_claimed_net_name` before minting generated `#netN`/`netN` names so generated bus bases never collide with explicit labels.
2. When an unnamed net touches multi-bit pins or vectorized instances whose effective pin width is $W > 1$, size it consistently as `netN[W-1:0]` (falling back to scalar only when no vectorized pin attaches).

*Adjudication notes (`RQ-003` / `RQ-005`):* Inspection against `reference/xschem/src/netlist.c` confirmed that `type=short` + `spice_ignore=short` already match `xschem`; the remaining diff on `sky130_tests/test_short_option.sch` comes from stale cached `N {lab=...}` wire attributes in that fixture (`xschem` clears wire `lab` caches on netlist whereas FerroSchem honors explicit wire labels). Similarly, `w=wp l=lp` inside `rom8k/lvnot.sch` matches golden `xschem` because `wp`/`lp` are `.subckt lvnot` parameters.

---

## 2. Built-In `sim_is_*` Predicates & Sandboxed Tcl Generator Symbols (`M10B-004`, `M10B-005`)

### Simulator predicate procedures (`M10B-004`)
Symbols such as `devices/simulator_commands_shown.sym` contain `tcleval(...)` guards calling `sim_is_ngspice`, `sim_is_xyce`, `sim_is_Xyce`, or `sim_is_vacask`. In `xschem`, these come from runtime Tcl hooks and `xschemrc`. Without them, `netlist_commands` symbols fail `tcleval` silently and get omitted.

We added:
- `TclInterp::unset_global` and `set_spice_simulator` in `crates/script/src/tcl/{eval,builtins}.rs` and `crates/script/src/exec/runtime.rs`, defining built-in `sim_is_ngspice`, `sim_is_xyce`, `sim_is_Xyce`, and `sim_is_vacask` procs defaulting to `ngspice` while remaining overridable by `xschemrc`.
- `simulator: Option<String>` on `netlist.spice` (`crates/engine/src/{registry,query}.rs`) and `--simulator <name>` on `ferroschem-cli netlist` (`apps/ferroschem-cli/src/{netlist,main}.rs`).

### Generator symbols (`path.tcl(@param)`) across `core`, `script`, `netlist`, and `engine` (`M10B-005`)
An `xschem` generator instance encodes a Tcl call directly in its symbol reference string, such as `sky130_tests/tier.tcl(@lab\)` or `res.tcl(@value\)`:
- **`L0 core` (`crates/core/src/resolver.rs`):** Added pure-Rust helpers `is_generator_ref`, `parse_generator_ref`, `expand_generator_ref`, and `resolve_instance_symbol`, and switched symbol lookups across `render`, `netlist`, and `engine` to resolve per-instance expanded generator names cleanly.
- **`L1 script` (`crates/script`):** Split `stdout_buf`/`stderr_buf` in `TclInterp::cmd_puts` (`eval.rs`), implemented `cmd_scan` (`builtins.rs`), and added `eval_generator_script` / `eval_generator_script_with_fallback` (`runtime.rs`) so pure-Rust sandboxed Tcl runs everywhere (including `wasm32`) while Desktop/CLI can optionally fall back when a `NativeTclFallbackHost` is attached.
- **`L1 netlist` (`crates/netlist/src/connect/connectivity.rs`):** Added duplicate-pin pass-through shorting (`find_pass_through_symbols` / `type=show_label`) for generated symbols like `tier.tcl` whose backing template re-exposes the same net across duplicate pin names.
- **`L2 engine` + Hosts:** Added `LibraryProvider::load_script`, `MemoryLibrary::register_generator`, `Session::materialize_generator_symbols` (`crates/engine/src/lib.rs`), and `.tcl` autoloading in `apps/ferroschem-cli/src/assets.rs` and `apps/ferroschem-desktop/src/platform_io.rs`.

---

## 3. Symbolic Bus Fallback, Top-Sheet Cycles & Verilog-2001 Default (`M10B-010`, `M10B-023`, `M10B-012`)

### Parametric bus bounds in SPICE (`M10B-010`)
Schematics like `logic/testbench.sch` attach symbolic bus slices (`@@A[max:0]`, `DOUT[width-1:0]`). In `crates/netlist/src/spice_out/spice_format.rs`:
- `resolve_symbolic_pin_expr` and `eval_symbolic_bound` evaluate integer arithmetic when the parameter (`max`, `width`, etc.) is bound on the instance, template, or enclosing parent.
- When symbolic parameters remain unresolved, balanced bracket scanning preserves the `@@<pin>[...]` span and `distribute_pin_nets` degrades gracefully (emitting a `ConnectivityDiagnostic::InvalidBusLabel` diagnostic and passing the expanded net signals) instead of aborting SPICE netlisting.

### Top-sheet cycle seeding without basename collisions (`M10B-023`)
Seeding the recursion stack with the *root* sheet prevents an indirect `A -> B -> A` cycle from re-entering `A` once before failing, or silently dropping the back-edge. However, keying only by file basename (`top.sch`) would falsely trigger on `top.sch -> mips_cpu/top.sch`.

Adding `sheet_cycle_key` (`crates/netlist/src/lib.rs`) preserves relative subdirectories (`mips_cpu/top.sch`), seeded into `active_sheet_stack` across `spice.rs`, `verilog.rs`, and `vhdl.rs` so true cycles return `Err(NetlistError::SubcircuitCycle)`. Meanwhile, `run_erc_hierarchical` (`crates/netlist/src/erc.rs`) records `ErcRule::SubcircuitCycle` with `ErcSeverity::Error` and continues inspecting the rest of the hierarchy.

### Verilog-2001 by default (`M10B-012`, `RQ-007`)
To match `xschem -w` parity, `VerilogOptions::default().verilog_2001` (and serde default `default_true()`) in `crates/netlist/src/hdl_out/verilog.rs`, `netlist.verilog` in `crates/engine/src/query.rs`, and `ferroschem-cli netlist` in `apps/ferroschem-cli/src/{netlist,main}.rs` now default `verilog_2001` to `true`, with an explicit `--verilog-1995` opt-out alongside `--verilog-2001`.

---

## 4. Per-Corner `--deck-out` / `--raw-out` Path Resolution (`M10B-015`, `RQ-009`)

Previously, passing `--corner` in `apps/ferroschem-cli/src/sim.rs` dispatched directly to `sim.corners.run` and bypassed `--deck-out` and `--raw-out`. Routing `--corner` CLI runs through `run_corners_and_write_outputs` (`sim.corners.set` -> `sim.corners.prepare` -> per-corner write + `NativeNgspiceBackend::run` + `sim.load_raw { append, corner }`):
- Sanitizes untrusted corner names with `sanitize_corner_filename` (collapsing unsafe path separators, dots, and shell metacharacters, falling back to `"corner"` on empty strings).
- Resolves paths deterministically via `resolve_corner_output_path`: directories receive `<dir>/<sanitized>.<ext>`, single-corner file targets write the exact path, and multi-corner file targets write `<stem>_<sanitized>.<ext>`.
- Records written `"deck_out"` and `"raw_out"` paths directly in JSON `run.corners[*]`, enabling repeatable same-circuit `--overlay-raw` verification (`RQ-009`).
