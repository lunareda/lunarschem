// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_format::native::parser` through the public API.

use lunarschem_core::{LayerRole, PinDirection, Point};
use lunarschem_format::native::parser::{parse_document, parse_symbol, parse_symbol_with_limits};
use lunarschem_format::{FormatError, ParseLimits};

#[test]
fn parses_handwritten_lsym_preview() -> Result<(), FormatError> {
    let lsym = r#"
(lunarschem_sym (version 1)
  (prop "type" "resistor")
  (prop "format" "@name @pinlist @value m=@m")
  (pin "P" (dir inout) (at 0 -30) (size 5 5) (prop "pinnumber" "1"))
  (pin "M" (dir inout) (at 0 30)  (size 5 5) (prop "pinnumber" "2"))
  (line (layer symbol_body) (from 0 20) (to 0 30))
)
"#;

    let sym = parse_symbol(lsym)?;
    assert_eq!(sym.props.get("type"), Some("resistor"));
    assert_eq!(sym.pins.len(), 2);
    assert_eq!(sym.pins[0].name, "P");
    assert_eq!(sym.pins[0].dir, PinDirection::InOut);
    assert_eq!(sym.pins[0].pos, Point::new(0.0, -30.0));
    assert_eq!(sym.pins[0].props.get("pinnumber"), Some("1"));
    assert_eq!(sym.graphics.lines.len(), 1);
    assert_eq!(sym.graphics.lines[0].layer, LayerRole::SymbolBody);

    // The same file saved by FerroSchem still opens, and is written with the new head.
    let old = parse_symbol(&lsym.replace("lunarschem_sym", "ferroschem_sym"))?;
    assert_eq!(old, sym);
    assert!(parse_document("(ferroschem_sch (version 1))").is_ok());
    assert!(lunarschem_format::native::writer::write_symbol(&old).starts_with("(lunarschem_sym"));
    Ok(())
}

#[test]
fn rejects_malformed_or_unsupported_native_documents() {
    assert!(matches!(
        parse_document("(lunarschem_sym (version 2))"),
        Err(FormatError::Unsupported(_))
    ));
    assert!(matches!(
        parse_document("(unknown_root (version 1))"),
        Err(FormatError::Syntax(_))
    ));
    assert!(matches!(
        parse_symbol("(lunarschem_sym (version 1) (pin \"P\"))"),
        Err(FormatError::Syntax(_))
    ));
    assert!(matches!(
        parse_symbol("(lunarschem_sym (line (from 0 NaN) (to 1 1)))"),
        Err(FormatError::Syntax(_))
    ));
    // xschem files hold polygons of one point, so a drawing with one must open again.
    let dot = parse_symbol("(lunarschem_sym (polygon (pts (pt 0 0))))")
        .map(|sym| (lunarschem_format::native::write_symbol(&sym), sym));
    assert!(dot.is_ok_and(|(text, sym)| parse_symbol(&text) == Ok(sym)));

    let tight_poly = ParseLimits {
        max_polygon_points: 2,
        ..ParseLimits::DEFAULT
    };
    assert!(matches!(
        parse_symbol_with_limits(
            "(lunarschem_sym (polygon (pts (pt 0 0) (pt 1 1) (pt 2 2))))",
            &tight_poly
        ),
        Err(FormatError::InputTooLarge { .. })
    ));
}
