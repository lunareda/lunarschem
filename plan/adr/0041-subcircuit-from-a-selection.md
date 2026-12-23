# ADR 0041: A subcircuit from the selected parts, and back

Status: Accepted (2026-12-23). Builds on [ADR 0005](./0005-editing-commands-history-and-selection.md) and
[ADR 0015](./0015-each-subcircuit-sheet-saved-to-its-own-file.md).

## Context
A sheet that has grown too large had to be split by hand: copy parts to a new sheet, find out which nets lead out, draw
the ports and the symbol, and wire it up again. Each of these steps can change the circuit without a sign of it.

## Decision
1. **Two commands:** `sch.subcircuit.make` moves the selected parts into a new sheet with a symbol, and
   `sch.subcircuit.dissolve` puts the contents of an instance back in its place. Both are one undo step.
2. **The circuit must stay the same, and that is checked.** The net of every pin and supply is worked out over both
   sheets before and after. When they differ in more than names, the command refuses, names the pin and changes nothing.
3. **Nets are joined by name.** Where the cut goes through a net, both ends get a label. Ports are made for the nets that
   something outside uses. Supplies that are the same net on every sheet keep their symbol and get no port.
4. **What cannot be moved safely is refused with the reason:** a coupling without its coils, a source without the one it
   follows, a model name taken from the symbol of the sheet, parts that count on a top sheet only.
5. **The new sheet and symbol are unsaved documents** until the design is saved, which writes them beside it. A cell that
   was never saved and that nothing uses after a dissolve goes, too.

## Consequences
- History can add and remove library sheets and symbols, not only change them.
- Simulation commands that name a moved part are not rewritten; the answer lists them and the app shows them.
- An array of instances, or one with `m` other than 1, cannot be dissolved.
- Several instances of the cell are left as they are when one of them is dissolved.
