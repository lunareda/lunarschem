# Chapter 88: Verilog and VHDL Blocks Inside an Analog Run

Code: `crates/netlist/src/spice_out/cosim.rs`, `crates/hdl/src/cosim.rs` and
`crates/hdl/src/native/cosim.rs`, `crates/sim/src/deck/cosim.rs`,
`crates/engine/src/simulation/cosim.rs`, `apps/ferroschem-desktop/src/hosts/sim_host.rs`,
`apps/ferroschem-cli/src/simulate/sim/blocks.rs`.
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phase 5.

Chapter 87 put modules on a schematic and ran a schematic made only of blocks as a digital
design. This chapter runs the same blocks inside an ordinary SPICE run, next to resistors,
sources and transistors. ngspice stays in charge of time: each block becomes one XSPICE
`d_cosim` instance that loads a compiled copy of the module and is stepped with the analog
solution.

## 1. One instance per block

A block is a symbol with `type=hdl` and no `format` line (`is_cosim_block`). The SPICE
netlister writes it itself:

```text
AU1 [clk_d rst_d en_d] [q_3 q_2 q_1 q_0_d] null ferro_cosim_counter
.model ferro_cosim_counter d_cosim simulation="ferro-cosim:counter"
```

The three bracketed lists are the inputs, outputs and inouts in the order of the symbol's
pins, a bus most significant bit first, and `null` stands for an empty list. This order is
what the compiled model expects, so a symbol made from the module header (chapter 87) must keep
its pins in the header's order.

The netlister cannot know where the compiled library will be, so the model carries a
placeholder, `ferro-cosim:<module>`. The host builds each module and puts the real parameters
in with `replace_cosim_placeholders`. A deck that still holds a placeholder when it reaches the
runner is refused with the module's name ("digital block `counter` was not built"), and so is a
`d_cosim` model pointing at a library the host did not build for this run. A netlist pasted
from elsewhere therefore cannot make ngspice load a shared library of its own choosing.

## 2. Converters only at the boundary

Where a block pin meets an analog net, a converter goes into the netlist (not onto the
schematic): an `adc_bridge` for an input, a `dac_bridge` for an output, a `bidi_bridge` for an
inout. A net is analog when anything other than a block or an XSPICE device touches it, or when
it is a port or a global. So:

- a net that only joins blocks stays digital and gets no converter;
- a net shared with a hand-placed `A` instance (an `adc_bridge` someone drew, as xschem designs
  do) also stays digital, which is how a hand-placed bridge wins over a generated one;
- a net driven by two block outputs is reported as a warning.

The block side of a converter gets a new node, `<net>_d`. A bus bit such as `q[0]` cannot stand
inside XSPICE's brackets, so its analog side gets a plain alias joined by a zero-volt source:

```text
Vferro_link3 q[0] q_0_a 0
Aferro_dac3 [q_0_d] [q_0_a] ferro_dac_default
```

Every converter is listed in the `CosimReport` (net, block, pin, direction, family and element)
and `sim.prepare` returns that report as `cosim`, so nothing inserted is hidden. Chapter 90 adds
the list to the netlist itself, to `netlist.spice` and the Netlist Preview, and a way to mark the
converted nets on the canvas.

### Logic families

A converter's levels come from a logic family: the block's `logic_family` property, else the
symbol's, else `default`. The families are the `[digital.families]` tables of
`ferroschem.toml`:

```toml
[digital.families.core]
supply = "1.8"
input_low = "0.6"
input_high = "1.2"
rise = "50p"
```

`logic_family()` turns one into SPICE values: the output high level is the supply, each
threshold defaults to half the supply, and a value that does not read as a finite number between
0 and a million keeps the built-in one. A name made of anything other than letters, digits and
`_` is dropped, since it ends up in a model name.

### Connect rules

A family per block is too coarse when one block talks to a 3.3 V pad ring on some pins and to
the 1.8 V core on others. Connect rules, an idea from the open Verilog-AMS standard, choose the
family per converter instead, by the boundary net and the pin's direction:

```toml
[[digital.connect_rules]]
name = "io"
family = "io33"
nets = ["pad*", "io_?"]       # `*` any run of characters, `?` one
direction = "inout"           # "in", "out", "inout"; leave out for any
```

`cosim_rules::choose()` picks, most specific first: the block instance's `connect_rule`
property (a rule chosen by name, even one with no `nets`), then the first project rule whose
patterns and direction match, then the block's own `logic_family`. Each converter in the report
carries the `rule` that chose it, empty when none did. A rule from an overlay replaces the base
rule of the same name in place; new names go after. The engine keeps at most 256 rules of 64
patterns each.

