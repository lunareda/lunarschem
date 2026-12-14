# Chapter 87: Verilog and VHDL Modules as Schematic Blocks

Code: `crates/hdl/src/symbol.rs`, `crates/engine/src/simulation/hdl_schematic.rs`,
`crates/netlist/src/hdl_out/hdl.rs`, `vhdl.rs` and `vhdl_format.rs`,
`crates/ui-egui/src/digital/blocks.rs`, `apps/ferroschem-cli/src/simulate/hdl_cmd.rs`.
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phase 4.

Chapter 86 gave the sources a tab. This chapter puts their modules on a schematic: a symbol
made from a module's header, a schematic of such blocks wired together and run as a design,
and Descend on a block opening its source instead of a sheet.

## 1. A symbol from a header

The header reader of chapter 83 already gives everything a symbol needs: the module's name,
its ports with direction and width, and its parameters with their defaults.
`generate_hdl_fsym` lays them out the way a designer would draw them by hand: inputs on the
left, outputs on the right, inouts along the bottom, 20 units apart, with a body wide enough
for the longest label.

```rust
pub fn generate_hdl_fsym(module: &HdlModule, source: &str) -> Result<String, HdlError>
```

A bus port becomes one bus pin named with its range, so `output reg [WIDTH-1:0] q` with
`WIDTH = 8` gives the pin `q[7:0]`. The width has to be known: a range that depends on a
parameter without a default, or a VHDL port whose type is not a `std_logic` vector, is refused
with the port's name, since a pin of the wrong width would netlist silently wrong.

The symbol's properties say where the code is:

| Property | Example |
|---|---|
| `type` | `hdl` |
| `template` | `name=U1 WIDTH=4` (parameters that have defaults) |
| `hdl_module` | `counter` |
| `hdl_language` | `verilog`, `systemverilog` or `vhdl` |
| `hdl_sources` | `rtl/counter.v` |
| `hdl_line` | `1` |

`hdl_sources` lists the module's own file and every other given file that defines a module,
primitive or entity it uses, and so on down. A gate-level netlist from a synthesis run
instantiates a PDK's standard cells, whose models live in other files and often use primitives
from yet another file; without them the block would not build. The files are chosen by a quick
scan of identifiers (comments skipped, no preprocessing), so a file is kept if any word in the
chosen files names something it defines. Unrelated files and testbenches are left out, and the
command's answer lists the chosen files under `sources`. Defines a cell library needs, such as
`FUNCTIONAL`, go in the project's digital defines, which every block build passes on.

The plan proposed a `verilog_format` line as well. It turned out not to be needed: the Verilog
netlister already writes a symbol with no format as a module instance named after the symbol
file, with its parameters and named port connections, which is exactly an instance of the
module. Leaving the format out means the instance follows the user's edits to the symbol's
pins without a second string to keep in step.

## 2. One command, three places

`hdl.symbol.generate` reads the sources as `hdl.inspect` does, makes the symbol text, parses
it back with the ordinary symbol reader (so a symbol that would not load is never written),
and registers it in the session's library under `<module>.fsym`, so it can be placed at once.
It answers with the text and the pins with their positions. The same command serves three
callers:

- **The Digital tab:** a Block row with the modules that are not testbenches and a Make Symbol
  button. The desktop saves the symbol into the project folder and the Place tool starts with
  it. When a symbol of that name is already known, or there is no project folder, the desktop
  asks where to save, so a symbol someone has edited by hand is never overwritten without
  asking. The web page downloads it.
- **The command line:** `ferroschem-cli hdl symbol --module counter rtl/*.v` writes
  `counter.fsym` beside the sources, and refuses to replace an existing file without `--force`.
- **Scripts and the assistant** are kept away from all `hdl.*` commands, as in chapter 85.

## 3. A schematic of blocks is a design

A run with `schematic: true` netlists the open schematic and compiles that netlist together
with the blocks' sources:

```text
rtl/counter.v                     the blocks' sources, read from the project when not open
rtl/stim.v
ferroschem_netlist/count_top.v    the schematic, as structural Verilog
```

The netlist goes last and its module is named after the schematic (`count_top.sch` gives
`count_top`). A schematic with no ports is testbench-like, so with nothing else chosen it is
the top. When every block is a VHDL entity the schematic is netlisted as VHDL, and a run picks
GHDL; a schematic that mixes Verilog and VHDL blocks is refused with that reason, since one
digital run takes one language (mixed designs come with co-simulation in phase 5).

In the Digital tab, "Include the schematic" appears once the open schematic has blocks, and is
ticked by default; the schematic's module then shows in the Top list. With blocks and no files
open, the tab still shows the setup and Run, since the blocks name their own sources.

### Two netlister faults the first run found

The first live run failed in the compiler, not in FerroSchem, and both faults were old:

1. A bus pin left unconnected gets an automatic net name that carries its range, `net1[3:0]`.
   The declaration code took the whole name as the base, so the Verilog came out as
   `wire [3:0] net1[3:0] ;` (an array of buses) and the VHDL as `signal net1[3:0] : ...`. Both
   now split the range off with `split_bus_name` before grouping, as named nets always did.
2. The VHDL netlister wrote component declarations only for `subcircuit` and `primitive`
   symbols, so an instance of an `hdl` block had nothing to bind to. `hdl` blocks now get a
   component built from their pins and template. The staged VHDL netlist also gets
   `library ieee; use ieee.std_logic_1164.all;` when the schematic names no libraries of its
   own, since every signal it declares is `std_logic`.

## 4. Descend opens the source

`descend_hierarchy` first asks whether the instance is an HDL block. If it is, the Digital tab
opens and shows the block's first source at `hdl_line`; the sheet does not change. When the file
is not open yet, the desktop reads it from the project folder and the line is shown once it
arrives (`pending_reveal`). The palette's Descend does the same for a selected block, and the
Browser shows the Descend button on a block row with the tooltip "Open its Verilog or VHDL
source".

## 5. Tests

- `crates/hdl/src/symbol/tests.rs`: pins and sides for a Verilog module with a parameter-sized
  bus, VHDL vectors, and refused ports.
- `crates/netlist/tests/verilog.rs`: an open bus pin is declared as one plain bus.
- `crates/engine/tests/hdl_schematic.rs`: a generated symbol's pins match the header; a schematic
  of blocks netlists and stages its sources; it runs with Icarus Verilog; a VHDL version runs
  with GHDL (both skip when the simulator is missing); a gate-level block's symbol names its cell
  model and primitive files and leaves unrelated files out.
- `crates/ui-egui/tests/digital_blocks.rs`: Make Symbol hands the symbol to the host and starts
  placing it; Descend and the palette's Descend show the source; a run includes the schematic
  only while the box is ticked.
- `apps/ferroschem-cli/tests/hdl_cli.rs`: `hdl symbol` writes and keeps an existing file;
  `hdl sim --schematic` runs a schematic of blocks.
