# 10. Scene Display Lists (`Scene2d`) and Dual SVG/PNG Offscreen Rendering

In **M2 — Teaching Phase 2**, we built FerroSchem's decoupled rendering pipeline in [`crates/render`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/lib.rs) and connected it to `Session::execute` (`doc.load`, `view.render`) in [`crates/engine`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/lib.rs) and `ferroschem-cli render` in [`apps/ferroschem-cli`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/src/main.rs).

---

## 1. Decoupling Canvas Palettes (`LayerPalette`) From UI Themes

In [ADR 0004](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/plan/adr/0004-render-layer-visual-verification-and-ui-design.md), the circuit canvas palette is intentionally separate from the outer UI chrome theme: you may want a dark *Ferro Dark* IDE shell with a *Light CAD* or *Paper* schematic sheet, or vice versa.

[`LayerPalette`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/palette.rs#L84-L100) maps each semantic [`LayerRole`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/core/src/graphics.rs#L14-L33) (`Wire`, `SymbolBody`, `Pin`, `Text`, `PinAnnotation`, `NetAnnotation`, `SimAnnotation`, and `Custom(u32)`) to a [`Color`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/palette.rs#L12-L18) and stroke width across three presets:
- **`DarkIc` (`dark_ic`):** High-contrast dark schematic canvas (`#12161c`).
- **`LightCad` (`light_cad`):** Crisp bright engineering canvas (`#f8fafc`).
- **`Paper` (`paper`):** Print/publication high-contrast white sheet (`#ffffff`).

---

## 2. The UI-Agnostic Display List (`Scene2d` and `DrawItem`)

Instead of letting SVG, PNG (`tiny-skia`), and the future `ui-egui` canvas each walk `Document` trees and reimplement `dash=`, `fill=`, `hide=instance`, and rotation logic separately, [`Scene2d`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/scene.rs#L99-L104) lowers a `Document` + `LayerPalette` + `SceneOptions` once into a flat `Vec<DrawItem>`:

- [`DrawItem`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/scene.rs#L21-L74) variants (`Line`, `Rect`, `Arc`, `Polygon`, `Text`, `PinMarker`, `InstancePlaceholder`) carry already-resolved world coordinates, colors, stroke widths, dash lengths, and fill colors.
- [`Scene2d::from_symbol`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/scene.rs#L109-L134) and [`Scene2d::from_schematic`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/scene.rs#L138-L194) also fold visible text extents (`items_bounds`) into `scene.bounds` so automatic Fit-to-View frames both circuit geometry and labels without clipping.

---

## 3. Dual Backends: Exact SVG Vectors + Pure-Rust `tiny-skia` PNG

Both backends share [`validate_and_resolve_camera`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/options.rs#L48-L84) and [`adaptive_grid_step`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/options.rs#L88-L108) (bounded to 32 doublings and `MAX_GRID_LINES_PER_AXIS = 400`), ensuring SVG and PNG frame designs identically:

1. **SVG ([`crates/render/src/svg.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/svg.rs)):** Streams SVG 1.1 markup into a `String` via `std::fmt::Write` (zero intermediate allocations) with XML escaping and screen-space arc flags (`sweep_flag` inverted in `+y`-down coordinates).
2. **PNG ([`crates/render/src/raster.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/raster.rs)):** Rasterizes anti-aliased paths onto a `tiny_skia::Pixmap`, tessellating arcs and rendering text using our built-in, zero-dependency `4 × 6` vector [`stroke_font`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/render/src/stroke_font.rs) so offscreen PNGs never depend on OS-installed system fonts and compile cleanly to `wasm32`.

---

## 4. Keeping `Session::execute("view.render", ...)` Filesystem-Free

Because `crates/engine` (`L2`) must remain `wasm32`-clean and never touch disk or open OS dialogs:
- `Session::execute("doc.load", {"text": ...})` parses schematic/symbol text in memory.
- `Session::execute("view.render", ...)` returns pure JSON (`{"format": "svg", "svg": ...}` or `{"format": "png", "png_base64": ...}` encoded by [`crates/engine/src/base64.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/base64.rs)).
- [`apps/ferroschem-cli`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/src/main.rs) is a thin file-I/O adapter that reads `<input>`, calls `doc.load` + `view.render`, and writes the `.svg` or decoded `.png` bytes to `-o <output>`.
