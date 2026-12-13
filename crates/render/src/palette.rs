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

/// Built-in schematic canvas color presets (ADR 0004). Each UI theme names the
/// one that matches it; `Paper` is for printing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PalettePreset {
    /// Warm dark canvas of the default theme (colours after Gruvbox, MIT).
    #[default]
    FerroWarm,
    /// Warm light canvas (colours after Gruvbox Light, MIT).
    FerroWarmLight,
    /// Cool dark canvas with cyan wires (matches Ferro Blue).
    DarkIc,
    /// Cool light canvas (matches Ferro Light).
    LightCad,
    /// Gruvbox's own colours (MIT).
    Gruvbox,
    /// Solarized's own colours (MIT).
    Solarized,
    /// Black on white, for printing.
    Paper,
}

impl PalettePreset {
    /// Parse a preset name (case-insensitive, accepting underscores or hyphens).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        Self::all().into_iter().find(|p| p.as_str() == name)
    }

    /// Every preset, in the order pickers list them.
    #[must_use]
    pub const fn all() -> [Self; 7] {
        [
            Self::FerroWarm,
            Self::FerroWarmLight,
            Self::DarkIc,
            Self::LightCad,
            Self::Gruvbox,
            Self::Solarized,
            Self::Paper,
        ]
    }

    /// Human-readable name for pickers.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FerroWarm => "FerroSchem Dark",
            Self::FerroWarmLight => "FerroSchem Light",
            Self::DarkIc => "Ferro Blue",
            Self::LightCad => "Ferro Light",
            Self::Gruvbox => "Gruvbox",
            Self::Solarized => "Solarized",
            Self::Paper => "Paper",
        }
    }

    /// Return the canonical snake_case identifier for this preset.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FerroWarm => "ferro_warm",
            Self::FerroWarmLight => "ferro_warm_light",
            Self::DarkIc => "dark_ic",
            Self::LightCad => "light_cad",
            Self::Gruvbox => "gruvbox",
            Self::Solarized => "solarized",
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
    /// Selected objects on the canvas; stands out from wires and symbols.
    pub selection: Color,
    /// Net highlight colours, in the order nets are given them.
    pub highlights: [Color; 8],
    pub default_stroke_width: f64,
    pub wire_stroke_width: f64,
    pub pin_stroke_width: f64,
}

impl Default for LayerPalette {
    fn default() -> Self {
        Self::from_preset(PalettePreset::default())
    }
}

/// Net highlight colours of the cool palettes (unchanged from before palettes held them).
const COOL_HIGHLIGHTS: [Color; 8] = [
    Color::rgb(0x38, 0xbd, 0xf8),
    Color::rgb(0xf4, 0x72, 0xb6),
    Color::rgb(0x34, 0xd3, 0x99),
    Color::rgb(0xfb, 0xbf, 0x24),
    Color::rgb(0xa7, 0x8b, 0xfa),
    Color::rgb(0xfb, 0x71, 0x85),
    Color::rgb(0x2d, 0xd4, 0xbf),
    Color::rgb(0xf9, 0x73, 0x16),
];

/// Warm dark highlights: none of them is the wire blue or the symbol green.
const WARM_HIGHLIGHTS: [Color; 8] = [
    Color::rgb(0xfa, 0xbd, 0x2f),
    Color::rgb(0xd3, 0x86, 0x9b),
    Color::rgb(0x8e, 0xc0, 0x7c),
    Color::rgb(0xfe, 0x80, 0x19),
    Color::rgb(0xff, 0x9e, 0xc4),
    Color::rgb(0x7d, 0xd3, 0xfc),
    Color::rgb(0xfb, 0x49, 0x34),
    Color::rgb(0xeb, 0xdb, 0xb2),
];

/// Warm light highlights.
const WARM_LIGHT_HIGHLIGHTS: [Color; 8] = [
    Color::rgb(0xb5, 0x76, 0x14),
    Color::rgb(0x8f, 0x3f, 0x71),
    Color::rgb(0x42, 0x7b, 0x58),
    Color::rgb(0xaf, 0x3a, 0x03),
    Color::rgb(0xc2, 0x18, 0x5b),
    Color::rgb(0x02, 0x84, 0xc7),
    Color::rgb(0x9d, 0x00, 0x06),
    Color::rgb(0x50, 0x49, 0x45),
];

