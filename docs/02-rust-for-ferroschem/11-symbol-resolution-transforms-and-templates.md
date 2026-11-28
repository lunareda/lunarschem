# 11. Symbol Resolution, `D4` Matrix Stacks, `@prop` Templates & Multi-Sheet Hierarchy

In **M2 — Teaching Phase 3**, FerroSchem went from rendering standalone symbols to rendering complete multi-sheet xschem schematics (such as `examples/Q1.sch` and `examples/MSA-2643.sch`) using three new modules in [`crates/render`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/lib.rs):

1. [`transform.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/transform.rs) — Dihedral `D4` orient/mirror composition and bounded [`TransformStack`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/transform.rs#L103-L144).
2. [`template.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/template.rs) — `@prop` attribute template parser and text expander.
3. [`resolver.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/resolver.rs) — Trait-decoupled [`SymbolResolver`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/resolver.rs#L10-L19), [`MemoryLibrary`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/resolver.rs#L33-L78), and multi-sheet subcircuit lookup.

---

## 1. Exact `D4` Composition (`Transform2d::compose`) and Bounded Stacks

When a symbol or sub-block is placed inside a parent frame that is itself rotated or flipped, rotations do **not** simply add when the parent is flipped—horizontal reflection reverses the direction of rotation (`F · R(k) = R(4 - k) · F` in the dihedral group $D_4$).

In [`Transform2d::compose`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/transform.rs#L48-L65):

```rust
let origin = self.apply_point(child.origin);
let child_turns = child.rot.quarter_turns();
let mapped_child = if self.flip { (4 - child_turns) & 3 } else { child_turns };
let rot = match Rotation::from_quarter_turns((mapped_child + self.rot.quarter_turns()) & 3) {
    Some(r) => r,
    None => Rotation::Deg0,
};
let flip = self.flip ^ child.flip;
```

Notice we also enforce [`MAX_TRANSFORM_DEPTH = 32`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/transform.rs#L12) inside [`TransformStack`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/transform.rs#L103-L144) so cyclic or deeply nested symbols can never overflow the call stack.

---

## 2. Keeping Text Readable Under Rotation & Flip

Even when a resistor or wire label is rotated `180°` or mirrored (`flip = true`), schematic text must remain readable left-to-right (horizontal) or bottom-to-top (vertical), never upside-down!

In [`readable_text_layout`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/stroke_font.rs#L611-L632), both `svg.rs` and `raster.rs` normalize the drawing rotation to `Deg0` (for `Deg0`/`Deg180`) or `Deg270` (for `Deg90`/`Deg270`) and compute the exact local `(shift_x, shift_y)` anchor offset matching xschem's `draw.c`.

---

## 3. Decoupling `L1 render` From Filesystem I/O via `&dyn SymbolResolver`

Because `L1 ferroschem-render` compiles to `wasm32-unknown-unknown` with zero filesystem access, `Scene2d::from_schematic_with_resolver` takes a trait object `&dyn SymbolResolver` ([`resolver.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/resolver.rs#L10-L19)) rather than reading paths from disk:
- Native CLI (`apps/ferroschem-cli`) or future desktop/web hosts load files and populate [`MemoryLibrary`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/resolver.rs#L33-L78) via engine commands (`lib.register_symbol`, `lib.register_schematic`).
- `MemoryLibrary` resolves exact paths, `.sym` ↔ `.fsym` / `.sch` ↔ `.fsch` extension swaps, and basename suffixes (e.g., `"res.sym"` matching `"devices/res.sym"`).
- [`resolve_subcircuit_sheet`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/resolver.rs#L99-L137) powers `hier.descend` and `hier.ascend` in [`crates/engine/src/lib.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/lib.rs), enabling full multi-sheet inspection from both `Session::execute` and `ferroschem-cli render --descend <inst>`.

---

## 4. `@prop` Template Substitution Precedence

When rendering an instance's text (like `@name`, `@value`, `m=@m`, `@#0:pinnumber`, `@symname`, `@path`, `@schname_ext`), [`expand_template`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/template.rs#L105-L169) resolves tokens in strict precedence order:
1. Predefined tokens (`@symname`, `@schname_ext`, `@path`, `@#<idx>:<attr>` with `pinnumber(<pin_name>)` instance overrides).
2. Placed `instance.props`.
3. Defaults parsed from `symbol.props["template"]` via [`parse_template_props`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/template.rs#L10-L50).
4. Symbol-level `symbol.props` (or `""` if unresolved).
