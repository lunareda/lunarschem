// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_sim::raw::*;
#[allow(unused_imports)]
use ferroschem_sim::*;

#[test]
fn a_damaged_file_reaches_the_engine_as_a_sim_error() {
    assert!(matches!(parse_raw_bytes(b""), Err(SimError::RawParse(_))));
    assert!(matches!(
        parse_raw_bytes(b"Title: t\nPlotname: p\nFlags: real\nNo. Variables: 1\nNo. Points: 1\nVariables:\n\t0\ttime\ttime\nValues:\n"),
        Err(SimError::RawParse(_))
    ));
    let opts = RawLoadOptions {
        max_bytes: 4,
        ..RawLoadOptions::in_memory()
    };
    assert!(matches!(
        parse_raw_bytes_with_options(b"Title: too long", &opts),
        Err(SimError::RawParse(_) | SimError::LimitExceeded(_))
    ));
}
