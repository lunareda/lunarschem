// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in pure-Rust vector stroke font for offscreen raster text rendering.
//!
//! Covers printable ASCII (`0x20..=0x7E`) using packed `(x, y)` coordinates on a `4 × 6`
//! grid (`0..=4` horizontally, `0..=6` vertically in `+y`-down coordinates). Zero external
//! font files or OS font lookups are required, keeping `crates/render` deterministic and
//! `wasm32`-clean.

use ferroschem_core::Point;

const STROKE_BREAK: u8 = 0xFF;

macro_rules! pt {
    ($x:expr, $y:expr) => {
        ((($x as u8) & 0x0F) << 4) | (($y as u8) & 0x0F)
    };
}

/// Return packed stroke polylines for a single character on a `4 × 6` grid.
///
/// Each byte is either `((x << 4) | y)` or `0xFF` (pen-up break between disconnected
/// polylines). Non-ASCII characters fall back to a crisp placeholder box.
#[must_use]
pub const fn glyph_strokes(ch: char) -> &'static [u8] {
    const B: u8 = STROKE_BREAK;
    match ch {
        ' ' => &[],
        '!' => &[pt!(2, 0), pt!(2, 4), B, pt!(2, 5), pt!(2, 6)],
        '"' => &[pt!(1, 0), pt!(1, 2), B, pt!(3, 0), pt!(3, 2)],
        '#' => &[
            pt!(1, 0),
            pt!(1, 6),
            B,
            pt!(3, 0),
            pt!(3, 6),
            B,
            pt!(0, 2),
            pt!(4, 2),
            B,
            pt!(0, 4),
            pt!(4, 4),
        ],
        '$' => &[
            pt!(4, 1),
            pt!(1, 1),
            pt!(0, 2),
            pt!(1, 3),
            pt!(3, 3),
            pt!(4, 4),
            pt!(3, 5),
            pt!(0, 5),
            B,
            pt!(2, 0),
            pt!(2, 6),
        ],
        '%' => &[
            pt!(0, 1),
            pt!(1, 1),
            pt!(1, 2),
            pt!(0, 2),
            pt!(0, 1),
            B,
            pt!(4, 0),
            pt!(0, 6),
            B,
            pt!(3, 4),
            pt!(4, 4),
            pt!(4, 5),
            pt!(3, 5),
            pt!(3, 4),
        ],
        '&' => &[
            pt!(4, 6),
            pt!(0, 2),
            pt!(1, 0),
            pt!(3, 0),
            pt!(3, 2),
            pt!(0, 4),
            pt!(0, 5),
            pt!(1, 6),
            pt!(3, 6),
            pt!(4, 4),
        ],
        '\'' => &[pt!(2, 0), pt!(2, 2)],
        '(' => &[pt!(3, 0), pt!(1, 2), pt!(1, 4), pt!(3, 6)],
        ')' => &[pt!(1, 0), pt!(3, 2), pt!(3, 4), pt!(1, 6)],
        '*' => &[
            pt!(2, 1),
            pt!(2, 5),
            B,
            pt!(0, 2),
            pt!(4, 4),
            B,
            pt!(4, 2),
            pt!(0, 4),
        ],
        '+' => &[pt!(2, 1), pt!(2, 5), B, pt!(0, 3), pt!(4, 3)],
        ',' => &[pt!(2, 5), pt!(1, 6)],
        '-' => &[pt!(0, 3), pt!(4, 3)],
        '.' => &[pt!(2, 5), pt!(2, 6)],
        '/' => &[pt!(0, 6), pt!(4, 0)],
        '0' => &[
            pt!(0, 1),
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
            pt!(0, 1),
            B,
            pt!(0, 5),
            pt!(4, 1),
        ],
        '1' => &[pt!(1, 1), pt!(2, 0), pt!(2, 6), B, pt!(1, 6), pt!(3, 6)],
        '2' => &[
            pt!(0, 1),
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 2),
            pt!(0, 6),
            pt!(4, 6),
        ],
        '3' => &[
            pt!(0, 1),
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 2),
            pt!(3, 3),
            pt!(1, 3),
            B,
            pt!(3, 3),
            pt!(4, 4),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
        ],
        '4' => &[pt!(3, 6), pt!(3, 0), pt!(0, 4), pt!(4, 4)],
        '5' => &[
            pt!(4, 0),
            pt!(0, 0),
            pt!(0, 3),
            pt!(3, 3),
            pt!(4, 4),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
        ],
        '6' => &[
            pt!(3, 0),
            pt!(1, 0),
            pt!(0, 1),
            pt!(0, 5),
            pt!(1, 6),
            pt!(3, 6),
            pt!(4, 5),
            pt!(4, 4),
            pt!(3, 3),
            pt!(0, 3),
        ],
        '7' => &[pt!(0, 0), pt!(4, 0), pt!(1, 6)],
        '8' => &[
            pt!(1, 3),
            pt!(0, 2),
            pt!(0, 1),
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 2),
            pt!(3, 3),
            pt!(1, 3),
            pt!(0, 4),
            pt!(0, 5),
            pt!(1, 6),
            pt!(3, 6),
            pt!(4, 5),
            pt!(4, 4),
            pt!(3, 3),
        ],
        '9' => &[
            pt!(4, 3),
            pt!(1, 3),
            pt!(0, 2),
            pt!(0, 1),
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
        ],
        ':' => &[pt!(2, 2), pt!(2, 3), B, pt!(2, 5), pt!(2, 6)],
        ';' => &[pt!(2, 2), pt!(2, 3), B, pt!(2, 5), pt!(1, 6)],
        '<' => &[pt!(4, 1), pt!(0, 3), pt!(4, 5)],
        '=' => &[pt!(0, 2), pt!(4, 2), B, pt!(0, 4), pt!(4, 4)],
        '>' => &[pt!(0, 1), pt!(4, 3), pt!(0, 5)],
        '?' => &[
            pt!(0, 1),
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 2),
            pt!(2, 4),
            B,
            pt!(2, 5),
            pt!(2, 6),
        ],
        '@' => &[
            pt!(3, 4),
            pt!(1, 4),
            pt!(1, 2),
            pt!(3, 2),
            pt!(3, 4),
            pt!(4, 4),
            pt!(4, 1),
            pt!(3, 0),
            pt!(1, 0),
            pt!(0, 1),
            pt!(0, 5),
            pt!(1, 6),
            pt!(4, 6),
        ],
        'A' => &[
            pt!(0, 6),
            pt!(0, 2),
            pt!(2, 0),
            pt!(4, 2),
            pt!(4, 6),
            B,
            pt!(0, 4),
            pt!(4, 4),
        ],
        'B' => &[
            pt!(0, 6),
            pt!(0, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 2),
            pt!(3, 3),
            pt!(0, 3),
            B,
            pt!(3, 3),
            pt!(4, 4),
            pt!(4, 5),
            pt!(3, 6),
            pt!(0, 6),
        ],
        'C' => &[
            pt!(4, 1),
            pt!(3, 0),
            pt!(1, 0),
            pt!(0, 1),
            pt!(0, 5),
            pt!(1, 6),
            pt!(3, 6),
            pt!(4, 5),
        ],
        'D' => &[
            pt!(0, 6),
            pt!(0, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 5),
            pt!(3, 6),
            pt!(0, 6),
        ],
        'E' => &[
            pt!(4, 0),
            pt!(0, 0),
            pt!(0, 6),
            pt!(4, 6),
            B,
            pt!(0, 3),
            pt!(3, 3),
        ],
        'F' => &[pt!(4, 0), pt!(0, 0), pt!(0, 6), B, pt!(0, 3), pt!(3, 3)],
        'G' => &[
            pt!(4, 1),
            pt!(3, 0),
            pt!(1, 0),
            pt!(0, 1),
            pt!(0, 5),
            pt!(1, 6),
            pt!(3, 6),
            pt!(4, 5),
            pt!(4, 3),
            pt!(2, 3),
        ],
        'H' => &[
            pt!(0, 0),
            pt!(0, 6),
            B,
            pt!(4, 0),
            pt!(4, 6),
            B,
            pt!(0, 3),
            pt!(4, 3),
        ],
        'I' => &[
            pt!(1, 0),
            pt!(3, 0),
            B,
            pt!(2, 0),
            pt!(2, 6),
            B,
            pt!(1, 6),
            pt!(3, 6),
        ],
        'J' => &[pt!(4, 0), pt!(4, 5), pt!(3, 6), pt!(1, 6), pt!(0, 5)],
        'K' => &[pt!(0, 0), pt!(0, 6), B, pt!(4, 0), pt!(0, 3), pt!(4, 6)],
        'L' => &[pt!(0, 0), pt!(0, 6), pt!(4, 6)],
        'M' => &[pt!(0, 6), pt!(0, 0), pt!(2, 3), pt!(4, 0), pt!(4, 6)],
        'N' => &[pt!(0, 6), pt!(0, 0), pt!(4, 6), pt!(4, 0)],
        'O' => &[
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
            pt!(0, 1),
            pt!(1, 0),
        ],
        'P' => &[
            pt!(0, 6),
            pt!(0, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 2),
            pt!(3, 3),
            pt!(0, 3),
        ],
        'Q' => &[
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
            pt!(0, 1),
            pt!(1, 0),
            B,
            pt!(2, 4),
            pt!(4, 6),
        ],
        'R' => &[
            pt!(0, 6),
            pt!(0, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 2),
            pt!(3, 3),
            pt!(0, 3),
            B,
            pt!(2, 3),
            pt!(4, 6),
        ],
        'S' => &[
            pt!(4, 1),
            pt!(3, 0),
            pt!(1, 0),
            pt!(0, 1),
            pt!(0, 2),
            pt!(1, 3),
            pt!(3, 3),
            pt!(4, 4),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
        ],
        'T' => &[pt!(0, 0), pt!(4, 0), B, pt!(2, 0), pt!(2, 6)],
        'U' => &[
            pt!(0, 0),
            pt!(0, 5),
            pt!(1, 6),
            pt!(3, 6),
            pt!(4, 5),
            pt!(4, 0),
        ],
        'V' => &[pt!(0, 0), pt!(2, 6), pt!(4, 0)],
        'W' => &[pt!(0, 0), pt!(1, 6), pt!(2, 3), pt!(3, 6), pt!(4, 0)],
        'X' => &[pt!(0, 0), pt!(4, 6), B, pt!(4, 0), pt!(0, 6)],
        'Y' => &[pt!(0, 0), pt!(2, 3), pt!(4, 0), B, pt!(2, 3), pt!(2, 6)],
        'Z' => &[pt!(0, 0), pt!(4, 0), pt!(0, 6), pt!(4, 6)],
        '[' => &[pt!(3, 0), pt!(1, 0), pt!(1, 6), pt!(3, 6)],
        '\\' => &[pt!(0, 0), pt!(4, 6)],
        ']' => &[pt!(1, 0), pt!(3, 0), pt!(3, 6), pt!(1, 6)],
        '^' => &[pt!(0, 2), pt!(2, 0), pt!(4, 2)],
        '_' => &[pt!(0, 6), pt!(4, 6)],
        '`' => &[pt!(1, 0), pt!(3, 2)],
        'a' => &[
            pt!(1, 2),
            pt!(3, 2),
            pt!(4, 3),
            pt!(4, 6),
            B,
            pt!(4, 4),
            pt!(1, 4),
            pt!(0, 5),
            pt!(1, 6),
            pt!(4, 6),
        ],
        'b' => &[
            pt!(0, 0),
            pt!(0, 6),
            pt!(3, 6),
            pt!(4, 5),
            pt!(4, 3),
            pt!(3, 2),
            pt!(0, 2),
        ],
        'c' => &[
            pt!(4, 2),
            pt!(1, 2),
            pt!(0, 3),
            pt!(0, 5),
            pt!(1, 6),
            pt!(4, 6),
        ],
        'd' => &[
            pt!(4, 0),
            pt!(4, 6),
            pt!(1, 6),
            pt!(0, 5),
            pt!(0, 3),
            pt!(1, 2),
            pt!(4, 2),
        ],
        'e' => &[
            pt!(0, 4),
            pt!(4, 4),
            pt!(4, 3),
            pt!(3, 2),
            pt!(1, 2),
            pt!(0, 3),
            pt!(0, 5),
            pt!(1, 6),
            pt!(4, 6),
        ],
        'f' => &[
            pt!(3, 0),
            pt!(2, 0),
            pt!(1, 1),
            pt!(1, 6),
            B,
            pt!(0, 3),
            pt!(3, 3),
        ],
        'g' => &[
            pt!(4, 2),
            pt!(1, 2),
            pt!(0, 3),
            pt!(0, 4),
            pt!(1, 5),
            pt!(4, 5),
            B,
            pt!(4, 2),
            pt!(4, 6),
            pt!(1, 6),
        ],
        'h' => &[
            pt!(0, 0),
            pt!(0, 6),
            B,
            pt!(0, 2),
            pt!(3, 2),
            pt!(4, 3),
            pt!(4, 6),
        ],
        'i' => &[pt!(2, 0), pt!(2, 1), B, pt!(2, 2), pt!(2, 6)],
        'j' => &[
            pt!(3, 0),
            pt!(3, 1),
            B,
            pt!(3, 2),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
        ],
        'k' => &[pt!(0, 0), pt!(0, 6), B, pt!(3, 2), pt!(0, 4), pt!(4, 6)],
        'l' => &[pt!(2, 0), pt!(2, 5), pt!(3, 6)],
        'm' => &[
            pt!(0, 6),
            pt!(0, 2),
            pt!(2, 2),
            pt!(2, 5),
            B,
            pt!(2, 2),
            pt!(4, 2),
            pt!(4, 6),
        ],
        'n' => &[pt!(0, 6), pt!(0, 2), pt!(3, 2), pt!(4, 3), pt!(4, 6)],
        'o' => &[
            pt!(1, 2),
            pt!(3, 2),
            pt!(4, 3),
            pt!(4, 5),
            pt!(3, 6),
            pt!(1, 6),
            pt!(0, 5),
            pt!(0, 3),
            pt!(1, 2),
        ],
        'p' => &[
            pt!(0, 6),
            pt!(0, 2),
            pt!(3, 2),
            pt!(4, 3),
            pt!(4, 4),
            pt!(3, 5),
            pt!(0, 5),
        ],
        'q' => &[
            pt!(4, 6),
            pt!(4, 2),
            pt!(1, 2),
            pt!(0, 3),
            pt!(0, 4),
            pt!(1, 5),
            pt!(4, 5),
        ],
        'r' => &[
            pt!(0, 6),
            pt!(0, 2),
            B,
            pt!(0, 3),
            pt!(1, 2),
            pt!(3, 2),
            pt!(4, 3),
        ],
        's' => &[
            pt!(4, 2),
            pt!(1, 2),
            pt!(0, 3),
            pt!(1, 4),
            pt!(3, 4),
            pt!(4, 5),
            pt!(3, 6),
            pt!(0, 6),
        ],
        't' => &[
            pt!(1, 0),
            pt!(1, 5),
            pt!(2, 6),
            pt!(4, 6),
            B,
            pt!(0, 2),
            pt!(3, 2),
        ],
        'u' => &[pt!(0, 2), pt!(0, 5), pt!(1, 6), pt!(4, 6), pt!(4, 2)],
        'v' => &[pt!(0, 2), pt!(2, 6), pt!(4, 2)],
        'w' => &[pt!(0, 2), pt!(1, 6), pt!(2, 4), pt!(3, 6), pt!(4, 2)],
        'x' => &[pt!(0, 2), pt!(4, 6), B, pt!(4, 2), pt!(0, 6)],
        'y' => &[pt!(0, 2), pt!(2, 5), B, pt!(4, 2), pt!(1, 6)],
        'z' => &[pt!(0, 2), pt!(4, 2), pt!(0, 6), pt!(4, 6)],
        '{' => &[
            pt!(3, 0),
            pt!(2, 1),
            pt!(2, 2),
            pt!(1, 3),
            pt!(2, 4),
            pt!(2, 5),
            pt!(3, 6),
        ],
        '|' => &[pt!(2, 0), pt!(2, 6)],
        '}' => &[
            pt!(1, 0),
            pt!(2, 1),
            pt!(2, 2),
            pt!(3, 3),
            pt!(2, 4),
            pt!(2, 5),
            pt!(1, 6),
        ],
        '~' => &[pt!(0, 3), pt!(1, 2), pt!(3, 4), pt!(4, 3)],
        '—' => &[pt!(0, 3), pt!(4, 3)],
        '–' => &[pt!(0, 3), pt!(3, 3)],
        '•' => &[pt!(1, 3), pt!(2, 2), pt!(3, 3), pt!(2, 4), pt!(1, 3)],
        '·' => &[pt!(2, 2), pt!(2, 4)],
        '…' => &[
            pt!(0, 5),
            pt!(0, 6),
            B,
            pt!(2, 5),
            pt!(2, 6),
            B,
            pt!(4, 5),
            pt!(4, 6),
        ],
        '°' => &[pt!(1, 0), pt!(3, 0), pt!(3, 2), pt!(1, 2), pt!(1, 0)],
        '±' => &[
            pt!(2, 0),
            pt!(2, 4),
            B,
            pt!(0, 2),
            pt!(4, 2),
            B,
            pt!(0, 5),
            pt!(4, 5),
        ],
        'µ' | 'μ' => &[
            pt!(0, 2),
            pt!(0, 6),
            B,
            pt!(0, 4),
            pt!(1, 5),
            pt!(3, 5),
            pt!(3, 2),
            B,
            pt!(3, 5),
            pt!(4, 5),
        ],
        'Ω' => &[
            pt!(0, 6),
            pt!(1, 6),
            pt!(1, 5),
            pt!(0, 4),
            pt!(0, 1),
            pt!(1, 0),
            pt!(3, 0),
            pt!(4, 1),
            pt!(4, 4),
            pt!(3, 5),
            pt!(3, 6),
            pt!(4, 6),
        ],
        _ => &[pt!(0, 1), pt!(4, 1), pt!(4, 5), pt!(0, 5), pt!(0, 1)],
    }
}

