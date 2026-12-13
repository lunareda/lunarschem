# ADR 0011: UI Component Library and Panel Host

Status: Accepted
Date: 2026-12-12

## Context

`crates/ui-egui` grew one hand-built implementation per panel and per widget. Nine panels each have
their own window code, so features such as docking, collapsing, dragging and Esc exist on some and
not on others. See [`plan/ui-components-plan.md`](../ui-components-plan.md) for the inventory.

## Decisions

1. **`crates/ui-egui/src/components/` holds every reusable UI pattern.** Components receive inputs,
   draw, and return events. They never call `Session::execute` and never name a feature module.
2. **Generic context, no trait objects.** Components that host content take `cx: &mut C` plus plain
   `fn` pointers (`PanelView<C>`). Passing the context through avoids borrowing `FerroSchemUi` twice.
3. **Components return output; they do not own state.** A host reads a copy of `PanelState` and
   returns `PanelOutput` (event + geometry). The caller applies it. A body may therefore change the
   layout while it is being drawn without its change being overwritten.
4. **One layout for the workspace.** `FerroSchemUi::panels: PanelLayout` is the only owner of
   open / collapsed / placement / position for all panels. Feature state keeps content only, and
   stays per document where it already was. Opening or switching documents does not close panels;
   panels that need a schematic are hidden, not closed, while a symbol is active.
5. **Panels on the same dock side share it as tabs.**
6. **`WaveformViewMode` stays as a projection** for the web bridge and existing callers. It is
   computed from `PanelLayout` and never stored.
7. **Panel placement is view state, not an engine command**, like the existing waveform mode. It is
   reachable programmatically through the web bridge.
8. **Control ids are a contract.** Registered ids used by tests and the bridge do not change.

## Consequences

- A new panel supplies a spec and a body, and receives every container feature.
- Waveforms placement and Netlist visibility are no longer remembered per document.
- Phase 4 adds an `xtask` check that rejects raw windows and hard-coded chrome colours elsewhere.
