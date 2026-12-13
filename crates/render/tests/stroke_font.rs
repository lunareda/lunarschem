// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_render::stroke_font` through the public API.

use ferroschem_render::stroke_font::{
    glyph_strokes, layout_text_segments, measure_text_height, measure_text_width,
};

#[test]
fn covers_printable_ascii_and_handles_unicode_fallback_without_panicking() {
    for code in 0x20_u8..=0x7E_u8 {
        let ch = char::from(code);
        let strokes = glyph_strokes(ch);
        if ch == ' ' {
            assert!(strokes.is_empty());
        } else {
            assert!(!strokes.is_empty(), "missing glyph strokes for {ch:?}");
        }
    }
    assert!(!glyph_strokes('Ω').is_empty());
}

#[test]
fn layouts_multiline_text_and_measures_width() {
    let mut segments = Vec::new();
    layout_text_segments("R1\n1k", 10.0, |a, b| segments.push((a, b)));
    assert!(!segments.is_empty());
    assert!(segments.iter().any(|(a, _)| a.y >= 14.5));
    assert!((measure_text_height("R1\n1k", 10.0) - 24.5).abs() < 1e-9);
    assert!((measure_text_width("R1\n100k", 10.0) - 4.0 * 6.2).abs() < 1e-9);
    assert_eq!(glyph_strokes('•').len(), 5);
    assert_eq!(glyph_strokes('—').len(), 2);
    assert!(glyph_strokes('Ω').len() > 5);
}
