# Recursive-Descent Bus Expansion and Bounded Fixed-Point Propagation

In Milestone M3 Phase 2 (`crates/netlist/src/expand/bus.rs` and `crates/netlist/src/connect/connectivity.rs`), we
implemented xschem's bus expression grammar (`expandlabel.y`) and `bus_tap` propagation in pure,
panic-free Rust.

---

## 1. Hand-Written Recursive Descent (`Parser<'a>`)

Instead of pulling in a C parser generator (`flex`/`bison`) or heavy macro crate, `expand_label`
uses a tiny zero-dependency recursive-descent parser over a borrowed string slice (`&'a str`) and
byte offset `pos: usize`:

- `parse_expr` handles `,` concatenation (`term (',' term)*`).
- `parse_term` handles **prefix** multipliers (`2*(A,B)` → repeat whole list) and **postfix**
  multipliers (`(A,B)*2` → repeat each element).
- `parse_atom` handles parenthesized sub-expressions `( ... )` or `ident` with an optional
  `[index_spec]trailer`.

A subtle real-world edge case: `"0"` (SPICE ground!) and `"123"` are valid **signal names**, not
syntax errors. `try_consume_prefix_mult` only consumes digits as a multiplier when whitespace-separated
`'*'` immediately follows them — otherwise `"0"` falls straight through to `parse_atom` as a scalar
net name.

---

## 2. Defending Against Hostile Bus Inputs (`MAX_BUS_WIDTH` & `MAX_BUS_DEPTH`)

Schematic files can contain malformed or adversarial bus strings such as `A[0:999999999]` or
deeply nested `((((...))))`. Expanding first and checking `.len()` afterward would OOM or hang!

Instead, `crates/netlist/src/expand/bus.rs` enforces two hard invariants **before allocating**:
1. `IndexRangeSpec::count()` computes the exact range length using `i64::abs_diff` and
   `checked_mul`, rejecting anything above `MAX_BUS_WIDTH` (`4_096`) in $O(1)$ time with
   `NetlistError::LimitExceeded`.
2. `Parser::parse_atom` tracks `depth` against `MAX_BUS_DEPTH` (`32`), preventing call-stack
   overflow on pathological parentheses.

---

## 3. Bounded Fixed-Point Propagation for `bus_tap`

Unlike a resistor or wire junction, a `bus_tap` (`type=bus_tap`) **must not** union its `bus` pin
and `tap` pin in `DisjointSet` — otherwise tapping `[7:4]` off `DATA[15:0]` would electrically
short all 16 bits together!

Instead, `resolve_bus_taps` in [`connectivity.rs`](../../crates/netlist/src/connect/connectivity.rs) runs a
bounded loop (`MAX_BUS_TAP_PASSES = 16`):
1. Look up the canonical label on the `bus` pin's root.
2. Compute `derive_bus_tap_label(bus_label, tap_lab)` (e.g. `CK , S1, ADD[3:0],ENAB` + `[3:0]` →
   `ADD[3:0]`, or `DIN[15..0]` + `0` → `DIN0`).
3. Attach that derived label to the `tap` pin and virtually union any disconnected wires sharing the
   same derived label.
4. Stop as soon as a pass produces no new tap labels (so chained bus taps converge cleanly without
   unbounded loops).
