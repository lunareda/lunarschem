# ADR 0033: A display-only view of large helper symbols

Status: Accepted (2026-12-20). Issue #15.

## Context
PDK helper symbols such as `sky130_fd_pr/corner.sym` draw a 100 × 110 unit body to hold one line
of text ("Corner: tt"). On small testbenches they take more room than the circuit. The files must
stay as they are so xschem reads them unchanged, so the fix has to be in how they are shown.

A badge drawn inside the old body box does not help: about ten places measure a symbol through
its body bounds (scene, spatial index, hit tests, overlay, snap, probe, placement, box selection,
zoom to fit, thumbnails), so the old box would stay clickable and block wiring. All of them get
the symbol from the session's resolver, so the view has to change there.

## Decision
1. **A badge is a derived symbol.** `ferroschem_core::symbol_view::compact_view` builds it from a
   symbol that is `type=netlist_commands`, has no pins, shows no `@value` text (blocks such as
   `code_shown` exist to show their code) and whose visible texts are unrotated. The badge keeps
   every property and every text, in the same order and at the same place, and replaces the
   lines, rectangles, arcs and polygons with one rectangle around the texts. Keeping the texts
   keeps per-label visibility and label offsets, which use text indices, working. A symbol only
   gets a badge when the badge is under half the area of the body it replaces.
2. **Badges are stored with the symbols.** `MemoryLibrary::insert_symbol` builds the badge when
   it stores a symbol and `remove_symbol` drops it, so a badge can never be out of date with its
   symbol and no frame builds one.
3. **Two resolvers.** `SymbolResolver::resolve_display_symbol` returns the badge when there is
   one (otherwise the symbol). `DisplayResolver` wraps a resolver and answers `resolve_symbol`
   with the display symbol when badges are on. `Session::display_resolver()` gives it; the
   canvas, selection, placement, scene and render code take it. Netlisting, simulation, ERC,
   saving, export, hierarchy, the clipboard and the inspector keep `Session::resolver()` and
   always see the real symbol.
4. **A view setting, not a document change.** `view.compact_helpers` (`{"enabled": bool}`) sets
   it on the session; nothing is written to `.sch`, `.fsch` or `.sym`, and it is not an undo
   step. The app keeps it with its preferences. Off by default, so a new user sees what xschem
   shows.

## Consequences
- An instance with an `embedded_symbol` keeps its full body (it does not go through the
  resolver). PDK corner blocks are not embedded.
- Showing one instance full size while the others are badges is not supported; a display-only
  instance flag can add it later.
- Other large pinless blocks (`launcher`) are left as they are; the rule can widen later.