/// Measure the maximum horizontal width (in world units) of `text` at `font_size`.
#[must_use]
pub fn measure_text_width(text: &str, font_size: f64) -> f64 {
    let char_advance = font_size * 0.62;
    let max_chars = text
        .split('\n')
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    if max_chars == 0 {
        0.0
    } else {
        (max_chars as f64) * char_advance
    }
}

/// Measure the total vertical height (in world units) of `text` at `font_size`.
#[must_use]
pub fn measure_text_height(text: &str, font_size: f64) -> f64 {
    let lines = text.split('\n').count().max(1) as f64;
    font_size * (1.0 + (lines - 1.0) * 1.45)
}

/// Compute xschem's readable text orientation (`Deg0` or `Deg270` — never upside-down)
/// and local `(shift_x, shift_y)` anchor offset given text block `(width, height)`.
#[must_use]
pub const fn readable_text_layout(
    rot: ferroschem_core::Rotation,
    flip: bool,
    width: f64,
    height: f64,
) -> (ferroschem_core::Rotation, f64, f64) {
    use ferroschem_core::Rotation;
    let is_odd = matches!(rot, Rotation::Deg90 | Rotation::Deg270);
    let display_rot = if is_odd {
        Rotation::Deg270
    } else {
        Rotation::Deg0
    };
    let shift_x_flag = (rot.quarter_turns() >= 2) ^ is_odd ^ flip;
    let shift_y_flag = matches!(rot, Rotation::Deg90 | Rotation::Deg180);
    let shift_x = if shift_x_flag { -width } else { 0.0 };
    let shift_y = if shift_y_flag { -height } else { 0.0 };
    (display_rot, shift_x, shift_y)
}

/// Emit local-space `(a, b)` stroke segments for multi-line `text` scaled to `font_size`.
pub fn layout_text_segments(text: &str, font_size: f64, mut emit: impl FnMut(Point, Point)) {
    if !font_size.is_finite() || font_size <= 0.0 {
        return;
    }
    let glyph_w = font_size * 0.48;
    let char_advance = font_size * 0.62;
    let line_advance = font_size * 1.45;

    for (line_idx, line) in text.split('\n').enumerate() {
        let base_y = (line_idx as f64) * line_advance;
        for (col_idx, ch) in line.chars().enumerate() {
            let base_x = (col_idx as f64) * char_advance;
            let mut prev: Option<Point> = None;
            for &packed in glyph_strokes(ch) {
                if packed == STROKE_BREAK {
                    prev = None;
                    continue;
                }
                let gx = f64::from(packed >> 4) / 4.0;
                let gy = f64::from(packed & 0x0F) / 6.0;
                let curr = Point::new(base_x + gx * glyph_w, base_y + gy * font_size);
                if let Some(p) = prev {
                    emit(p, curr);
                }
                prev = Some(curr);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