/// Solarized's accents.
const SOLARIZED_HIGHLIGHTS: [Color; 8] = [
    Color::rgb(0xb5, 0x89, 0x00),
    Color::rgb(0xd3, 0x36, 0x82),
    Color::rgb(0x6c, 0x71, 0xc4),
    Color::rgb(0xcb, 0x4b, 0x16),
    Color::rgb(0x2a, 0xa1, 0x98),
    Color::rgb(0xdc, 0x32, 0x2f),
    Color::rgb(0xee, 0xe8, 0xd5),
    Color::rgb(0x93, 0xa1, 0xa1),
];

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
                selection: Color::rgb(0x38, 0xbd, 0xf8),
                highlights: COOL_HIGHLIGHTS,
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
                selection: Color::rgb(0x38, 0xbd, 0xf8),
                highlights: COOL_HIGHLIGHTS,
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
                selection: Color::rgb(0x38, 0xbd, 0xf8),
                highlights: COOL_HIGHLIGHTS,
                default_stroke_width: 1.5,
                wire_stroke_width: 1.8,
                pin_stroke_width: 1.2,
            },
            PalettePreset::FerroWarm => Self::warm(
                preset,
                Color::rgb(0x1d, 0x20, 0x21),
                Color::rgb(0x32, 0x30, 0x2f),
            ),
            PalettePreset::Gruvbox => Self::warm(
                preset,
                Color::rgb(0x28, 0x28, 0x28),
                Color::rgb(0x3c, 0x38, 0x36),
            ),
            PalettePreset::FerroWarmLight => Self {
                preset,
                background: Color::rgb(0xfb, 0xf1, 0xc7),
                grid: Color::rgb(0xeb, 0xdb, 0xb2),
                wire: Color::rgb(0x07, 0x66, 0x78),
                symbol_body: Color::rgb(0x79, 0x74, 0x0e),
                pin: Color::rgb(0x9d, 0x00, 0x06),
                text: Color::rgb(0x3c, 0x38, 0x36),
                pin_annotation: Color::rgb(0x8f, 0x3f, 0x71),
                net_annotation: Color::rgb(0x42, 0x7b, 0x58),
                sim_annotation: Color::rgb(0xb5, 0x76, 0x14),
                custom_colors: [
                    Color::rgb(0x7c, 0x6f, 0x64),
                    Color::rgb(0x07, 0x66, 0x78),
                    Color::rgb(0x8f, 0x3f, 0x71),
                    Color::rgb(0x79, 0x74, 0x0e),
                    Color::rgb(0xaf, 0x3a, 0x03),
                    Color::rgb(0x42, 0x7b, 0x58),
                ],
                selection: Color::rgb(0xd6, 0x5d, 0x0e),
                highlights: WARM_LIGHT_HIGHLIGHTS,
                default_stroke_width: 1.5,
                wire_stroke_width: 1.8,
                pin_stroke_width: 1.2,
            },
            PalettePreset::Solarized => Self {
                preset,
                background: Color::rgb(0x00, 0x2b, 0x36),
                grid: Color::rgb(0x07, 0x36, 0x42),
                wire: Color::rgb(0x26, 0x8b, 0xd2),
                symbol_body: Color::rgb(0x85, 0x99, 0x00),
                pin: Color::rgb(0xdc, 0x32, 0x2f),
                text: Color::rgb(0xee, 0xe8, 0xd5),
                pin_annotation: Color::rgb(0x6c, 0x71, 0xc4),
                net_annotation: Color::rgb(0x2a, 0xa1, 0x98),
                sim_annotation: Color::rgb(0xb5, 0x89, 0x00),
                custom_colors: [
                    Color::rgb(0x93, 0xa1, 0xa1),
                    Color::rgb(0x26, 0x8b, 0xd2),
                    Color::rgb(0xd3, 0x36, 0x82),
                    Color::rgb(0x85, 0x99, 0x00),
                    Color::rgb(0xcb, 0x4b, 0x16),
                    Color::rgb(0x6c, 0x71, 0xc4),
                ],
                selection: Color::rgb(0xcb, 0x4b, 0x16),
                highlights: SOLARIZED_HIGHLIGHTS,
                default_stroke_width: 1.5,
                wire_stroke_width: 1.8,
                pin_stroke_width: 1.2,
            },
        }
    }

    /// The warm dark palettes: Gruvbox's colours on `background`.
    const fn warm(preset: PalettePreset, background: Color, grid: Color) -> Self {
        Self {
            preset,
            background,
            grid,
            wire: Color::rgb(0x83, 0xa5, 0x98),
            symbol_body: Color::rgb(0xb8, 0xbb, 0x26),
            pin: Color::rgb(0xfb, 0x49, 0x34),
            text: Color::rgb(0xeb, 0xdb, 0xb2),
            pin_annotation: Color::rgb(0xd3, 0x86, 0x9b),
            net_annotation: Color::rgb(0x8e, 0xc0, 0x7c),
            sim_annotation: Color::rgb(0xfa, 0xbd, 0x2f),
            custom_colors: [
                Color::rgb(0xa8, 0x99, 0x84),
                Color::rgb(0x83, 0xa5, 0x98),
                Color::rgb(0xd3, 0x86, 0x9b),
                Color::rgb(0xb8, 0xbb, 0x26),
                Color::rgb(0xfe, 0x80, 0x19),
                Color::rgb(0x8e, 0xc0, 0x7c),
            ],
            selection: Color::rgb(0xfe, 0x80, 0x19),
            highlights: WARM_HIGHLIGHTS,
            default_stroke_width: 1.5,
            wire_stroke_width: 1.8,
            pin_stroke_width: 1.2,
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
