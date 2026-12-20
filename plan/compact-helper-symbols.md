# Compact helper symbols (issue #15)

Design: [ADR 0033](./adr/0033-display-view-of-helper-symbols.md).

## Steps
1. **core**: move the text metrics (`text_font_size`, `measure_text_width`,
   `measure_text_height`) into `core::text_metrics` (render calls them, one source of truth);
   add `core::symbol_view::compact_view`; `MemoryLibrary` stores badges on insert and drops them
   on remove; `SymbolResolver::resolve_display_symbol`; `DisplayResolver`.
2. **engine**: `SessionResolver` answers `resolve_display_symbol` from the same layer as
   `resolve_symbol`; `Session` keeps `compact_helpers` and gives `display_resolver()`;
   `view.compact_helpers` command (schema, `is_enabled`, test); box selection, placement and the
   scene for `view.render` use the display resolver.
3. **ui-egui**: canvas paint, hit tests, overlay, snap, probe, zoom to fit and thumbnails take
   the display resolver; a View ribbon toggle and a phone menu entry run the command; the app
   saves the choice with its preferences and applies it at start.
4. **Tests** (existing files): the badge for `corner.sym` (smaller, same properties and texts);
   the netlist is the same with badges on; a click inside the old body but outside the badge
   selects nothing while a click on the badge selects; the saved `.sch` is the same.
5. **Check**: the full check list, the wasm build, and a lagent desktop run on a SKY130
   testbench (toggle, select, move, run corners).
