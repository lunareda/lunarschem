# 9. Traits (`HasBounds`), `Option<BoundingBox>`, and 2D Camera Math

In **M2 — Teaching Phase 1**, we created the new `L1` crate [`crates/render`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/Cargo.toml) (`ferroschem-render`), wired it into `cargo xtask layers`, and implemented two foundational pieces of 2D geometry:

1. [`BoundingBox`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/bbox.rs#L25-L29) and the [`HasBounds`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/bbox.rs#L191-L195) trait over `ferroschem-core` primitives.
2. [`Camera2d`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/camera.rs#L118-L126) and [`ViewportRect`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/camera.rs#L50-L111) for coordinate transforms, panning, cursor-anchored zooming, and fit-to-view framing.

---

## 1. Custom Traits (`HasBounds`) and Polymorphic Helpers

In Rust, a **`trait`** defines a shared capability across unrelated types (similar to an interface in Go, TypeScript, or Java, except you can implement your own traits for types defined in another crate like `ferroschem_core`).

Look at [`crates/render/src/bbox.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/bbox.rs#L191-L195):

```rust
pub trait HasBounds {
    #[must_use]
    fn bounds(&self) -> Option<BoundingBox>;
}
```

Because `HasBounds` lives in `ferroschem-render` (Rust's orphan rule allows implementing a *local* trait for *foreign* `ferroschem_core` types), we implement it cleanly for `Point`, `Line`, `Rect`, `Arc`, `Polygon`, `Text`, `Pin`, `Wire`, `Graphics`, `Symbol`, `Instance`, `Schematic`, and `Document`.

That immediately lets us write one generic slice-folding helper instead of duplicating loops for every vector field:

```rust
fn union_slice<T: HasBounds>(items: &[T]) -> Option<BoundingBox> {
    items
        .iter()
        .fold(None, |acc, item| BoundingBox::union_opt(acc, item.bounds()))
}
```

Notice the trait bound `T: HasBounds`: `union_slice` works identically on `&[Wire]`, `&[Pin]`, `&[Line]`, `&[Arc]`, `&[Polygon]`, and `&[Instance]`.

---

## 2. Why `Option<BoundingBox>` Instead of `(0, 0, 0, 0)`?

A common bug in CAD tools is using `(0, 0, 0, 0)` as the bounding box of an empty schematic or empty polygon. If a circuit sits at `x = [1000, 1200]`, taking the union with `(0, 0, 0, 0)` silently drags the box all the way back to `(0, 0)` and breaks Fit-to-View!

Instead, `BoundingBox` is **guaranteed non-empty and finite**, and every bounds query returns `Option<BoundingBox>`:
- Empty primitives (`Schematic::default()`, empty `Polygon`) or non-finite inputs (`NaN`, `±inf`) return `None`.
- `BoundingBox::union_opt(a, b)` treats `None` as the mathematical identity element (`union_opt(Some(x), None) == Some(x)`).

---

## 3. Swept Circular Arcs & Xschem Symbol Transforms

Two EDA geometry subtleties live in [`crates/render/src/bbox.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/bbox.rs):

1. **Exact Circular Arc Bounds ([`HasBounds for Arc`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/bbox.rs#L215-L273)):**
   An arc from `45°` to `135°` reaches higher (`cy - r` in `+y`-down coordinates) than either of its endpoints! Following xschem's `arc_bbox`, we seed the box from the start/end points and then check the 8 fixed cardinal directions `[0°, 90°, 180°, 270°, 360°, 450°, 540°, 630°]` inside `[start_norm, start_norm + sweep_deg]` in $O(1)$ time with zero unbounded loops.
2. **Quarter-Turn Rotation & Flip ([`transform_symbol_point`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/bbox.rs#L173-L187)):**
   In xschem, placing an `Instance` flips horizontally in local symbol space first (`x -> -x`), then applies a clockwise quarter-turn rotation (`0`, `90`, `180`, `270` in `+y`-down coordinates), and finally translates by `instance.pos`. And just like xschem's `calc_symbol_bbox`, [`symbol_body_bounds`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/bbox.rs#L320-L331) computes structural bounds from pins and body shapes while ignoring unexpanded `@prop` template text placeholders unless a symbol has only text.

---

## 4. `Camera2d` Affine Math, Cursor-Anchored Zoom & Unoccluded Fit

In [`crates/render/src/camera.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/camera.rs#L184-L293), [`Camera2d`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/camera.rs#L118-L126) stores three fields:
- `offset: Point` — screen pixel coordinates where world `(0, 0)` lands.
- `zoom: f64` — screen pixels per world unit, clamped to `[MIN_ZOOM, MAX_ZOOM]` (`0.005..=10_000.0`).
- `y_axis: YAxisDirection` — `Down` (`+1.0`, matching xschem, SVG, and egui) or `Up` (`-1.0`, Cartesian Y-up).

### Forward & Inverse Transforms
```rust
screen.x = offset.x + world.x * zoom
screen.y = offset.y + world.y * y_axis.sign() * zoom

world.x  = (screen.x - offset.x) / zoom
world.y  = (screen.y - offset.y) / (y_axis.sign() * zoom)
```

### Cursor-Anchored Zoom Invariant
When the user scrolls the mouse wheel at `anchor_screen`, the schematic point under the cursor must stay glued to the same pixel (`world_to_screen(world_anchor) == anchor_screen`):
1. Compute `world_anchor = self.screen_to_world(anchor_screen)` *before* changing zoom.
2. Update `self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM)`.
3. Solve the forward transform backwards for `offset`:
   ```rust
   self.offset.x = anchor_screen.x - world_anchor.x * new_zoom;
   self.offset.y = anchor_screen.y - world_anchor.y * self.y_axis.sign() * new_zoom;
   ```

### Fitting Inside an Unoccluded `ViewportRect`
Because FerroSchem's floating `Browser`, `Inspector`, ribbon, and bottom bar float over a full-bleed canvas (ADR 0004), `fit_to_bounds(&bounds, viewport, padding_px)` accepts any [`ViewportRect`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/camera.rs#L50-L111) `(x, y, width, height)` — not just `(0, 0, w, h)` — ensuring the `F` (Fit) shortcut frames circuits neatly inside the **unoccluded** central workspace.
