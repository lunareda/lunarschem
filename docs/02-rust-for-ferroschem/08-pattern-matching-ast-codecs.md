# 8. Pattern Matching AST Codecs and Cross-Format Equivalence (`native::parser` & `native::writer`)

In **M1 — Teaching Phase 4B**, we split our `.fsym` / `.fsch` codec cleanly into [`crates/format/src/native/parser.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/parser.rs) and [`crates/format/src/native/writer.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/writer.rs) (mirroring `xschem::parser` and `xschem::writer`), and wired automatic format detection in [`crates/format/src/lib.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/lib.rs#L60-L104).

This completes Milestone **M1** with two independent codecs (`format::xschem` and `format::native`) speaking to the exact same canonical model.

---

## 1. Slice Pattern Matching to Decode AST Nodes Without Panics

Once text is parsed into `&[SExp]` slices, decoding each clause becomes declarative pattern matching instead of brittle index checks like `if tail.len() != 2 { ... } let k = &tail[0];`.

Look at [`parse_point_pair`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/parser.rs#L550-L557) and [`parse_layer`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/parser.rs#L568-L589):

```rust
fn parse_point_pair(tail: &[SExp], tag: &str) -> Result<Point, FormatError> {
    match tail {
        [x, y] => Ok(Point::new(parse_f64(x, tag)?, parse_f64(y, tag)?)),
        _ => Err(FormatError::Syntax(format!(
            "expected two numbers in ({tag} x y)"
        ))),
    }
}
```

And for nested custom layers `(layer (custom 8))` or `(layer custom 8)`:

```rust
fn parse_layer(tail: &[SExp]) -> Result<LayerRole, FormatError> {
    match tail {
        [SExp::Atom(name)] => match name.as_str() { ... }
        [SExp::Atom(tag), num] if tag == "custom" => {
            Ok(LayerRole::Custom(parse_u32(num, "custom layer")?))
        }
        [nested] => match nested.head_and_tail() {
            Some(("custom", [num])) => Ok(LayerRole::Custom(parse_u32(num, "custom layer")?)),
            _ => Err(FormatError::Syntax("invalid (layer ...) form".into())),
        },
        _ => Err(FormatError::Syntax("invalid (layer ...) form".into())),
    }
}
```

Notice what happens here:
- Every match arm checks the **exact slice arity** (`[x, y]`, `[nested]`, `[SExp::Atom(tag), num]`) and binds references directly in one step.
- Guard clauses (`if tag == "custom"`) let us match nested values inline while falling through cleanly on mismatch.
- Missing required clauses (`pos.ok_or_else(...)` in [`parse_pin`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/parser.rs#L168-L206)) return `FormatError::Syntax` rather than panicking.

---

## 2. Sharing Writers Across Top-Level and Embedded Symbols

Because an xschem schematic `Instance` can carry an inline `embedded_symbol: Option<Symbol>`, our native writer emits two formatting modes from one shared helper [`write_symbol_form`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/writer.rs#L79-L102):

- `multiline = true` for top-level `.fsym` files (one 2-space indented element per line for clean `git diff`s).
- `multiline = false` inside `(instance ... (embedded_sym (ferroschem_sym ...)))` so each placed component stays on a single line.

By parameterizing [`push_sep`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/writer.rs#L71-L77) and [`emit_graphic_child`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/writer.rs#L241-L251) on `multiline: bool`, there is zero duplicated serialization code between `.fsym` files and embedded symbols.

---

## 3. The Cross-Codec Round-Trip Law (`xschem -> core -> native -> core -> xschem`)

A single format round-trip (`write(parse(x))`) only proves *one* codec agrees with itself. Checking **cross-codec equivalence** across two totally different file syntaxes proves that `crates/core` is truly canonical and lossless:

```mermaid
flowchart LR
    X["Xschem .sch / .sym"] -->|"xschem::parse_document"| C1["core::Document #1"]
    C1 -->|"native::write_document"| N["Native .fsch / .fsym"]
    N -->|"native::parse_document"| C2["core::Document #2"]
    C2 -->|"assert_eq!(doc_xschem, doc_native)"| Check["Identical Domain Model"]
    C2 -->|"xschem::write_document"| X2["Re-exported Xschem (byte-identical)"]
```

In [`cross_codec_round_trips_local_xschem_library_files_if_present`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/writer.rs#L499-L535), we run this entire cycle against real `xschem_library` designs (`devices/res.sym`, `devices/capa.sym`, `devices/npn.sym`, `devices/vsource.sym`, `examples/Q1.sch`), proving that **every pin, wire, instance, embedded symbol, property order, netlist block, and graphic shape survives conversion between xschem and native S-expressions identically**.
