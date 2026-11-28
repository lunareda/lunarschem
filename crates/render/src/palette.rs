// SPDX-License-Identifier: GPL-3.0-or-later
//! Semantic canvas color palettes ([`LayerPalette`], [`PalettePreset`], [`Color`])
//! decoupled from UI chrome themes.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use ferroschem_core::LayerRole;

/// 8-bit sRGBA color used by [`LayerPalette`] and [`crate::Scene2d`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// Construct an opaque RGB color (`a = 255`).
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Construct an RGBA color with explicit alpha (`0..=255`).
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Return a copy of this color with alpha replaced by `a`.
    #[must_use]
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Format as lowercase `#rrggbb` hex string for SVG attributes.
    #[must_use]
    pub fn to_svg_hex(self) -> String {
        let mut out = String::with_capacity(7);
        let _ = write!(out, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b);
        out
    }

    /// Return normalized alpha in `0.0..=1.0`.
    #[must_use]
    pub fn alpha_f64(self) -> f64 {
        f64::from(self.a) / 255.0
    }
}

/// Built-in schematic canvas color presets, independent of UI chrome themes (ADR 0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PalettePreset {
    #[default]
    DarkIc,
    LightCad,
    Paper,
}

impl PalettePreset {
    /// Parse a preset name (case-insensitive, accepting underscores or hyphens).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("dark_ic") || name.eq_ignore_ascii_case("dark-ic") {
            Some(Self::DarkIc)
        } else if name.eq_ignore_ascii_case("light_cad") || name.eq_ignore_ascii_case("light-cad") {
            Some(Self::LightCad)
        } else if name.eq_ignore_ascii_case("paper") {
            Some(Self::Paper)
        } else {
            None
        }
    }

    /// Return the canonical snake_case identifier for this preset.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DarkIc => "dark_ic",
            Self::LightCad => "light_cad",
            Self::Paper => "paper",
        }
    }
}

/// Maps semantic [`LayerRole`] values to canvas colors and base stroke widths.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerPalette {
    pub preset: PalettePreset,
    pub background: Color,
    pub grid: Color,
    pub wire: Color,
    pub symbol_body: Color,
    pub pin: Color,
    pub text: Color,
    pub pin_annotation: Color,
    pub net_annotation: Color,
    pub sim_annotation: Color,
    pub custom_colors: [Color; 6],
    pub default_stroke_width: f64,
    pub wire_stroke_width: f64,
    pub pin_stroke_width: f64,
}

impl Default for LayerPalette {
    fn default() -> Self {
        Self::from_preset(PalettePreset::DarkIc)
    }
}

impl LayerPalette {
    /// Construct a palette for the given [`PalettePreset`].
    #[must_use]
    pub const fn from_preset(preset: PalettePreset) -> Self {
        match preset {
            PalettePreset::DarkIc => Self {
                preset,
                background: Color::rgb(0x12, 0x16, 0x1c),
                grid: Color::rgb(0x25, 0x2c, 0x38),
                wire: Color::rgb(0x4c, 0xc9, 0xf0),
                symbol_body: Color::rgb(0x7e, 0xe7, 0x87),
                pin: Color::rgb(0xff, 0x6b, 0x6b),
                text: Color::rgb(0xe6, 0xed, 0xf3),
                pin_annotation: Color::rgb(0xd2, 0xa8, 0xff),
                net_annotation: Color::rgb(0x79, 0xc0, 0xff),
                sim_annotation: Color::rgb(0xf2, 0xcc, 0x60),
                custom_colors: [
                    Color::rgb(0x94, 0xa3, 0xb8),
                    Color::rgb(0x38, 0xbd, 0xf8),
                    Color::rgb(0xf4, 0x72, 0xb6),
                    Color::rgb(0xa3, 0xe6, 0x35),
                    Color::rgb(0xfb, 0x92, 0x3c),
                    Color::rgb(0xc0, 0x84, 0xfc),
                ],
                default_stroke_width: 1.5,
                wire_stroke_width: 1.8,
                pin_stroke_width: 1.2,
            },
            PalettePreset::LightCad => Self {
                preset,
                background: Color::rgb(0xf8, 0xfa, 0xfc),
                grid: Color::rgb(0xdb, 0xe2, 0xea),
                wire: Color::rgb(0x03, 0x69, 0xa1),
                symbol_body: Color::rgb(0x15, 0x80, 0x3d),
                pin: Color::rgb(0xdc, 0x26, 0x26),
                text: Color::rgb(0x0f, 0x17, 0x2a),
                pin_annotation: Color::rgb(0x7e, 0x22, 0xce),
                net_annotation: Color::rgb(0x0f, 0x76, 0x6e),
                sim_annotation: Color::rgb(0xb4, 0x53, 0x09),
                custom_colors: [
                    Color::rgb(0x47, 0x55, 0x69),
                    Color::rgb(0x02, 0x84, 0xc7),
                    Color::rgb(0xdb, 0x27, 0x77),
                    Color::rgb(0x4d, 0x7c, 0x0f),
                    Color::rgb(0xea, 0x58, 0x0c),
                    Color::rgb(0x7c, 0x3a, 0xed),
                ],
                default_stroke_width: 1.5,
                wire_stroke_width: 1.8,
                pin_stroke_width: 1.2,
            },
            PalettePreset::Paper => Self {
                preset,
                background: Color::rgb(0xff, 0xff, 0xff),
                grid: Color::rgb(0xe5, 0xe7, 0xeb),
                wire: Color::rgb(0x11, 0x18, 0x27),
                symbol_body: Color::rgb(0x11, 0x18, 0x27),
                pin: Color::rgb(0xb9, 0x1c, 0x1c),
                text: Color::rgb(0x00, 0x00, 0x00),
                pin_annotation: Color::rgb(0x37, 0x41, 0x51),
                net_annotation: Color::rgb(0x1f, 0x29, 0x37),
                sim_annotation: Color::rgb(0x4b, 0x55, 0x63),
                custom_colors: [
                    Color::rgb(0x37, 0x41, 0x51),
                    Color::rgb(0x4b, 0x55, 0x63),
                    Color::rgb(0x6b, 0x72, 0x80),
                    Color::rgb(0x1f, 0x29, 0x37),
                    Color::rgb(0x11, 0x18, 0x27),
                    Color::rgb(0x52, 0x52, 0x5b),
                ],
                default_stroke_width: 1.5,
                wire_stroke_width: 1.8,
                pin_stroke_width: 1.2,
            },
        }
    }

