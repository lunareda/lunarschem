# 52. Xschem Format & SPICE Netlist Parity

In Milestone M9 we built the pure-Rust `crates/script` Tcl/Lua engine, lifting our 3-PDK `--strict` netlist pass rate from 24.0% to 85.6%. Milestone M10A Phase 1 closes the remaining format and SPICE netlister compatibility gaps cataloged in [`plan/baseline-pdk-audit.md`](../../plan/baseline-pdk-audit.md) so real PDK schematics match `/opt/xschem/bin/xschem` cleanly.

---

## 1. EDA & `xschem` Concepts Solved

1. **Stray Bare Quotes in Property Blocks:** Some real-world `.sch` files (notably IHP SG13G2 `sg13g2_tests_xyce/*.sch` and `start_page.sch`) contain a stray trailing `"` token after a closed quoted value (e.g. `value="\n.op\n"\n"`). In `xschem`'s `get_tok_value` (`src/token.c`), a bare token with no `=` is discarded at `}`/EOF rather than treated as an unclosed string literal.
2. **Modulo Array-Instance Bus Distribution:** When an array instance of width $M$ with $P$-bit pins connects to an $N$-bit bus where $M \cdot P$ is an integer multiple of $N$ (such as `C3[255:0]` pin `p` connected to a 32-bit net in `sky130_tests/test_carry_lookahead.sch`), `xschem` wraps signals modulo $N$: element `idx` pin bit `l` receives `nets[(idx * P + l) % N]`.
3. **Recursive `@token` Resolution & `expr(...)` Evaluation:** MOSFETs and complex subcircuits often nest `@token` references inside properties and formulas — for example `ad="expr('int((@nf + 1)/2) * @W / @nf * 0.29')"` or `model=@modeln` inside a subcircuit. `xschem` resolves `@token` references recursively (falling back to parent subcircuit attributes when needed) and then evaluates `expr(...)` / `expr_eng(...)` / `expr_eng4(...)`:
   - Constant expressions evaluate to clean SPICE numbers (`ad=0.29`).
   - Expressions containing symbolic SPICE parameters (`W_N`) fall back via `remove_expr`, stripping the `expr(...)` wrapper while keeping the quoted SPICE expression (`ad='int((1 + 1)/2) * W_N / 1 * 0.29'`).
4. **Subcircuit `extra=` Ports & `m=` Filtering:** A subcircuit `.subckt` header includes extra power/bulk ports listed in its `format=` string (`@VCCPIN @VSSPIN`, matching `extra="VCCPIN VSSPIN"`), while its default parameter list strips `name`, `model`, `spiceprefix`, `m`, and `extra` keys.
5. **`@savecurrent` & `.save` Normalization:** `xschem`'s `spice.awk` post-processor lowercases `.save` / `.print` probe directives, strips whitespace inside parentheses (`.save v( DP )` $\to$ `.save v(dp)`, `.save I(Vmeas)` $\to$ `.save i(vmeas)`), and splits comma-separated probe buses.
6. **`spice_sym_def` Port Matching:** When a symbol or instance provides an inline `spice_sym_def` containing `.subckt <cell> <p1> <p2> ...`, `@pinlist` reorders instance connections to match the `.subckt` header's port order.
7. **`lvs_netlist`, `lvs_ignore`, and `short`:** LVS extraction requires wrapping the top schematic as a `.subckt` (omitting `.end`), preferring `lvs_format`, stopping descent at `lvs_primitive=true`, skipping `lvs_ignore=true` elements/wires, and shorting terminals for `type=short` or `spice_ignore=short` / `lvs_ignore=short` while omitting the shorted dummy device from SPICE output.

---

## 2. Rust Implementation Walkthrough

### A. `State::Value`-Scoped Quote Toggling ([`tokens.rs`](../../crates/format/src/xschem/tokens.rs))
In `parse_properties`, quote state now toggles only when the lexer is actually inside a property value:

```rust
if state == State::Value && ch == '"' && !escape {
    quote = !quote;
}
```

Real unclosed quoted values (`name="unclosed`) are still rejected with `FormatError::Syntax`, while stray bare `"` tokens without `=value` are cleanly discarded.

### B. Uniform Modulo Bus Mapping ([`bus.rs`](../../crates/netlist/src/expand/bus.rs))
`map_pin_bus_to_instances` unifies 1-to-1, per-instance pin bus, scalar broadcast, and modulo array distribution into one bounds-checked rule (`expected % n == 0`), indexing safely via `nets.get((base + l) % n)`.

### C. Pure-Rust Bounded `expr(...)` Evaluator ([`expr.rs`](../../crates/netlist/src/expand/expr.rs))
`eval_expr` implements a zero-panic, `wasm32`-clean recursive-descent parser capped at `MAX_EXPR_DEPTH = 64`, supporting SPICE engineering suffixes (`f`, `p`, `n`, `u`, `m`, `meg`, `k`, `g`, `t`), math functions (`int`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `log`, `ln`, `exp`, `sqrt`, `round`, `round1`, `round6`), physical constants (`pi`, `e`, `k`, `h`, `echarge`, `abszero`, `c`), ternary `? :`, power `^`, and symbolic `remove_expr` fallback.

### D. Cycle-Guarded `@token` Expansion & Subcircuit Ports ([`spice_format.rs`](../../crates/netlist/src/spice_out/spice_format.rs))
- `expand_format_string_inner` tracks recursion depth (`MAX_TOKEN_RECURSION = 8`) and an `active_tokens` stack to break self-referential cycles while resolving parent subcircuit properties via `SpiceFormatEnv`.
- `subcircuit_port_names` walks a subcircuit's `format` / `lvs_format` up to `@symname`/`@model` to collect both `@pinlist` and standalone `@VCCPIN` / `@VSSPIN` extra ports.
- `extract_sym_def_subckt_ports` parses inline `.subckt` headers so `try_reorder_pinlist_from_sym_def` maps nets to matching port names regardless of symbol pin order.
- `normalize_save_or_print_line` lowercases and compacts `.save`/`.print` device probes without touching `netlist_commands` `.control` scripts.

### E. Single-Pass `InstanceIgnoreMode` Classification ([`connectivity.rs`](../../crates/netlist/src/connect/connectivity.rs), [`spice.rs`](../../crates/netlist/src/spice_out/spice.rs))
Rather than evaluating `spice_ignore="tcleval(...)"` twice (once for connectivity and once for emission), [`spice.rs`](../../crates/netlist/src/spice_out/spice.rs) evaluates each sheet once via `classify_sheet_instances` into `Vec<InstanceIgnoreMode>` (`Emit`, `Skip`, or `Short`) and passes that slice to `extract_connectivity_with_options` via `ConnectivityOptions`. Both `netlist.spice` in [`crates/engine`](../../crates/engine/src/select/query.rs) and `ferroschem-cli netlist` (`--lvs-netlist`, `--lvs-ignore`) expose these modes directly.
