# ADR 0044: Simulating with the wires of the layout, and what Run does

Status: Accepted (owner, 2026-12-25). Issue 25. The plan and what was measured: [`parasitics-plan.md`](../parasitics-plan.md).

## Context
Only a button in the Layout Checks panel could simulate with the wires of a layout, for one cell at a time. It lost the parts of the cell
that are not on the chip, and could not run Verilog blocks. Run simulated the schematic behind a layout that was in front.

## Decision
1. **Run follows what is in front** (`shell/run_target.rs`): it simulates a schematic, runs the testbench of a Verilog or VHDL source, and
   checks a layout. With nothing to run it is grey and says why. The top bar, the toolbar and F5 are the same.
2. **A choice beside Run.** For a schematic: Schematic, With parasitics, Both. It is there only when a cell of the testbench has a layout.
   For a layout: DRC, LVS, Extraction.
3. **Every cell with a layout has a tick, and all are ticked at first.** One run takes any number of them. A cell inside the layout of a
   ticked cell is already in it, so it is listed but not taken twice.
4. **Which layout:** an open one whose top is the cell, with its unsaved changes; then `layout/<cell>.gds` or `layout/<cell>/<cell>.gds` of
   the workspace the cell is in, then of the workspaces around it; then beside the schematic; then an open layout with the cell inside. When
   there are more, the menu offers them.
5. **An extraction is kept until its layout changes**: a file by its time and size, an open layout by the step of its history. A `.mag`
   file refers to others, so it is always extracted again.
6. **Parts that LVS leaves out** (`lvs_ignore` is `true` or `open`) stay beside the layout. Where one is joined to a net that the layout has
   no pin for, the run stops and names both.
7. **Each deck builds its own digital blocks.** A block inside a cell that comes from its layout is not needed.
8. **LVS does not hold a run up.** The results say how it stands: match, mismatch, or not run on the layout as it is now.
9. **The choice belongs to the user**, so it is kept in the workspace's local file (`[session.runs]`). A test says it in the shared file:
   `circuit = "layout"` in `[testbenches.<name>]`.
10. **Starting values follow a net into the layout.** `.nodeset`, `.ic` and `.meas` that name a net inside a cell get the name that the
    layout has for it (`fb` is `XEA.inp` there). ngspice only warns about a net it does not know, and `ldo-regulator` then settled at 3.3 V
    in place of 1.8 V. Names without a counterpart are listed with the results.
11. **Currents of single devices inside a layout are not kept**: nothing in a schematic stands for them, and they made 74 MB of 0.1 MB,
    more than the Local Bridge sends.
12. **Commands:** `sim.layouts.list`, and `circuit`, `cells`, `layouts`, `resistance` and `port_map` for `sim.run`, `sim.corners.run` and
    `verify.pex.decks`. An assistant may not pass `layouts`, which names files.

## Consequences
- A run of both circuits at corners is refused for now.
- In a browser only open layouts are found, and extracting needs the Local Bridge.
- A net inside a cell that comes from its layout has no trace. A source that reads such a net stops the run with a message.
