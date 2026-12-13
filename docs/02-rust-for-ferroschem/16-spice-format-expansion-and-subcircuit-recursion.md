# SPICE Format Expansion, Zero-Panic Emission, and Subcircuit Recursion

In Milestone M3 Phase 3 (`crates/netlist/src/spice_out/spice_format.rs` and `crates/netlist/src/spice_out/spice.rs`),
we implemented flat and hierarchical SPICE netlisting in pure `L1` Rust.

---

## 1. Zero-Panic String Emission with `std::fmt::Write`

Formatting into an in-memory `String` via `std::fmt::Write` (`let _ = writeln!(out, ...);`) never
fails (allocating into `String` is infallible in `std`), requires zero intermediate `format!`
heap allocations per line, and eliminates `unwrap()` / `expect()` entirely.

---

## 2. Single-Pass SPICE `format=` Substitution (`spice_format.rs`)

`expand_format_string` scans a `format=` string once left-to-right:
- Adjacent `@spiceprefix@name` tokens stop cleanly at the second `@` (`token_end > idx + 1`),
  while `@@P` treats the double-`@` at the start as a pin-name lookup.
- Vectorized instances (`name=R5[3:0]`) reuse Phase 2's `map_pin_bus_to_instances` so one placed
  schematic symbol expands into `M` scalar SPICE element lines in deterministic order.
- Component lines normalize extra horizontal spaces left behind by unset optional tokens such as
  `@extra`, while `type=netlist_commands` (`code.sym`) preserves user indentation verbatim.

---

## 3. Cycle- and Depth-Guarded `.subckt` Recursion (`spice.rs`)

Hierarchical netlisting walks a directed graph of schematics (`top` → `inv` → …):
- **`emitted_subckts: BTreeSet<String>`** ensures each unique `.subckt` cell is emitted at most once
  even when instantiated multiple times (`X1`, `X2`).
- **`active_stack: Vec<String>`** tracks the current recursion path so self-referential or mutual
  cycles (`a -> b -> a`) immediately return `Err(NetlistError::SubcircuitCycle { chain })` instead
  of overflowing the stack, and depth is bounded by `MAX_SUBCKT_DEPTH = 32`.
- Because `SymbolResolver` lives in `L0 ferroschem-core`, both native desktop/CLI and `wasm32`
  browser builds run the exact same `generate_spice` function with zero filesystem calls.
