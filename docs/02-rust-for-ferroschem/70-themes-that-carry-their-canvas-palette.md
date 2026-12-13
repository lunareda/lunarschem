# Chapter 70: Themes That Carry Their Canvas Palette

Phase 7 of [the UI components plan](../../plan/ui-components-plan.md) gave FerroSchem a warm default
theme and made the canvas change with the app theme. This chapter shows how one small `Option` turns
two independent settings into "follow the theme, unless I pick something".

## 1. Mental model

There are two kinds of colour in the app:

- **UI tokens** (`style/theme.rs`, `UiTheme`): panels, cards, text, accents. One `UiThemeId` names a set.
- **Canvas palettes** (`crates/render/src/style/palette.rs`, `LayerPalette`): wires, symbols, pins, grid, and
  now also the selection colour and the eight net highlight colours.

The render crate (L1) must not know about egui themes (L4). So the link lives at L4, as a `const fn`:

```rust
impl UiThemeId {
    pub const fn canvas_palette(self) -> PalettePreset {
        match self {
            Self::FerroSchemDark => PalettePreset::FerroWarm,
            Self::FerroBlue => PalettePreset::DarkIc,
            // ...one arm per theme; the compiler rejects a missing one
        }
    }
}
```

Adding a theme without a palette is now a compile error, not a forgotten setting.

## 2. "Match app theme" is `None`

`FerroSchemUi` keeps two fields:

```rust
pub palette_preset: PalettePreset,              // what the canvas draws with
pub palette_override: Option<PalettePreset>,    // None = follow the theme
```

`palette_preset` is never set directly. Every setter changes the choice and then calls one function:

```rust
fn resolve_palette(&mut self) {
    self.palette_preset = self
        .palette_override
        .unwrap_or_else(|| self.theme_id.canvas_palette());
}
```

So `set_theme` repaints the canvas when the override is `None`, and leaves it alone when someone picked
a palette. The code that draws the canvas, the thumbnails and the scene cache keep reading
`palette_preset` as before; none of them had to change. This is a common Rust pattern: keep a derived
field, but only one function writes it.

The "Canvas follows app theme" checkbox in Preferences is the same state seen from the other side:
turning it off stores the palette on screen as `Some(...)`.

## 3. Moving stored settings forward

Old preference files hold `"theme": "ferro_dark"` and `"palette": "dark_ic"` for everyone who never
changed them, because the old code always wrote the current value. Reading them:

- `UiThemeId::from_slug("ferro_dark")` returns the new default.
- `load_palette_pref("dark_ic")`, an empty value or an unknown name means "match theme"; `paper` and
  `light_cad` stay overrides, because someone picked them.
- New files write `match_theme` or the picked palette (`palette_choice_slug()`).

Reading is kept separate from `set_palette_slug`, which the web bridge uses: a script that asks for
`dark_ic` means that palette, while a file that says `dark_ic` most likely means "whatever the default is".

## 4. Colours that belong to the palette

Selection and net highlight colours used to be constants in `canvas/overlay.rs`, picked for a cool blue
canvas. On a warm canvas a cyan selection disappears into aqua wires. They now sit in `LayerPalette`
(`selection`, `highlights: [Color; 8]`) and the frame passes them into `CanvasToolInput`, so each palette
picks ones that stand out on its own background.

## 5. A layout lesson from a dropdown

The first version of the palette dropdown in the Browser panel showed "Match app theme (FerroSchem Dark)".
The panel grew by a few points over two frames to fit the longer text, and the first automatic fit, which
waits at most three frames for the layout to settle, fitted the document into the old size. The fix was
a shorter label (the palette name moved to the hover text) and a dropdown no wider than the space it has.
Widgets in a side panel should never ask for more width than the panel offers.
