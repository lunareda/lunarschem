# Chapter 90: Checking Mixed Runs Against a Run by Hand

Code: `crates/engine/tests/cosim_validation.rs`, `crates/engine/tests/cosim_validation/support.rs`,
`crates/hdl/tests/fixtures/validation/`, `crates/hdl/src/cosim.rs` (`CosimPorts`),
`crates/hdl/src/native/cosim.rs`, `crates/netlist/src/spice_out/cosim_ports.rs`,
`crates/engine/src/simulation/one_way.rs`, `crates/engine/src/select/highlight.rs`.
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phase 7.

Chapters 88 and 89 put Verilog and VHDL blocks inside an analog run. A run that finishes is not
yet a run that is right: a converter at the wrong level, a bus in the wrong bit order or a block
stepped at the wrong time unit still gives a waveform. This chapter checks FerroSchem against the
most direct witness there is: the same files run by hand, the way ngspice's manual describes, with
a deck written by hand. The check found one real fault, and the phase finished the two pieces
chapter 88 left for later: a report of the converters FerroSchem adds, and a one-way route for
setups that cannot co-simulate.

## 1. Four designs with something on both sides

Each design has a digital block whose output changes the analog circuit and, for three of them,
an analog signal that changes what the block does next. They are our own designs, kept in
`crates/hdl/tests/fixtures/validation/` with the usual licence header.

| Design | Block | Analog side | What must hold |
|---|---|---|---|
| SAR ADC | `sar_ctrl`, a 6-bit successive-approximation register | R-2R ladder, a comparator, 1.1 V input | the ladder settles at 1.0969 V (code 39) and `done` rises on time |
| PWM into a filter | `pwm_gen`, high for 4 of every 16 clocks | 10 kΩ and 1 nF | the filter averages a quarter of 1.8 V, 0.45 V |
| Relaxation oscillator | `sr_latch`, set and reset inputs | a capacitor charging through 10 kΩ, two comparators, a discharge path | the period is 7.30 µs within 3 % |
| PLL | `pll_digital`, a divide-by-8 and a phase-frequency detector | a voltage-controlled oscillator, charge pump and loop filter | the divider edges lock to the reference and the control voltage settles near 0.5 V |

The comparators and the oscillator are behavioural sources (`B` elements with `tanh`), so the
designs need nothing but ngspice. The relaxation oscillator and the PLL start from `uic`, since
their operating points are not unique.

## 2. Two ways to run the same files

`support.rs` builds each design twice.

- **Through FerroSchem.** `session_for` writes an xschem schematic: the block's symbol made with
  `hdl.symbol.generate`, a labelled wire on each pin, and the analog parts in a row with labelled
  wires on their pins. `sim.run` then does everything a user's run does: netlist, converters,
  block build and ngspice.
- **By hand.** The block is built with ngspice's own route (`vlnggen` for Verilator; `iverilog`
  and ngspice's `ivlng` library for Icarus), and the deck is the design's `hand_deck`, written the
  way a designer would write it, with its own `adc_bridge` and `dac_bridge` lines.

Both `.raw` files are read with `ferroschem_sim::parse_raw_bytes`, and `Trace::at` interpolates so
the two time grids can be compared point by point. `Runs::assert_agree` checks a signal at evenly
spaced times; the PLL and the oscillator compare what they are for (edges, period, mean) rather
than raw points, since two runs of an oscillator drift apart by a fraction of a step.

The tests skip when ngspice or a simulator that can build blocks is missing, so `cargo test` stays
green on any machine. A skip says so on the test's output; set `FERROSCHEM_REQUIRE_TOOLS=1` to make
it fail instead. Which simulator runs follows the order of chapter 88: Icarus when ngspice
has `ivlng`, else Verilator.

## 3. What the run by hand taught

Three things came out of writing the hand route.