    /// Resolve the [`Color`] for a semantic [`LayerRole`].
    #[must_use]
    pub fn color_for(&self, role: LayerRole) -> Color {
        match role {
            LayerRole::Wire => self.wire,
            LayerRole::Text => self.text,
            LayerRole::SymbolBody => self.symbol_body,
            LayerRole::Pin => self.pin,
            LayerRole::PinAnnotation => self.pin_annotation,
            LayerRole::NetAnnotation => self.net_annotation,
            LayerRole::SimAnnotation => self.sim_annotation,
            LayerRole::Custom(n) => {
                let idx = (n as usize) % self.custom_colors.len();
                self.custom_colors
                    .get(idx)
                    .copied()
                    .unwrap_or(self.symbol_body)
            }
        }
    }

    /// Resolve the base world/screen stroke width for a [`LayerRole`].
    #[must_use]
    pub const fn stroke_width_for(&self, role: LayerRole) -> f64 {
        match role {
            LayerRole::Wire => self.wire_stroke_width,
            LayerRole::Pin => self.pin_stroke_width,
            _ => self.default_stroke_width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_names_parse_case_insensitively() {
        assert_eq!(
            PalettePreset::from_name("dark_ic"),
            Some(PalettePreset::DarkIc)
        );
        assert_eq!(
            PalettePreset::from_name("DARK-IC"),
            Some(PalettePreset::DarkIc)
        );
        assert_eq!(
            PalettePreset::from_name("light_cad"),
            Some(PalettePreset::LightCad)
        );
        assert_eq!(
            PalettePreset::from_name("Light-CAD"),
            Some(PalettePreset::LightCad)
        );
        assert_eq!(
            PalettePreset::from_name("Paper"),
            Some(PalettePreset::Paper)
        );
        assert_eq!(PalettePreset::from_name("unknown"), None);
    }

    #[test]
    fn color_formatting_and_layer_lookup_work_across_presets() {
        let dark = LayerPalette::from_preset(PalettePreset::DarkIc);
        assert_eq!(dark.background.to_svg_hex(), "#12161c");
        assert_eq!(dark.color_for(LayerRole::Wire), dark.wire);
        assert_eq!(dark.color_for(LayerRole::Pin), dark.pin);
        assert_eq!(dark.color_for(LayerRole::Custom(0)), dark.custom_colors[0]);
        assert_eq!(dark.color_for(LayerRole::Custom(6)), dark.custom_colors[0]);
        assert!((dark.wire.with_alpha(128).alpha_f64() - (128.0 / 255.0)).abs() < 1e-6);

        let paper = LayerPalette::from_preset(PalettePreset::Paper);
        assert_eq!(paper.background.to_svg_hex(), "#ffffff");
        assert_eq!(paper.stroke_width_for(LayerRole::Wire), 1.8);
        assert_eq!(paper.stroke_width_for(LayerRole::Pin), 1.2);
        assert_eq!(paper.stroke_width_for(LayerRole::SymbolBody), 1.5);
    }
}
