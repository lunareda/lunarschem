# xschem generator scripts

`tier.tcl` and `res.tcl` are copied unchanged from xschem's `xschem_library/generators/`
(Stefan Frederik Schippers, GPL-2.0-or-later). The Tcl runtime test in
`crates/script/src/exec/runtime.rs` runs them, so a fresh clone can run that test without the
gitignored `reference/xschem` checkout. See `ATTRIBUTION.md`.
