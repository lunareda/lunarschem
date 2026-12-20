// SPDX-License-Identifier: GPL-3.0-or-later
//! Text size in world units: xschem text scales to a font height, and the stroke font's fixed
//! advance gives the width. The renderer and symbol views measure text the same way.

/// Convert xschem text `(xscale, yscale)` into world-space font height.
#[must_use]
pub fn text_font_size(xscale: f64, yscale: f64) -> f64 {
    let scale = xscale.abs().max(yscale.abs());
    if scale.is_finite() && scale > 0.0 {
        (scale * 36.0).clamp(3.0, 200.0)
    } else {
        8.0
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
