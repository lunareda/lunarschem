// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_core::props` through the public API.

use ferroschem_core::props::{Properties, parse_template_props};

#[test]
fn properties_preserve_insertion_order_and_update_in_place() {
    let mut props = Properties::new();
    props.set("name", "M1");
    props.set("W", "10u");
    props.set("L", "0.18u");
    props.set("nf", "1");

    // Updating "W" in place must not move it to the end.
    props.set("W", "20u");

    let pairs: Vec<(&str, &str)> = props.iter().collect();
    assert_eq!(
        pairs,
        vec![("name", "M1"), ("W", "20u"), ("L", "0.18u"), ("nf", "1")]
    );
    assert_eq!(props.remove("L"), Some("0.18u".into()));
    assert_eq!(props.len(), 3);
}

#[test]
fn parses_template_props_with_newlines_and_quotes() {
    let props = parse_template_props(
        "name=l1 model= dac_buff empty=\nname=l2 author=\"Stefan Schippers\"\nvalue=\"6.386\n+ TC1=0.1\"",
    );
    assert_eq!(props.get("name"), Some("l1"));
    assert_eq!(props.get("model"), Some("dac_buff"));
    assert_eq!(props.get("empty"), Some(""));
    assert_eq!(props.get("author"), Some("Stefan Schippers"));
    assert_eq!(props.get("value"), Some("6.386\n+ TC1=0.1"));
}
