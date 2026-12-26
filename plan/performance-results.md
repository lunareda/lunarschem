# Performance results

What was measured, on what, and what was not. Mac with Apple silicon, 30 cores, ngspice 47, the PDKs in
`$PDK_ROOT`. Numbers come from runs, not estimates.

| Date | What | Before | After | Results compared |
|---|---|---|---|---|
| 2026-12-25 | Six corners of an example, command line | 55.1 s | 11.2 s | identical |
| 2026-12-26 | 47 sky130 example testbenches, only the used device definitions | 579 s | 151 s | identical |
| 2026-12-26 | `lunarschem-cli test`, 2 testbenches x 7 corners (bandgap-reference) | 8.4 s | 2.7 s | `--json` output identical |

## Not measured
- The Corners panel of the desktop app uses the same side-by-side runs; its time was not measured apart.
