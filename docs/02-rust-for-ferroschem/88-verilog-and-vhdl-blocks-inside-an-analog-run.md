# Chapter 88: Verilog and VHDL Blocks Inside an Analog Run

Code: `crates/netlist/src/spice_out/cosim.rs`, `crates/hdl/src/cosim.rs` and
`crates/hdl/src/native/cosim.rs`, `crates/sim/src/deck/cosim.rs`,
`crates/engine/src/simulation/cosim.rs`, `apps/ferroschem-desktop/src/hosts/sim_host.rs`,
`apps/ferroschem-cli/src/simulate/sim/blocks.rs`.
Plan: [digital and mixed-signal simulation](../../plan/digital-sim.md), phase 5.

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
and `sim.prepare` returns that report as `cosim`, so nothing inserted is hidden.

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

## 3. Building the blocks

`crates/hdl` builds each module once per run with the first simulator that can, in
`cosim_candidates` order. For Verilog that is Icarus Verilog first (the project's default
simulator), through ngspice's `ivlng` library, which needs ngspice 43 or later; then Verilator,
through ngspice's `vlnggen` script. VHDL goes to GHDL through ngspice's `ghnggen` script. Each
backend's `cosim_support()` says what it is missing, and when none can build a block the error
lists every reason. The Environment card shows the same answer for each simulator.

The build uses the run folder and limits of chapter 85, and its result goes into the same
content-keyed cache, so an unchanged module is not compiled again. `vlnggen` is an ngspice
script, run with `POSIXLY_CORRECT=1` so that Verilator's `-W` options are not read as ngspice's
own.

Building needs the machine's compilers, so it happens in the host, not the engine:

| Host | Where the blocks are built |
|---|---|
| Desktop | `dispatch_mixed_run` builds them on the run's worker thread, then runs ngspice; the build log goes at the top of the run log |
| Command line | `finish_blocks` builds them before each run and each corner |
| Engine (`sim.run`) | `Session::build_cosim`, for scripts and tests that run the engine directly |
| Web | refused with "Verilog and VHDL blocks inside an analog run need the desktop app for now" until phase 6 |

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

ngspice writes both files in the same run. Node names are checked (letters, digits, `_` and `.`
only) and the VCD is read back with a 64 MiB cap. `merge_digital_waveform` parses it, renames
each trace from its node to the net the user drew (`q_0_d` back to `q[0]`), and adds the traces
as a digital group on the run's time plot, so Fero Wave shows analog panes and logic lanes on
one time axis. `sim.load_raw` takes the VCD as `vcd_base64` beside the `.raw` bytes, which is how
the desktop and the CLI hand both back.

## 5. Tests

- `crates/netlist/tests/cosim.rs`: converters only where a block meets an analog net, the right
  element for each direction, a bracketed net linked through an alias, and no converter on a
  digital-only net or on a net shared with a hand-placed XSPICE device.
- `crates/sim/src/deck/cosim.rs`: only libraries built for this run are allowed; the capture
  block goes before `.end` and refuses node names that could break the line.
- `crates/hdl/src/cosim.rs`: Icarus first, then Verilator; a block nobody can build says why.
- `crates/engine/tests/cosim.rs`: the netlist and `sim.prepare` for a counter block between
  pulse sources and a resistor; a deck naming a library it did not build is refused; a live
  mixed run where the counter's bits come back toggling at
  halving rates (skips when ngspice or a block-building simulator is missing).
- `apps/ferroschem-desktop/src/hosts/sim_host/tests.rs`: a block left out of the plan stops the
  run with its name.
