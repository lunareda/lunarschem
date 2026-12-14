# HDL test designs

Small designs from the phase 0 tool check (see `plan/digital-sim.md` on the `plan/digital-sim` branch), kept so the header readers,
the diagnostics reader and, later, the runners are tested on the same files.

- `counter.v`, `counter.vhd`: a 4-bit synchronous counter with clock, reset and enable.
- `tb_counter.v`, `tb_counter.vhd`: testbenches that release reset at 12 ns and stop after ten
  rising clock edges; the count is then 10.
  `tb_counter.v` uses the counter's default width, so it also drives a gate-level netlist of
  the counter, which has no `WIDTH` parameter.
- `cosim_counter.cir`: ngspice deck that drives the Verilog counter through `adc_bridge`, runs it
  with `d_cosim`, turns the count back into voltages with `dac_bridge`, and writes the digital
  nodes with `eprvcd`. Build the shared library first:
  - Verilator: `ngspice -b <ngspice scripts>/vlnggen counter.v`, then run the deck as it is.
  - Icarus Verilog (needs `libvvp` and ngspice 43 or later): `iverilog -o counter counter.v`
    with a `` `timescale `` line added, then set `simulation="ivlng" sim_args=["counter"]`.
  The converter uses one threshold (`in_low = in_high`), so a slow edge does not pass through
  an unknown value, which a four-valued simulator would count as a second edge.
- `icarus.log`, `verilator.log`, `ghdl.log`: error, warning and report lines captured from
  Icarus Verilog 12.0, Verilator 5.020 and GHDL 4.1 on Ubuntu 24.04.
