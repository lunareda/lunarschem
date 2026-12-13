# From Schematic to Netlist: outline

All chapters are written. The outline stays as a map for later changes.

How a program turns a drawing into a circuit. The reader knows basic Rust and needs no electronics
beyond "a transistor has three or four terminals". The book stands alone: it names no project,
file or module, and repeats the little geometry it needs.

One circuit runs through the book, an inverter introduced in chapter 1. It becomes a block in chapter 7
and a ring oscillator in chapter 8, and it gets a layout in chapter 11.

| # | Chapter | Question it answers |
|---|---|---|
| 1 | A Drawing Is Not a Circuit | What does a simulator need that the drawing does not say? |
| 2 | When Do Two Wires Touch? | Which wires and pins are connected? |
| 3 | From Touching to Nets | How do pairs become groups? (union-find) |
| 4 | Names | Labels, ground, supplies, ports, and two names on one net |
| 5 | Symbols and Parameters | How does a part become a line of text? |
| 6 | Buses | Sixteen wires drawn as one |
| 7 | Sheets Inside Sheets | Subcircuits, ports, and a sheet that contains itself |
| 8 | Writing SPICE | A complete netlist that a simulator accepts |
| 9 | Writing Verilog and VHDL | The same circuit in two other languages |
| 10 | Finding Mistakes Early | Floating pins, shorts, and rules that cry wolf |
| 11 | Does the Layout Match? | Comparing two netlists that were named differently |
| A | Answers | |

## Running example

Positions in world units, y pointing down. A transistor's pins are at gate (-20, 0),
upper (20, -30) and lower (20, 30).

- Upper transistor (PMOS) at (100, 60), lower transistor (NMOS) at (100, 140).
- Wires: 0 (80,60)-(80,140), 1 (40,100)-(80,100), 2 (120,90)-(120,110), 3 (120,100)-(160,100).
- Supply symbol's pin at (120, 30), ground symbol's pin at (120, 170).

## Where the results in the text come from

- The waveform in chapter 8 is `data/ring.csv`, the netlist printed in that chapter simulated with ngspice 47.
- Statements about tools were tried with ngspice 47, Icarus Verilog 14 (development version),
  GHDL 7 (development version) and Netgen 1.5.334. Try them again when a statement is changed.
- `make_figures.py` works out the connections in the figures with the book's own rules and stops
  if a figure and the text disagree.
