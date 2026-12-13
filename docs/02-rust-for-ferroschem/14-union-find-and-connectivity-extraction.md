# Union-Find (`DisjointSet`), Hostile-Float Geometry, and Layer Promotion

In Milestone M3 Phase 1 (`crates/netlist`), we built pure-Rust electrical connectivity extraction
that compiles to `wasm32-unknown-unknown` and obeys FerroSchem's strict `#![deny(clippy::unwrap_used, clippy::panic)]` and `cargo xtask layers` rules.

---

## 1. Promoting Shared Pure Helpers to `L0 core`

`cargo xtask layers` enforces that sibling `L1` crates cannot depend on each other:
- `L1 ferroschem-render` already had `transform_symbol_point`, `parse_template_props`, and
  `SymbolResolver` / `MemoryLibrary`.
- `L1 ferroschem-netlist` needed those exact same abstractions — without depending on `render`!

Because those types use only `ferroschem_core` primitives and `std::collections::BTreeMap`, we
promoted them into `L0 ferroschem-core` ([`geometry.rs`](../../crates/core/src/geometry.rs),
[`props.rs`](../../crates/core/src/props.rs), [`resolver.rs`](../../crates/core/src/resolver.rs))
and kept `pub use ferroschem_core::...;` re-exports in `crates/render`. Result: zero code
duplication, zero new dependencies, and zero breakage in downstream crates.

---

## 2. Iterative, Bounds-Checked Union-Find (`crates/netlist/src/connect/union_find.rs`)

Connectivity is an **equivalence relation**: if wire A touches wire B, and wire B touches pin C,
then A, B, and C belong to the same net. The classic data structure for dynamic equivalence
classes is **Disjoint Set Union (DSU / Union-Find)**.

In C or garbage-collected languages, developers sometimes build graph nodes with raw pointers.
In safe Rust, **index-based `Vec` storage** is dramatically simpler, faster, and borrow-checker
friendly:

```rust
pub struct DisjointSet {
    parent: Vec<usize>,
    rank: Vec<u8>,
}
```

Two FerroSchem invariants shape `DisjointSet`:
1. **No `[i]` indexing or `unwrap()`:** Every lookup uses `.get(curr)?` / `.get_mut(curr)?` and
   returns `Option<usize>`, so an out-of-bounds index safely yields `None` instead of panicking.
2. **Iterative path halving + deterministic union-by-rank:** Recursion could blow the stack on
   adversarial long chains, so `find` loops iteratively while flattening every visited node toward
   its grandparent. When `rank` ties during `union`, the **smaller root index** always wins so
   results never depend on hash randomization.

---

## 3. Hostile-Float Geometry & Sweep-Line Pruning

User-supplied or parsed `f64` coordinates can contain `NaN`, `INFINITY`, or extreme magnitudes:
- `Point::is_finite(self)` guards both wires and transformed pins up front, emitting
  `ConnectivityDiagnostic::NonFiniteGeometry` rather than letting `NaN` poison comparisons.
- `point_on_segment` in [`crates/netlist/src/connect/geometry.rs`](../../crates/netlist/src/connect/geometry.rs)
  checks finiteness, performs an AABB reject padded by `COORD_EPSILON`, guards zero-length wires
  (`len_sq <= eps * eps`), and projects `p` clamped to `t ∈ [0.0, 1.0]`.
- To avoid $O(N^2)$ scans on large schematics (capped at `MAX_CONNECTIVITY_ENTITIES = 100_000`)
  without risking spatial-grid memory blowups on huge coordinates like `1e12`,
  `union_spatial_touches` sorts all wires and pins by `min_x` (using `f64::total_cmp`) and breaks
  out of the inner loop as soon as `rhs.min_x > lhs.max_x + COORD_EPSILON`.

---

## 4. Deterministic Output with `BTreeMap` and `BTreeSet`

Notice that `ConnectivityGraph` uses `BTreeMap` and `BTreeSet` instead of `HashMap`/`HashSet`.
Because `HashMap` uses randomized `RandomState` hashing, iterating over it produces non-deterministic
order across runs — bad for reproducible netlists, diffs, and snapshot tests. `BTreeMap` keeps net
names, wire mappings, and pin mappings deterministically sorted on every platform (native and `wasm32`).
