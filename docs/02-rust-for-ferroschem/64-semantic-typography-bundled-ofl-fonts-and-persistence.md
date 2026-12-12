# 64. Semantic Typography, Bundled OFL Fonts, and Cross-Platform Persistence

## 1. The Problem: Why `egui` Defaults Break Hierarchy

Out of the box, `egui` 0.31 sets `Heading` to `18 px` and `Body` to `12.5 px`, while **boldness (`RichText::strong()`) only adjusts text color** unless a dedicated heavier font family is registered. Across a multi-window schematic IDE, mixing `.small()` on labels with `RichText::strong()` on headings inverted the hierarchy: form labels visually outweighed panel titles, monospace plots stayed hardcoded at `11 px`, and floating panels overlapped at larger UI scales.

## 2. Real Weight Contrast Under `egui` (`ui_bold` Family)

In [`crates/ui-egui/src/style/typography.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/style/typography.rs), we bundle three SIL OFL-1.1 typefaces directly via `include_bytes!` alongside `egui`'s built-in `Ubuntu-Light` (`ClassicEgui`) and `Hack`:

- `UiFontFamily`: `Inter` (default), `IbmPlexSans`, `JetBrainsMono`, `ClassicEgui`
- `CodeFontFamily`: `JetBrainsMono` (default), `Hack`
- **`FontFamily::Name("ui_bold")`:** Every UI typeface that ships a `-SemiBold.ttf` asset (`Inter-SemiBold.ttf`, `IBMPlexSans-SemiBold.ttf`, `JetBrainsMono-SemiBold.ttf`) binds `"ui_bold"` so `page_heading`, `panel_title`, and `section_heading` render true semibold strokes instead of color-only faux bold.

### Deferred Pass Measurement (`cumulative_pass_nr`)

Calling `ctx.fonts(...)` before `egui::Context::run()` (or on the very same frame that queued `ctx.set_fonts(...)`) either panics or measures glyphs against the previous font table. `TypographyConfig::apply(ctx)` solves this cleanly:
1. Track `applied_version` vs. `queued_pass`.
2. When font family or base sizes change, install updated `FontDefinitions` + `Style::text_styles` and record `queued_pass = ctx.cumulative_pass_nr()`.
3. Measure exact glyph metrics only after `ctx.cumulative_pass_nr() > queued_pass`.

## 3. Strict Semantic Scale & Adaptive `UiMetrics`

Every text element maps to a proportional scale derived from `TypographyConfig::ui_size` (`12.0–20.0 pt`, default `14.0 pt`) and `code_size` (`11.0–18.0 pt`, default `14.0 pt`):

| Role | Multiplier | Helper | Weight |
| :--- | :--- | :--- | :--- |
| Page Heading (`Home`, `Preferences`) | `1.60 × ui_size` | `page_heading()` | `ui_bold` |
| Panel / Modal Title (`Browser`, `Inspector`) | `1.20 × ui_size` | `panel_title()` / `panel_title_accent()` | `ui_bold` |
| Section Heading (`Layers`, `Shortcuts`) | `1.07 × ui_size` | `section_heading()` | `ui_bold` |
| Body / Buttons / Field Labels | `1.00 × ui_size` | Default `TextStyle::Body` | Regular |
| Code / Netlists / Console / Timestamps | `code_size` | `code_font_id()` | Monospace |
| Captions / Micro Monospace Badges | `max(0.85 × ui_size, 11.5)` | `muted_caption()` / `small_mono_font_id()` | Regular |

Because larger fonts expand chrome width and height, `UiMetrics::from_config` computes proportional layout budgets for `top_bar_height`, `ribbon_height`, `history_bar_height`, `home_sidebar_width`, `browser_width`, `inspector_width`, `icon_button_min`, and `pill_height`. Floating dialogs use opaque `UiTheme::modal_frame()` (`surface_modal` at full `0xff` alpha) so schematic text underneath never bleeds through.

## 4. Cross-Platform Persistence & Visual QA Loop

Typography preferences (`ui_font`, `code_font`, `ui_font_size`, `code_font_size`) persist identically on Desktop and Web:
- **Web (`apps/ferroschem-web`):** Added backwards-compatible `#[serde(default)]` fields to `PersistedPreferences` in `storage_schema.rs`, synced via `storage.rs` IndexedDB persistence, and exposed `set_typography` + snapshot fields on `window.ferroschem` (`bridge.rs`).
- **Desktop (`apps/ferroschem-desktop`):** Added `DesktopPreferences` (`prefs.json` under `XDG_CONFIG_HOME` / `~/.config/ferroschem/prefs.json` / `%APPDATA%`) in `prefs.rs` with bounded `64 KiB` reads and corrupt-JSON fallback.
- **Live Chrome DevTools QA:** Verified default (`14–15 pt Inter`) and large (`19 pt IBM Plex Sans`) presets plus `640×740` narrow viewports against release WASM, catching and fixing Sim Drawer margin clearance, responsive Web Bridge field widths, opaque modal surfaces, Symbol Inspector block key width, Find & Replace placeholder width, and font-scaled top app bar `right_reserve`.
