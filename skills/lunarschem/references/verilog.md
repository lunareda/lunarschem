# Verilog and VHDL

The sources belong to the workspace. `lunarschem.toml` says which files they are:

```toml
[digital]
sources = ["rtl/*.v", "tb/*.v"]
```

## Write and test a module

1. Write the files with your own file tools, or with `run_command {"id": "hdl.source.edit", "params": {"path": "rtl/pdm.v",
   "text": "..."}}`. The second keeps them in memory: `save_file {"path": "rtl/pdm.v"}` writes one.
2. `run_command {"id": "hdl.sources.list"}` shows the modules and testbenches it found. A testbench is a module without ports.
3. `run_command {"id": "hdl.lint"}` checks the code.
4. `hdl_test_run {}` runs every testbench. A test fails when it calls `$error` or `$fatal`, so **a testbench must check its
   results itself**; one that only prints always passes. End it with `$finish`.

```verilog
if (ones != 50) $error("%0d ones in 160 clocks, not 50", ones);
$finish;
```

`run_command {"id": "hdl.sim.run", "params": {"testbench": "tb_pdm"}}` runs one and loads its waves.
`sim_plot_render` draws analog signals only.

## Put a module into a schematic

1. `run_command {"id": "hdl.symbol.generate", "params": {"module": "pdm"}}` makes `pdm.lsym`. It is written with the next
   `save_file` of a schematic.
2. Place `pdm.lsym` and wire it as any part. Wire a bus pin by its number, as `doc_instances` lists it: `U1:3`.
3. A bus takes a list of nets as its name, highest bit first. A `lab_pin` with `lab` `"0,VDD,0,VDD"` on a pin `level[3:0]` sets
   it to 5.
4. `sim_run`. The analog and the digital part run together, and converters are put between them. `digital_blocks` in the
   answer shows that the module took part; when it is empty, the symbol was not found.

Give the clock as a `PULSE` source and hold the reset at the start: `PULSE(0 1.8 12n 0.1n)` rises once, at 12 ns.

**Check the block's output against its own test.** With ngspice 43 or older, a block built with Verilator reads a bus wrong
without any message: only single bits arrive right. `lunarschem-cli doctor` shows which ngspice and simulators are used, and
which of them can run inside a schematic. LunarSchem's own ngspice is new enough.

## A layout from Verilog

`run_command {"id": "hdl.layout.status"}` says whether this computer can do it; it needs LibreLane. Then `hdl.layout.run` with
`top`, and `hdl.layout.report` for the result: timing, area, DRC and LVS. It can take minutes.
