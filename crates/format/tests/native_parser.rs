// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_format::native::parser` through the public API.

use ferroschem_core::{LayerRole, PinDirection, Point};
use ferroschem_format::native::parser::{parse_document, parse_symbol, parse_symbol_with_limits};
use ferroschem_format::{FormatError, ParseLimits};

#[test]
fn parses_handwritten_fsym_preview() -> Result<(), FormatError> {
    let fsym = r#"
(ferroschem_sym (version 1)
  (prop "type" "resistor")
  (prop "format" "@name @pinlist @value m=@m")
  (pin "P" (dir inout) (at 0 -30) (size 5 5) (prop "pinnumber" "1"))
  (pin "M" (dir inout) (at 0 30)  (size 5 5) (prop "pinnumber" "2"))
  (line (layer symbol_body) (from 0 20) (to 0 30))
)
"#;

    let sym = parse_symbol(fsym)?;
    assert_eq!(sym.props.get("type"), Some("resistor"));
    assert_eq!(sym.pins.len(), 2);
    assert_eq!(sym.pins[0].name, "P");
    assert_eq!(sym.pins[0].dir, PinDirection::InOut);
    assert_eq!(sym.pins[0].pos, Point::new(0.0, -30.0));
    assert_eq!(sym.pins[0].props.get("pinnumber"), Some("1"));
    assert_eq!(sym.graphics.lines.len(), 1);
    assert_eq!(sym.graphics.lines[0].layer, LayerRole::SymbolBody);
    Ok(())
}

#[test]
fn rejects_malformed_or_unsupported_native_documents() {
    assert!(matches!(
        parse_document("(ferroschem_sym (version 2))"),
        Err(FormatError::Unsupported(_))
    ));
    assert!(matches!(
        parse_document("(unknown_root (version 1))"),
        Err(FormatError::Syntax(_))
    ));
    assert!(matches!(
        parse_symbol("(ferroschem_sym (version 1) (pin \"P\"))"),
        Err(FormatError::Syntax(_))
    ));
    assert!(matches!(
        parse_symbol("(ferroschem_sym (line (from 0 NaN) (to 1 1)))"),
        Err(FormatError::Syntax(_))
    ));
    // xschem files hold polygons of one point, so a drawing with one must open again.
    let dot = parse_symbol("(ferroschem_sym (polygon (pts (pt 0 0))))")
        .map(|sym| (ferroschem_format::native::write_symbol(&sym), sym));
    assert!(dot.is_ok_and(|(text, sym)| parse_symbol(&text) == Ok(sym)));

    let tight_poly = ParseLimits {
        max_polygon_points: 2,
        ..ParseLimits::DEFAULT
    };
    assert!(matches!(
        parse_symbol_with_limits(
            "(ferroschem_sym (polygon (pts (pt 0 0) (pt 1 1) (pt 2 2))))",
            &tight_poly
        ),
        Err(FormatError::InputTooLarge { .. })
    ));
}
