# Digital waveform fixtures

`counter.vcd` and `counter.fst` are one run of `counter.v` under Icarus Verilog 12, copied from
LunarWave's `fixtures/digital/` (where `make.sh` regenerates them). The `wave.load` test reads both
and checks that they give the same digital groups.

`no_signals.fst` is a run of a testbench without a signal, under Icarus Verilog 13.