### Checks before the run

The netlister adds a warning, once each, for the mistakes that would otherwise show up only as
a strange waveform:

- a block input or inout pin left open (an open output is fine);
- a net driven both by a block output and by a voltage source;
- a `connect_rule` property naming a rule the project does not have;
- two rules with different families claiming the same net;
- a family name that `[digital.families]` does not define (the default family is used).

## 3. Building the blocks

`crates/hdl` builds each module once per run with the first simulator that can, in
`cosim_candidates` order. For Verilog that is Icarus Verilog first (the project's default
simulator), through ngspice's `ivlng` library, which needs ngspice 43 or later; then Verilator,
through ngspice's `vlnggen` script. VHDL goes to GHDL through ngspice's `ghnggen` script. Each
backend's `cosim_support()` says what it is missing, and when none can build a block the error
lists every reason. The Environment card shows the same answer for each simulator.

ngspice's scripts (`share/ngspice/scripts`) and libraries (`lib/ngspice`) are found from the
ngspice on `PATH`, unless `FERROSCHEM_NGSPICE_SCRIPTS` or `FERROSCHEM_NGSPICE_LIBS` names the
folder. That ngspice can be a link, as when `~/.local/bin/ngspice` points at a package manager's
install so that a rebuilt `ivlng` in `~/.local/lib/ngspice` is used. The scripts then sit beside
the real program and the library beside the link, so `ferroschem_files::link_chain()` lists every
place: the link as found, each link it leads through, then the real file. Each file is taken from
the first install folder (`bin/..`) that has it, then from the usual system folders. The same
chain finds `ghdl-llvm` beside a linked `ghdl`, and xschem's symbol library beside a linked
`xschem`. On Windows a resolved path starts with `\\?\`, which many programs cannot read, so
the chain drops that prefix.

The build uses the run folder and limits of chapter 85, and its result goes into the same
content-keyed cache, so an unchanged module is not compiled again. `vlnggen` is an ngspice
script, run with `POSIXLY_CORRECT=1` so that Verilator's `-W` options are not read as ngspice's
own. Verilator binds a block's ports in the order of the headers it generates, which can differ
from the order they are declared in; chapter 90 shows how the build reads that order and the
block line follows it.

GHDL needs a little more. `ghnggen` calls `ghdl` from `PATH` and needs `clang`, and only GHDL's
LLVM code generator can build the shared library ngspice loads: the default `mcode` generator
has no `-shared`, and the GCC one's packaged libraries are not position independent. So
`cosim_ghdl()` reads the generator from `ghdl --version`, uses the configured program when it is
the LLVM one, and otherwise looks for `ghdl-llvm` beside it or on `PATH`, checking once per
program that it can analyse a one-line entity. The script then runs with a private folder in
front of `PATH` holding a `ghdl` wrapper script for the chosen program (a symbolic link would
change where GHDL looks for its own libraries). The build leaves a helper, `ghdlng.vpi`, beside
the library; it is cached with it and passed in the model's `lib_args`. The runner checks
`lib_args` against the files built for this run, just like the library itself.

The GHDL must also be version 5.0 or newer. ngspice's VHDL interface finds a block's ports by
asking GHDL for the entity's ports, and reads and writes them as bit vectors. GHDL 4 answers
neither: it lists the ports only as nets, and has no bit-vector values. So a GHDL 4 block builds
and runs, but its outputs never change and its inputs are never seen, and ngspice's own GHDL
examples behave the same way. `cosim_ghdl()` reads the version of the chosen program and refuses
anything older than 5 with that reason, which the Environment card shows. With GHDL 5.0.1,
ngspice's own PWM example moves as it should. VHDL testbench runs, outside ngspice, work with
GHDL 4.

GHDL builds also differ in the order they take a bus in. FerroSchem writes every block's buses
high bit first, which is what Icarus Verilog and Verilator expect, but GHDL 5.1.1 and a 7.0
development build take them low bit first, for inputs and outputs alike, and the version number
cannot tell which a build does. So the first time a GHDL is used for a block,
`ghdl_bit_order()` builds a small check entity with it and runs it in ngspice. The entity has a
two-bit input whose bits come back on two single-bit outputs, and a two-bit output whose low
bit follows a single-bit input; single-bit ports cannot be reversed, so each bus is read against
them. (A block that passes a bus straight through would look right either way, since the two
reversals cancel.) The answer, per direction, goes on the built block as `reversed_bits`, and
`finish_cosim_deck` reverses each multi-bit port of that block on its line
(`apply_cosim_bit_order`), keeping the ports in their places. A GHDL whose check block never
passes a bit, or sets both, is refused with a message that says which. The answer is kept for
that program for the session, and the Environment card shows when buses go low bit first.

A GHDL started through a link can look for its headers beside the link, so blocks are built with
the program's real path.

Building needs the machine's compilers, so it happens in the host, not the engine:

| Host | Where the blocks are built |
|---|---|
| Desktop | `dispatch_mixed_run` builds them on the run's worker thread, then runs ngspice; the build log goes at the top of the run log |
| Command line | `finish_blocks` builds them before each run and each corner |
| Engine (`sim.run`) | `Session::build_cosim`, for scripts and tests that run the engine directly |
| Web | the Local Bridge builds them on the user's machine (chapter 89); the in-browser ngspice refuses them |

`sim.prepare` returns the jobs (module, language and files) and the digital nodes, so a host
does not have to read the schematic again. Corner runs build once and reuse the libraries.

## 4. One dataset, two kinds of trace

The analog nodes come back in the `.raw` file as always. For the digital side the runner adds a
control block to the deck when the deck has none of its own:

```text
.control
run
eprvcd clk_d rst_d en_d q_3 q_2 q_1 q_0_d > digital.vcd
.endc
```

The deck writes the `.raw` file itself (`write <raw>` after `run`), and ngspice is then started
without `-r`: given both, ngspice runs the circuit a second time to fill the `-r` file, and a
GHDL block does not survive being started twice.

ngspice writes both files in the same run. Node names are checked (letters, digits, `_` and `.`
only) and the VCD is read back with a 64 MiB cap. `merge_digital_waveform` parses it, renames
each trace from its node to the net the user drew (`q_0_d` back to `q[0]`), and adds the traces
as a digital group on the run's time plot, so Fero Wave shows analog panes and logic lanes on
one time axis. `sim.load_raw` takes the VCD as `vcd_base64` beside the `.raw` bytes, which is how
the desktop and the CLI hand both back.

## 5. Tests

- `crates/netlist/tests/cosim.rs`: converters only where a block meets an analog net, the right
  element for each direction, a bracketed net linked through an alias, and no converter on a
  digital-only net or on a net shared with a hand-placed XSPICE device; connect rules chosen by
  property, by pattern and by family, and each warning of the checks before the run.
- `crates/sim/src/deck/cosim.rs`: only libraries and `lib_args` helpers built for this run are allowed; the capture
  block goes before `.end` and refuses node names that could break the line.
- `crates/hdl/src/cosim.rs`: Icarus first, then Verilator; a block nobody can build says why.
- `crates/engine/tests/cosim.rs`: the netlist and `sim.prepare` for a counter block between
  pulse sources and a resistor; a deck naming a library it did not build is refused; a live
  mixed run where the counter's bits come back toggling at
  halving rates (skips when ngspice or a block-building simulator is missing); project connect
  rules changing a converter's levels; and a VHDL counter built by GHDL that runs and comes back
  counts. That VHDL test needs GHDL 5 with LLVM, clang and ngspice 44 or later, so it is marked
  ignored and runs with `cargo test -p ferroschem-engine --test cosim -- --ignored`; run that
  way, a missing tool fails it rather than skipping.
- `crates/hdl/src/native/ghdl.rs`: the bit check's deck writes each bus high bit first, its
  reading of ngspice's measurements tells written, reversed, stuck and mixed bits apart for each
  direction, and a reversed GHDL gets its buses reversed while a broken one is refused.
- `crates/netlist/src/spice_out/cosim_ports.rs` and `crates/engine/src/simulation/cosim.rs`: a
  block marked low bit first gets each bus reversed in place on its line. The live VHDL counter
  test checks that each bit toggles half as often as the one below it, which a reversed bus
  would fail.

Every test that runs installed tools goes through `skip_live_check()`: it prints that the check
was skipped, not passed, and with `FERROSCHEM_REQUIRE_TOOLS=1` set it fails instead, so a machine
that is meant to have the tools cannot read a missing one as a pass.
- `apps/ferroschem-desktop/src/hosts/sim_host/tests.rs`: a block left out of the plan stops the
  run with its name.
