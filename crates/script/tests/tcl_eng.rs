// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_script::tcl::eng` through the public API.

#![cfg(feature = "compat-xschem")]

use lunarschem_script::eng::{format_sig_figs, from_eng};
use lunarschem_script::tcl::eng::{ev, ev0, ev7, to_eng};

#[test]
fn parses_engineering_suffixes_matching_xschem() {
    assert_eq!(from_eng("2.5meg"), Ok(2.5e6));
    assert_eq!(from_eng("10k"), Ok(1e4));
    assert_eq!(from_eng("0.15u"), Ok(1.5e-7));
    assert_eq!(from_eng("-4.7m"), Ok(-4.7e-3));
    let Ok(val) = from_eng("1.5f") else {
        assert_eq!(from_eng("1.5f"), Ok(1.5e-15));
        return;
    };
    assert!((val - 1.5e-15).abs() < 1e-29);
    assert_eq!(from_eng("42"), Ok(42.0));
    assert!(from_eng("abc").is_err());
}

#[test]
fn formats_to_eng_and_ev_variants_with_symbolic_fallbacks() {
    assert_eq!(to_eng("0.25", 4), "0.25");
    assert_eq!(to_eng("0.05", 4), "50m");
    assert_eq!(to_eng("1.5e-15", 4), "1.5f");
    assert_eq!(to_eng("0.125 * 10 / 2 / 1", 4), "0.625");
    assert_eq!(to_eng("0.0", 4), "0");

    assert_eq!(ev("2 * W_N", 4), "2 * W_N");
    assert_eq!(ev0("2 * W_N", 4), "0");
    assert_eq!(ev7("1.0 / 3.0"), "0.3333333");
    assert_eq!(format_sig_figs(9.9999, 4), "10");
    assert_eq!(format_sig_figs(1.23e-6, 4), "1.23e-06");
}
