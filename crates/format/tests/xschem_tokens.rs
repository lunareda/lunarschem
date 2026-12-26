// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_format::xschem::tokens` through the public API.

use lunarschem_format::FormatError;
use lunarschem_format::xschem::tokens::{
    format_properties, parse_properties, read_braced_string, write_braced_string,
};

#[test]
fn braced_string_round_trips_simple_and_escaped_text() -> Result<(), FormatError> {
    let (parsed, rest) = read_braced_string("  {name=R1 value=1k} trailing")?;
    assert_eq!(parsed, "name=R1 value=1k");
    assert_eq!(rest, " trailing");

    let complex = "tcleval(puts {hello \\ world})";
    let encoded = write_braced_string(complex);
    assert_eq!(encoded, r"{tcleval(puts \{hello \\ world\})}");
    let (decoded, rest) = read_braced_string(&encoded)?;
    assert_eq!(decoded, complex);
    assert_eq!(rest, "");
    Ok(())
}

#[test]
fn braced_string_rejects_missing_or_unclosed_braces() {
    assert!(read_braced_string("no braces here").is_err());
    assert!(read_braced_string("{unterminated").is_err());
    assert!(read_braced_string(r"{escaped end \}").is_err());
}

#[test]
fn properties_parse_res_sym_header_and_pin_attributes() -> Result<(), FormatError> {
    let k_block = "type=resistor\nformat=\"@name @pinlist @value m=@m\"\ntemplate=\"name=R1\nvalue=1k\nfootprint=1206\ndevice=resistor\nm=1\"";
    let props = parse_properties(k_block)?;

    assert_eq!(props.get("type"), Some("resistor"));
    assert_eq!(props.get("format"), Some("@name @pinlist @value m=@m"));
    assert_eq!(
        props.get("template"),
        Some("name=R1\nvalue=1k\nfootprint=1206\ndevice=resistor\nm=1")
    );

    let pin_block = "name=P dir=inout propag=1 pinnumber=1 goto=1";
    let pin_props = parse_properties(pin_block)?;
    assert_eq!(format_properties(&pin_props), pin_block);
    Ok(())
}

#[test]
fn properties_preserve_insertion_order_when_updated() -> Result<(), FormatError> {
    let mut props = parse_properties("name=R1 value=1k m=1")?;
    props.set("value", "4.7k");
    props.set("desc", "pull up");

    assert_eq!(
        format_properties(&props),
        r#"name=R1 value=4.7k m=1 desc="pull up""#
    );
    Ok(())
}

#[test]
fn properties_reject_unclosed_quotes() {
    assert!(parse_properties("name=\"unclosed").is_err());
}

#[test]
fn properties_ignore_stray_bare_quote_token_matching_xschem() -> Result<(), FormatError> {
    let props = parse_properties("name=Simulator\nvalue=\"\n.op\n\"\n\"")?;
    assert_eq!(props.get("name"), Some("Simulator"));
    assert_eq!(props.get("value"), Some("\n.op\n"));
    assert!(parse_properties("name=\"unclosed").is_err());
    Ok(())
}
