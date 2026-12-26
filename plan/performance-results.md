# Performance results

What was measured, on what, and what was not. Mac with Apple silicon, 30 cores, ngspice 47, the PDKs in
`$PDK_ROOT`. Numbers come from runs, not estimates.

| Date | What | Before | After | Results compared |
|---|---|---|---|---|
| 2026-12-25 | Six corners of an example, command line | 55.1 s | 11.2 s | identical |
| 2026-12-26 | 47 sky130 example testbenches, only the used device definitions | 579 s | 151 s | identical |
| 2026-12-26 | `lunarschem-cli test`, 2 testbenches x 7 corners (bandgap-reference) | 8.4 s | 2.7 s | `--json` output identical |
| 2026-12-27 | Desktop app, corner sweep and layout comparison: first curves | when the first run ended | while it runs | checked on screen and in a test |
| 2026-12-27 | Browser simulator, SKY130 one-transistor DC sweep, only the used definitions | 1.7 s | 0.11 s | result bytes identical; main thread blocked 0.1 s at most for the whole start of the run |

## Measured, nothing changed
- **LVS extraction without coupling capacitance:** Magic's time on an IHP memory macro falls from 7.8 s to 0.5 s,
  but the netlist leaves 6 nets unconnected that a full extraction connects. Not used: the result would be wrong.
- **KLayout DRC threads** (sky130 1 KiB SRAM): 23 s with 4 threads, 25 s with 16.
- **Our own time around Magic** (DRC of a standard cell): 0.17 of 0.18 s is Magic.
- **Loading results:** a 460 MB `.raw` file (201 signals, 300,000 points) is read in 0.2 s.
- **ngspice threads:** neither the shipped ngspice nor Homebrew's is built with OpenMP, so a thread count changes nothing.
- **Verilator** builds already run in parallel (`-j`).

## Not measured
- The Corners panel of the desktop app uses the same side-by-side runs; its time was not measured apart.
