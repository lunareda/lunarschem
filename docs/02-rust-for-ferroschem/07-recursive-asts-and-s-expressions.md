# 7. Recursive ASTs, Slice Patterns, and S-Expressions in `s_exp.rs`

In **M1 — Teaching Phase 4A**, we built FerroSchem's zero-dependency S-expression syntax tree, parser, and formatter in [`crates/format/src/native/s_exp.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs).

Let's look closely at three Rust ideas that make recursive ASTs clean, fast, and panic-free.

---

## 1. Why a Recursive `enum SExp` Has Known Size at Compile Time

An S-expression is naturally recursive: a list can contain atoms or *more lists* (`(pin "P" (at 0 -30))`). In Rust, every type must have a known fixed size on the stack (`Sized`), so a naive recursive struct or enum normally fails to compile ("recursive type has infinite size").

Look at [`SExp`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs#L21-L28):

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SExp {
    Atom(String),
    List(Vec<SExp>),
}
```

Why does this compile without wrapping anything in `Box<SExp>`?
- `Vec<SExp>` has a fixed **24-byte** stack layout on 64-bit targets: `(pointer, capacity, length)`.
- All child `SExp` nodes live in a heap allocation pointed to by that pointer, breaking the size recursion cleanly!
- As an extra win, `SExp::List(Vec<SExp>)` keeps sibling nodes contiguous in memory instead of scattered across individual `Box` allocations.

---

## 2. Slice Pattern Matching with Rest Patterns (`tail @ ..`)

In FerroSchem's native `.fsym`/`.fsch` files, almost every list starts with a tag atom followed by zero or more arguments: `(pin "P" (dir inout) (at 0 -30))`.

Look at [`SExp::head_and_tail`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs#L65-L74):

```rust
pub fn head_and_tail(&self) -> Option<(&str, &[Self])> {
    let Self::List(items) = self else {
        return None;
    };
    let [Self::Atom(head), tail @ ..] = items.as_slice() else {
        return None;
    };
    Some((head.as_str(), tail))
}
```

Here:
- **`items.as_slice()`** views the `Vec<SExp>` as `&[SExp]`.
- **`[Self::Atom(head), tail @ ..]`** is a **slice pattern**:
  - Matches only when the slice has **at least 1 element** *and* that first element is `SExp::Atom(...)` (preventing index-out-of-bounds bugs like `items[0]` or `&items[1..]`).
  - Binds `head: &String` to the first item's string and `tail: &[SExp]` to a zero-copy slice of all remaining elements.
- Combined with `let ... else { return None; }`, invalid shapes (atoms, empty lists `()`, or lists starting with `((...))`) exit early without nested `if`/`match` blocks.

---

## 3. Canonical Quoting (`is_bare_atom`) and `Display` Round-Trips

Should every atom be written in `"quotes"`, or kept bare? Both parse identically into `SExp::Atom(String)`, so [`is_bare_atom`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs#L94-L100) draws one exact boundary:

- **Bare** ([`write_atom`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs#L108-L110)): non-empty tokens with no whitespace, control characters, or delimiter chars `( ) " \ ;` (examples: `pin`, `symbol_body`, `-30`, `1.25`).
- **Quoted** ([`write_quoted`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs#L103-L105)): empty strings `""` and strings with spaces, newlines, quotes, backslashes, parentheses, or semicolons (`\"`, `\\`, `\n`, `\r`, `\t`).

Finally, implementing [`std::fmt::Display`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/format/src/native/s_exp.rs#L87-L91) using a shared `impl std::fmt::Write` helper lets callers use `.to_string()`, `format!("{s_exp}")`, or `write_s_exp(&mut buf, &s_exp)` through the exact same zero-duplication code path—so the round-trip law `parse_s_exp(&s_exp.to_string())? == s_exp` holds even for strings containing quotes, newlines, and semicolons.
