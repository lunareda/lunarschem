# 53 — Shared HDL Helpers, Bus Collapsing, and Verilog Netlisting

> **M10A Teaching Phase 2A:** Adding `crates/netlist/src/hdl_out/{hdl,verilog_format,verilog}.rs`, `netlist.verilog` in `L2 engine`, and `ferroschem-cli netlist --format verilog`.

---

## 1. The EDA Mental Model: SPICE vs. Structural HDL Netlisting

SPICE netlists are **bit-blasted and positional**: a 4-bit bus `DIN[3:0]` expands into four separate positional nodes (`DIN[3] DIN[2] DIN[1] DIN[0]`) inside `.subckt` headers and `X1 ...` instantiations.

Hardware Description Languages (Verilog and VHDL) are **typed, named, and vector-aware**:
1. **Ports & internal signals must be declared** with explicit directions (`input`/`output`/`inout`), Verilog types (`wire`, `reg`, `reg real`, `wire #20`), and packed or unpacked bit ranges (`wire [7:0] ibin`, `integer arr[0:3]`).
2. **Ports are omitted from internal wire lists:** Only internal non-port nets appear in the module's signal declaration section; unnamed nets (`#net1`) drop their leading `#` (because `#` introduces a simulation delay in Verilog!).
3. **Buses collapse back into vectors:** When a pin connects to `bcd0[3],bcd0[2],bcd0[1],bcd0[0]`:
   - If `bcd0` is an internal 4-bit bus (`declared_widths["bcd0"] == 4`), Verilog collapses it to `.bcd0( bcd0 )`.
   - If it is a sub-slice `bcd0[2],bcd0[1]`, Verilog emits `.bcd0( bcd0[2:1] )`.
   - If it mixes unrelated signals, Verilog emits concatenation `{A[3],A[2],B,A[0]}` (or compacts contiguous runs when `bitblast` is enabled).
4. **Vectorized instances become named arrays of scalar instantiations:** `U[1:0]` emits `U_1 ( ... );` and `U_0 ( ... );` because Verilog instance identifiers cannot contain `[...]`.
5. **Symbolic parameterized pin widths:** Digital symbols such as `sync_reg.sym` and `ram.sym` declare pins like `DATA_OUT[width-1:0]` or `A[max:0]`. The netlister must bind the connected bus (`DATA_OUT[7:0]`) directly without failing numeric range expansion.

---

## 2. Architecture: Replacing `xschem`'s Two-Stage C + `awk` Pipeline with Pure Rust

In `reference/xschem`, Verilog netlisting runs in two stages: C code (`verilog_netlist.c` + `token.c`) writes intermediate markers (`---- begin signal list`, `---- instance ... ?8`, `---- start primitive`), and `verilog.awk` (plus optional `convert_to_verilog2001.awk`) post-processes that text stream.

In FerroSchem (`L1 ferroschem-netlist`), we keep the entire pipeline strongly typed, `wasm32-unknown-unknown`-clean, and shared with upcoming VHDL netlisting (Phase 2B):

| Module | Responsibility |
|---|---|
| [`hdl.rs`](../../crates/netlist/src/hdl_out/hdl.rs) | Shared `split_bus_name`, `sanitize_hdl_ident`, `parse_spice_eng_number` (`10k` → `10000`), `collect_verilog_signals`, `classify_verilog_bus` / `collapse_verilog_bus`, and `classify_hdl_sheet_instances`. |
| [`verilog_format.rs`](../../crates/netlist/src/hdl_out/verilog_format.rs) | `VerilogPortDecl`, `VerilogParamDecl`, `extract_verilog_params` (filtering `name`/`extra`/`generic_type=time` and quoting `string` params), `emit_verilog_module_header` (Verilog-1995 & ANSI Verilog-2001), and `format_verilog_instance` (`verilog_format=` primitives + structural module calls). |
| [`verilog.rs`](../../crates/netlist/src/hdl_out/verilog.rs) | `VerilogOptions`, `VerilogNetlist`, `generate_verilog_with_evaluator`: `timescale`/`verilog_preprocessor` emission, `opin`/`iopin`/`ipin` ordering, `netlist_commands` + `V { ... }` user code, `verilog_stop`, `verilog_sym_def`, `verilog_extra`, cycle/depth-guarded recursion, and pure in-memory `split_files` map. |

---

## 3. Key Rust Patterns Used

### 3.1 Reusing Connectivity via `instance_overrides`
Just like `spice.rs`, `verilog.rs` runs a single `classify_hdl_sheet_instances` pass per sheet (evaluating `verilog_ignore`, `short`, and `lvs_ignore` — including `tcleval(...)` / `lua(...)` expressions) and passes `&ConnectivityOptions { instance_overrides: Some(&modes), respect_spice_ignore: false, .. }` into `extract_connectivity_with_options`. That guarantees `spice_ignore=true` blocks (which are SPICE-only) do not suppress Verilog elements, while `verilog_ignore=true` blocks (like `adc_bridge.sym`) are skipped consistently.

### 3.2 `wasm32`-Clean Multi-File Output (`BTreeMap<String, String>`)
Instead of writing `.v` files from inside `L1 netlist` or `L2 engine` (which would break `wasm32-unknown-unknown` and violate layering), `VerilogNetlist` returns:
- `text: String` — the complete combined netlist (always populated), and
- `files: BTreeMap<String, String>` — populated when `split_files: true` with `<module>.v` entries.

`apps/ferroschem-cli/src/netlist.rs` validates each filename against path traversal (`/`, `\`, `..`) and writes the split `.v` files into the `-o <dir>` directory on native targets.

---

## 4. Command & CLI Usage

- **Engine command (`L2`):** `Session::execute("netlist.verilog", &json!({ "verilog_2001": true, "bitblast": false, "split_files": false }))`
- **CLI:**
  ```sh
  # Default Verilog-1995 (inferred from .v extension or --format verilog)
  ferroschem-cli netlist top.sch --lib devices -o top.v

  # ANSI Verilog-2001 + bitblast + split per-module files
  ferroschem-cli netlist top.sch --format verilog --verilog-2001 --bitblast --split-files -o out_dir/
  ```
