# 58. Spatial BVH Indexing, Viewport Culling, Zero-Clone Caching & Interactive LOD

> **Where this lives in the code:**
> - [`crates/render/src/drawing/scene.rs`](../../crates/render/src/drawing/scene.rs) — `draw_item_bounds` computing tight world-space boxes for every `DrawItem` variant
> - [`crates/render/src/drawing/spatial.rs`](../../crates/render/src/drawing/spatial.rs) — `Bvh2d<T>`, `IndexedEntity`, `WorldPinEntry`, and `IndexedScene`
> - [`crates/ui-egui/src/app/mod.rs`](../../crates/ui-egui/src/app/mod.rs) — `Arc<IndexedScene>` zero-clone cache (`current_indexed_scene`) + `last_canvas_stats`
> - [`crates/ui-egui/src/canvas/paint.rs`](../../crates/ui-egui/src/canvas/paint.rs) — `should_skip_lod` interactive zoom-out Level-of-Detail filtering
> - [`crates/ui-egui/src/canvas/snap.rs`](../../crates/ui-egui/src/canvas/snap.rs) — `hit_test_indexed` and `resolve_wire_snap_indexed`
> - [`crates/ui-egui/src/canvas/overlay.rs`](../../crates/ui-egui/src/canvas/overlay.rs) & [`crates/ui-egui/src/canvas/mod.rs`](../../crates/ui-egui/src/canvas/mod.rs) — culled painting, cached wire junctions, and `CanvasPerfStats`

---

## 1. Why Linear Rendering Breaks on Large Schematics

On a 50-component schematic, scanning every object every frame is invisible. On a **1,500+ instance** SoC or memory block schematic, four per-frame costs add up fast:

1. **Cloning the display list every frame:** `FerroSchemUi::current_scene()` previously returned `Scene2d` by value, cloning thousands of `DrawItem`s on every repaint.
2. **Painting off-screen primitives:** Iterating the full `scene.items` vector submits off-screen strokes and text to `egui::Painter` even when zoomed into one corner.
3. **$O(W^2)$ wire junction checks:** Testing every wire endpoint against every wire segment on every frame grows quadratically with wire count (`W`).
4. **Linear hover hit-testing and wire snapping:** Every pointer move scanned every instance, pin, and wire linearly.

---

## 2. Static Flat `Bvh2d<T>` (`crates/render/src/drawing/spatial.rs`)

Instead of pulling in an external spatial crate, FerroSchem builds a zero-dependency **flat axis-aligned Bounding Volume Hierarchy (`Bvh2d<T>`)** stored in two contiguous `Vec`s (`nodes` and `entries`) for cache locality and `wasm32` cleanliness:

- **Iterative construction (no recursion):** `Bvh2d::build` uses an explicit `BuildTask` stack capped at `MAX_BVH_DEPTH = 64` and `BVH_LEAF_SIZE = 8`.
- **In-place median partitioning:** Each interior split picks the axis with the wider centroid span and partitions the slice via `select_nth_unstable_by` with `f64::total_cmp`.
- **Degenerate-input guard:** If all centroids in a bucket coincide (`span_x <= 1e-9 && span_y <= 1e-9`), construction stops immediately and emits a leaf—preventing infinite splits or stack overflows on adversarial/overlapping geometry.
- **Iterative box queries:** `Bvh2d::query_box` traverses `nodes` with a stack, pruning whole subtrees via `BoundingBox::intersects` and returning exact leaf matches in $O(\log N + k)$.

---

## 3. `IndexedScene`: Order-Preserving Culling & $O(W \log W)$ Junctions

`IndexedScene::build(scene, doc, resolver)` runs **only when the document revision or view flags change**, and is cached inside `FerroSchemUi::scene_cache` behind an `Arc<IndexedScene>` (`SceneCacheKey = (u64, PalettePreset, bool, bool)`):

- **`item_bvh` (`Bvh2d<usize>`):** Indexes `scene.items` using `draw_item_bounds`. `query_visible_items` collects intersecting indices and calls `out.sort_unstable()` so items are **always painted in exact original `Scene2d` draw order** (preserving layer stacking!).
- **`wire_bvh` & `junction_bvh`:** `compute_wire_junctions` builds endpoint multiplicity counts once and checks interior T-junctions by querying `wire_bvh` in a tiny `1e-3` box around each endpoint—turning $O(W^2)$ into $O(W \log W)$ at cache-build time and $O(\log W + k)$ per frame.
- **`entity_bvh` & `pin_bvh`:** Indexes every instance, wire, graphic, and transformed symbol pin (`WorldPinEntry`) so `hit_test_indexed` and `resolve_wire_snap_indexed` match linear `hit_test_document` and `resolve_wire_snap` (including exact tie-breaking!) in $O(\log N)$ time.

---

## 4. Interactive Zoom-Out LOD vs. Offscreen Exports

When zoomed way out on a large sheet, tiny labels (`< 3.5 px`) and 1-pixel symbol pins clutter the screen and burn tessellation time. `canvas::paint::should_skip_lod` skips:
- `DrawItem::Text` when `font_size * zoom < 3.5`
- `DrawItem::PinMarker` when `max(width, height) * zoom < 1.5`
- Non-wire `Line` / `Rect` / `Arc` / `Polygon` details when `max(width, height) * zoom < 1.0`

**Wires (`LayerRole::Wire`) and `InstancePlaceholder`s are never skipped**, so connectivity buses and sheet structure remain legible at any zoom. Meanwhile, `L1 render` SVG and PNG exports (`render_svg` / `render_png`) consume `Scene2d` directly without interactive LOD so exported schematics always retain full vector detail.
