# PDK checks in CI

`pdk_checks.py` runs `lunarschem-cli` on real designs with the open PDKs and checks every result. It
uses only the Python standard library.

| Workflow | When | What |
|---|---|---|
| `pdk-smoke.yml` | every push and pull request | Sky130 `icell`: netlist, simulation, DRC with Magic and LVS with Magic and Netgen, each with a planted fault |
| `pdk-full.yml` | nightly at 02:00 India time, by hand, and on pull requests into `main` | 32 checks on Sky130, GF180MCU and IHP SG13G2 (below) |

The full suite covers:

- every example schematic of each PDK netlisted, in the default mode and with `--strict`;
- LVS with Magic and Netgen on 8 Sky130 and 4 IHP blocks of the M11 stress test (`row15x` must stay a
  mismatch, as in the design);
- LVS with the PDKs' KLayout decks: the GF180 bandgap, Sky130 `icell` and IHP `comparator`;
- DRC with Magic and with the KLayout decks on one cell of each PDK;
- extraction of Sky130 `ringosc` and IHP `comparator`;
- simulation of three Sky130 and three IHP testbenches. Every value must be a finite number.

A planted fault must be found: for DRC a metal 1 square below the minimum size, for LVS a transistor
left out of the schematic or made twice as wide. The designs are fetched at the commits used in
the M11 stress test.

The tools are built or fetched by `.github/actions/pdk-setup`: ngspice 44.2, Magic 8.3.709 and
Netgen 1.5.334 from source, KLayout 0.30.14, OpenVAF-Reloaded, and the PDKs through `ciel` at the
open_pdks and IHP commits of M11. The IHP device models are compiled from their Verilog-A source.
Tools, PDKs, designs and the release build are cached, so a warm run takes about 4 minutes for the
smoke test and 12 for the full suite.

Each run uploads `summary.md`, `results.json` and one log per command as an artifact. A check that
fails for a known reason can be given `known="..."` in `full_cases()`: it is then marked in the
summary and does not fail the run.

To run it locally, with the tools on `PATH` and the PDKs under `PDK_ROOT`:

```sh
cargo build --release -p lunarschem-cli
LUNARSCHEM_CLI=target/release/lunarschem-cli python3 scripts/pdk-checks/pdk_checks.py --suite smoke
python3 scripts/pdk-checks/pdk_checks.py --suite full --only "IHP"
```

## Testbench results against xschem

`parity.py` simulates every testbench the three PDKs ship, and the example projects, with
`lunarschem-cli` and with xschem and ngspice, and fails when one does worse than
`parity-baseline.json` records. After a change that is meant to move a result, run it with
`--update` and review the difference in the baseline.

## Every cell of the PDKs

`cells.py` runs DRC, extraction and LVS on every cell of the installed PDKs and counts the results.
It takes over an hour, so it is not part of `cargo xtask verify`; run it before updating the docs
page `reference/pdk-compatibility`.
A cell whose shapes its `.mag` file does not hold is checked from the GDSII file instead.
`cells.py --compare-gds 200` checks 200 cells of each PDK from both files and lists where they disagree.
`direct.py <the --out folder>` runs Magic, KLayout and Netgen on those cells without LunarSchem and lists
where the two disagree.

`cargo xtask verify` runs everything in one go: the code checks, the browser build, this comparison
and the full suite above. `--quick` leaves the PDKs out.
