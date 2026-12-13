# Chapter 37 — Component Picker Vector Preview & Web PDK Bundles

In Phase 3A we built the layered engine catalog (`builtin_fundamentals()`, `SessionResolver`, `NativeLibraryProvider`, and `lib.*` commands). In **Phase 3B**, both desktop and browser users get the visual workflow around it:

1. A searchable **Component Picker modal** (`[A]` or **Edit → Components [A]**) in `crates/ui-egui/src/library/component_picker.rs` with live `L1 render` vector previews and editable pre-placement template parameter overrides.
2. Host-agnostic **folder / PDK library import** via `PlatformRequest::ImportLibraryFolder`: native folder pickers (`rfd::pick_folder` + `NativeLibraryProvider::discover`) on desktop, and progressive directory picking (`showDirectoryPicker` with `<input webkitdirectory>` fallback) + `IndexedDB` persistence (`libraries_v1`) in `apps/ferroschem-web`.

---

## 1. EDA Concept — Browse Before Placing & Preserve Auto-Designators

Real schematic capture tools separate **exploring a component** from **committing to placement**:

- **Live Symbol & Pin Inspection:** Seeing how pins are numbered and oriented (`1 (in)`, `2 (out)`) plus reading the `SPICE` template format (`@name @@+ @@- V(@+ ,@-) * @GAIN`) tells the designer what a part actually models before dropping it on the sheet.
- **Pre-placement Parameter Overrides (`R?` vs. `4.7k`):** Built-in symbols carry templates like `name=R? value=1k`. When a user wants to place three `4.7k` pull-up resistors in a row, editing `value` once in the Component Picker arms `ActiveTool::Place` with `prop_overrides = { "value": "4.7k" }` while **omitting** unchanged/empty `"name"` keys so `sch.instance.place` still auto-numbers `R2`, `R3`, `R4` (`build_placement_overrides` in `crates/ui-egui/src/library/component_picker.rs`).
- **Two Orthogonal Shortcuts (`[A]` vs. `[I]`):** `[I]` continues to enter `ActiveTool::Place` immediately for quick drop-repeat flows (keeping all existing quick-bar muscles intact), while `[A]` (or **Components [A]**) opens the searchable Component Picker modal. `Esc` closes the modal first before touching active canvas tools.

---

## 2. Live `L1 render` Vector Preview Inside a Clipped `egui` Box

Because FerroSchem's `L1 crates/render` (`Scene2d`, `Camera2d`, `ViewportRect`) is pure data + math with no UI crate dependency, `L4 ui-egui` reuses the exact same symbol-rendering pipeline for the picker's `128 px`-tall vector preview card:

```rust
let doc = Document::Symbol(sym.clone());
let scene = Scene2d::from_document_with_resolver(
    &doc,
    &palette,
    &SceneOptions { show_hidden_text: false, show_pins: true },
    &EmptyResolver,
    None,
    "",
);
if let Some(bounds) = scene.bounds
    && let Some(vp) = ViewportRect::new(/* preview_rect coords */)
{
    let mut cam = Camera2d::default();
    cam.fit_to_bounds(&bounds, vp, 16.0);
    let clipped = ui.painter_at(preview_rect);
    for item in &scene.items {
        paint_item(&clipped, item, &cam);
    }
}
```

Key Rust/egui details here:

- **Revision-Keyed Caching (`cached_catalog_key`, `cached_inspect_key`):** Immediate-mode `egui` redraws every frame. Re-running `lib.list`, `lib.search`, and `lib.inspect` 60 times a second would waste JSON serialization, so `ComponentPickerState` caches results keyed by `(session.revision(), query, filter)` and `(session.revision(), selected_id)`. Whenever `set_library_provider` attaches a newly imported library, `invalidate_cache()` clears both keys so the new parts appear immediately.
- **Deterministic Column Sizing (`allocate_ui_with_layout` + `.auto_shrink([false, false])`):** Inside multi-column modals, plain `ui.vertical` + `ScrollArea::vertical()` can measure differently between frame 1 and frame 2 as widgets expand. Pinning each column with `ui.horizontal_top` + `allocate_ui_with_layout(Vec2::new(col_w, body_h), Layout::top_down(Align::LEFT), ...)` and `.auto_shrink([false, false])` keeps every hit-test `Rect` stable from frame 1 onward.

---

## 3. Host-Agnostic Library Import (`PlatformRequest::ImportLibraryFolder`)

Per ADR 0006/0008, `L4 crates/ui-egui` never calls OS dialogs or browser DOM APIs directly. Clicking **Import Library...** in the Component Picker simply pushes `PlatformRequest::ImportLibraryFolder`:

| Platform | Handler | Backing Store | Reload Persistence |
| :--- | :--- | :--- | :--- |
| **Desktop** (`apps/ferroschem-desktop/src/platform_io.rs`) | `FileDialogProvider::pick_library_folder()` (`rfd::FileDialog::new().pick_folder()`) | Appends path to `lib_dirs`, calls `NativeLibraryProvider::discover(lib_dirs)` | CLI `--lib` / `$PDK_ROOT` / `$XSCHEM_LIBRARY_PATH` + interactive session folders |
| **Web** (`apps/ferroschem-web/src/files/{file_io_wasm,library_web}.rs`) | `ferroschem_fs_import_folder()` (`window.showDirectoryPicker` → recursive walk, fallback `<input type="file" webkitdirectory multiple>`) | `WebLibraryHost` + `WebLibraryProvider` implementing `engine::LibraryProvider` | Serialized as `PersistedLibraries` under `IndexedDB` key `libraries_v1`; picker favorites persisted in `PersistedPreferences.favorite_components` |

### Caps & Guardrails for Browser Folder Uploads
A whole open-source PDK tree on disk can contain thousands of GDS/lef/doc files irrelevant to schematic capture. Both JS (`file_io_wasm.rs`) and Rust (`library_web.rs`) filter and bound imports before touching state:
- Allowed extensions: `.fsym`, `.sym`, `.sch`, and SPICE model includes (`.spice`, `.cir`, `.sp`, `.lib`, `.mod`, `.inc`, `.mdl`, `.subckt`).
- Bounded ingestion caps: `MAX_WEB_LIBRARIES = 8` bundles, `MAX_WEB_LIB_SYMBOLS = 1_024` symbols, `MAX_WEB_LIB_MODELS = 256` models per bundle, `MAX_WEB_LIB_FILE_BYTES = 2 MiB` per file.
- Bootstrap ordering (`apps/ferroschem-web/src/persist/storage.rs`): `apply_bootstrap` captures `untouched_default` *before* calling `prefs.apply_to_ui(ui)` and `library_host.restore_bundles(ui, ...)` so attaching the restored `WebLibraryProvider` (which updates session state) is never mistaken for a mid-flight user edit blocking workspace tab restoration.

---

## 4. Recap & Key Takeaways
- **`[A]` opens the searchable Component Picker; `[I]` stays direct placement.** Both funnel through `sch.instance.place`, `lib.list`, `lib.search`, and `lib.inspect`.
- **Reusing `L1 render` inside `ui.painter_at(preview_rect)`** gives crisp theme-matched vector previews with zero duplicate symbol-drawing code.
- **`WebLibraryProvider` + `IndexedDB` `libraries_v1`** brings offline PDK browsing and placement to `wasm32` browsers under strict file/size caps.
