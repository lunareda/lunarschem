// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_render::palette` through the public API.

use lunarschem_core::LayerRole;
use lunarschem_render::palette::{LayerPalette, PalettePreset};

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
