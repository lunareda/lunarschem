# 6. In-Memory Formatting (`std::fmt::Write`) and Round-Trip Laws in `writer.rs`

In **M1 — Teaching Phase 3B**, we built the xschem `.sym` and `.sch` record writer in [`crates/format/src/xschem/writer.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/xschem/writer.rs) and verified it against real `xschem_library` designs.

Let's unpack the four patterns used in [`writer.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/xschem/writer.rs).

---

## 1. Zero-Temp-String Formatting with `std::fmt::Write`

If you build a large ASCII schematic by concatenating `format!(...)` strings:
```rust
out.push_str(&format!("L 4 {} {} {} {} {{}}\n", x1, y1, x2, y2));
```
every single line allocates a temporary heap `String`, copies text into it, appends it to `out`, and drops the temporary buffer.

Instead, [`writer.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/xschem/writer.rs#L9) imports the `std::fmt::Write` trait, which `String` implements directly:

```rust
use std::fmt::Write;

let _ = writeln!(
    out,
    "L {} {} {} {} {} {}",
    layer_to_xschem(line.layer),
    norm(line.a.x),
    norm(line.a.y),
    norm(line.b.x),
    norm(line.b.y),
    write_braced_string(&format_properties(&line.props))
);
```
- `writeln!(out, ...)` writes formatted bytes **directly into `out`'s existing heap buffer** with zero intermediate string allocations.
- Because `out` is just a `&mut String` (no filesystem or stdio dependency), this works identically in `wasm32-unknown-unknown` in the browser!

---

## 2. Why `let _ = writeln!(out, ...);` Is Safe on a `String`

In Rust, the `write!` and `writeln!` macros return `std::fmt::Result` (`Result<(), std::fmt::Error>`) because `std::fmt::Write` is a general trait shared with fixed-size buffers or I/O adapters that *can* fail.

However, formatting primitive numbers and `&str` slices into an in-memory growable `String` is **infallible**—`String`'s `fmt::Write` implementation only ever returns `Ok(())`.
- Because FerroSchem forbids `.unwrap()` and `.expect()` in production crates (`#![deny(clippy::unwrap_used)]`), calling `writeln!(out, ...).unwrap()` would fail compilation.
- Binding `let _ = writeln!(out, ...);` explicitly acknowledges the `#[must_use]` return value without risking a panic or adding dead error branches.

---

## 3. Reconstructing Xschem Quirks at the Codec Boundary

Notice how `crates/core` stays 100% format-agnostic while [`writer.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/xschem/writer.rs) reconstructs xschem's file conventions cleanly:

1. **First-Class `Pin` $\rightarrow$ `B 5` Box ([`write_pin`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/xschem/writer.rs#L58-L78)):**
   - Calls `let (min_pt, max_pt) = pin.bounds();` to compute the `-2.5 -32.5 2.5 -27.5` corners from `pin.pos` and `pin.size`.
   - Re-attaches `name` and `dir` at the front of a temporary [`Properties`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/core/src/props.rs#L20) map followed by `pin.props`, emitting `B 5 ...`.
2. **Semantic `Text::layer` $\rightarrow$ `{layer=N}` ([`write_graphics`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/xschem/writer.rs#L142-L163)):**
   - If `text.layer` is [`LayerRole::Text`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/core/src/graphics.rs#L18) (xschem's default layer `3`), no `layer=` attribute is needed.
   - Otherwise, `layer_to_xschem(text.layer)` emits `layer=13`, `layer=15`, `layer=17`, etc., at the front of the text's `{...}` block.

---

## 4. The Canonical Round-Trip Law (`parse -> write -> parse`)

In [`round_trips_local_xschem_library_files_if_present`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/xschem/writer.rs#L313-L342), we test every file against **two** invariants:

1. **Structural Round-Trip (`doc1 == doc2`):**
   ```rust
   let doc1 = parse_document(&raw)?;
   let written1 = write_document(&doc1);
   let doc2 = parse_document(&written1)?;
   assert_eq!(doc1, doc2);
   ```
   Nothing in the electrical or graphical domain model (`pins`, `wires`, `instances`, `props`, `netlist_blocks`, `graphics`, `comment`) is lost or mutated by serialization.
2. **Formatting Idempotence (`written1 == written2`):**
   ```rust
   let written2 = write_document(&doc2);
   assert_eq!(written1, written2);
   ```
   Saving a document a second time produces the exact same bytes, guaranteeing clean `git diff`s once a file is saved by FerroSchem.