- **The time unit.** Without a `` `timescale `` Icarus counts delays in seconds, and a block
  stepped by ngspice in nanoseconds never moves: the hand run gave zeros everywhere. FerroSchem
  already supplies 1 ns (chapter 85), so its route worked; the hand route needs `+timescale+1ns/1ps`
  in an `iverilog -c` command file.
- **One run, not two.** `ngspice -b -r out.raw deck.cir` with a `.tran` line runs the circuit
  twice, and the second start of a block sees nothing. A `.control` section with `run` and
  `write` runs it once. FerroSchem's runner does this already.
- **Verilator's port order.** This one was a fault in FerroSchem.

### Verilator binds ports in its own order

`d_cosim` binds a block's nodes to its ports by position: the first input node goes to the first
input port, and so on. Icarus and GHDL list ports in declaration order (ngspice's shims walk
`vpiPort` on the top module), which is the order a symbol made from the module lists its pins in.
Verilator does not. ngspice's Verilator shim reads the headers Verilator generates for it,
`<module>_obj_dir/inputs.h`, `outputs.h` and `inouts.h`, one line per port:

```c
/* Generated code: do not edit. */
VL_DATA(8,fb,0,0)
VL_DATA(8,up,0,0)
VL_DATA(8,dn,0,0)
```

`pll_digital` declares `up, dn, fb`, and Verilator listed `fb, up, dn`. So under Verilator the
divider's output drove the charge pump's up input, and the loop ran away: the control voltage
went to 11.4 V, by hand and through FerroSchem alike. Under Icarus the same files locked at
0.503 V. The SAR, PWM and latch blocks happened to keep their order, which is why they passed.

The fix keeps each part in its layer:

1. **`hdl`** reads the headers after `vlnggen` builds the block.
   `CosimPorts::parse_verilator_header` turns each `VL_DATA(size,name,msb,lsb)` line into a
   `CosimPort { name, width }` (width `|msb - lsb| + 1`, capped, any other line refused).
   `script_build` keeps the order beside the library in the compile cache as `ports.txt`, and a
   cache hit without it counts as a miss, so blocks built before the fix are rebuilt once.
   `CosimLibrary` gains `ports: Option<CosimPorts>`; Icarus and GHDL leave it `None`.
2. **`netlist`** writes a comment before each block line naming its ports in the order the line
   lists their nodes:

   ```spice
   * ferro-cosim-ports pll_digital in=refclk:1,vco:1 out=up:1,dn:1,fb:1 inout=
   AU1 [d_refclk d_vco] [d_up d_dn d_fb] null ferro_cosim_pll_digital
   ```

   `apply_cosim_port_order` reads the comment, splits each node group into ports by width, and
   writes the groups again in the order the simulator reports. A port the symbol lacks, a pin the
   module lacks or a width that differs is an error that says to update the symbol from the
   module, never a silent guess.
3. **`engine`**'s `finish_cosim_deck` calls it with each library's ports before filling in the
   placeholders, so the desktop, the command line and the Local Bridge all get it.

With the fix the PLL locks under Verilator too. The hand deck for Verilator lists the outputs in
the header order (`verilator_line` in the test), since that is what a designer following
ngspice's manual has to write.

## 4. Results

| Design | Icarus (ngspice 47), FerroSchem and by hand | Verilator (ngspice 42), FerroSchem and by hand |
|---|---|---|
| SAR ADC | within 1 mV; ladder 1.0969 V at 11 µs | within 1 mV |
| PWM into a filter | identical within 2 mV; average 0.45 V | identical within 2 mV |
| Relaxation oscillator | 7.3917 µs both ways | 7.3917 µs both ways |
| PLL | 20 divider edges in 20 µs, control 0.503 V, both ways | the same, after the fix |

Run them with `cargo test -p ferroschem-engine --test cosim_validation -- --nocapture`; the
output names the simulator that built each block.

## 5. The converters FerroSchem adds, in the netlist and on the canvas

Chapter 88 promised that nothing inserted is hidden. Three things keep that promise.

- **In the netlist.** Each sheet's block section opens with a list of the converters added there:

  ```spice
  * Converters FerroSchem added here (2): net, block pin, direction, family, element
  *   clk: U1.clk (in), default, adc_bridge
  *   pwm: U1.out (out), default, dac_bridge
  ```

  Control characters in names become spaces, so a name cannot end the comment early.
- **In `netlist.spice`.** The command's answer carries `cosim` (blocks, converters, warnings)
  when the design has blocks. The Netlist Preview reads it and shows "2 converters added" in its
  footer.
- **On the canvas.** The footer's Mark on canvas button runs `net.highlight.boundary`, which
  netlists the active sheet, takes the converters placed on it, and highlights in one colour
  every net that shares a signal with one of them (a bus net counts when it holds the converted
  bit). Clear Highlights removes the marks as usual.

## 6. The one-way route

Some setups cannot step a block with the analog circuit: an ngspice built without XSPICE, an
Icarus without `libvvp`, a browser with no Local Bridge. The plan's answer is the one-way route:
run the block's testbench on its own, then replay its outputs into the analog run.

`one_way_deck(deck, waveform, scope)` does it on the netlist FerroSchem already wrote:

- every block line (found through its ports comment) is read for its output ports and nodes;
- each converter onto an analog net from a block output becomes a PWL voltage source on that
  net, ramping between the family's `out_low` and `out_high` with its `t_rise` and `t_fall`, read
  from the converter's own `.model` line; an unknown or high-impedance value sits halfway, as a
  `dac_bridge` does before its first value;
- the blocks, the other converters and their models are left out, so the deck needs no XSPICE.

The trace for a port is the one with the port's name and width under `scope` (such as
`pwm_tb.dut`), or, without a scope, the deepest one, which is the block's own rather than the
testbench's wire of the same name. Buses replay bit by bit, most significant first, as the
block line lists them. An inout pin or a two-way converter is refused, since a recording cannot
answer back; an output that reaches no converter is named in a warning. A source has at most
200,000 points and a run at most 4096 sources.

`sim.prepare` and `sim.run` take `"one_way": {}` or `{ "scope": "tb.dut" }`. The waveform is the
last `hdl.sim.run`, kept by the session for this, or else the loaded results, so a VCD or FST
file loaded in the browser works too. In the editor, Simulation Setup has a checkbox, "Replay
Verilog and VHDL blocks from the last testbench run (one-way)", and the error for a block no
simulator can build now says to use it.

The live check runs `pwm_tb.v` (the same 10 MHz clock for 80 µs) and replays `pwm_tb.dut.out`
into the filter: it settles at 0.4496 V, the same quarter of 1.8 V as the mixed run.

The route has a limit worth saying plainly: the analog circuit cannot change what the block does.
It suits a block that drives the analog side (a PWM, a DAC's code, a clock), not a loop like the
SAR ADC or the PLL, whose block depends on what the analog side answers.

## 7. Still open

- The VHDL counting check needs GHDL 5.0 or newer. GHDL 4.1 cannot host a block in ngspice at all
  (chapter 88), and FerroSchem now says so instead of running a block that never changes. GHDL 5.1.1
  and a 7.0 development build take buses low bit first; a check block now finds the order each
  GHDL uses and the block line follows it. The counting check still has to be run with a real
  GHDL on another machine.
- A gate-level counter passed on each PDK's standard cell models (run on another machine, since
  this one cannot fetch the PDKs). That run found that a generated symbol left out the cell model
  files, now fixed (chapter 87); that the counter testbench set a width a synthesized netlist
  lacks, now dropped; and that the GF180 models need `FUNCTIONAL` defined, which goes in the
  project's digital defines.
- The desktop app and the web build have not been checked by hand with these designs.
