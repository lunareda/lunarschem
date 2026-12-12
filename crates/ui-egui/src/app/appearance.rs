// SPDX-License-Identifier: GPL-3.0-or-later
//! Theme, canvas palette and fonts.

use ferroschem_render::PalettePreset;

use crate::app::FerroSchemUi;
use crate::style::theme::UiThemeId;
use crate::style::typography::{CodeFontFamily, UiFontFamily};

impl FerroSchemUi {
    /// Switch the outer UI chrome theme without altering the schematic canvas palette.
    pub fn set_theme(&mut self, id: UiThemeId) {
        self.theme_id = id;
    }

    /// Cycle through built-in UI chrome themes.
    pub fn cycle_theme(&mut self) {
        let all = UiThemeId::all();
        let cur = all.iter().position(|&t| t == self.theme_id).unwrap_or(0);
        let next = all.get((cur + 1) % all.len()).copied().unwrap_or_default();
        self.theme_id = next;
    }

    /// Switch the schematic canvas palette independently of the UI chrome theme.
    pub fn set_palette(&mut self, preset: PalettePreset) {
        self.palette_preset = preset;
    }

    /// Parse a persisted palette slug (`dark_ic`, `light_cad`, `paper`) and apply it.
    pub fn set_palette_slug(&mut self, raw: &str) -> bool {
        let parsed = match raw.trim().to_ascii_lowercase().as_str() {
            "dark_ic" | "dark ic" | "dark" => Some(PalettePreset::DarkIc),
            "light_cad" | "light cad" | "light" => Some(PalettePreset::LightCad),
            "paper" => Some(PalettePreset::Paper),
            _ => None,
        };
        if let Some(preset) = parsed {
            self.set_palette(preset);
            true
        } else {
            false
        }
    }

    /// Set the active UI font family.
    pub fn set_ui_font(&mut self, font: UiFontFamily) {
        self.typography.ui_font = font;
    }

    /// Set the active monospace code font family.
    pub fn set_code_font(&mut self, font: CodeFontFamily) {
        self.typography.code_font = font;
    }

    /// Set the base UI font size (clamped to `[12.0, 20.0]`).
    pub fn set_ui_font_size(&mut self, size: f32) {
        self.typography.set_ui_size(size);
    }

    /// Set the monospace code font size (clamped to `[11.0, 18.0]`).
    pub fn set_code_font_size(&mut self, size: f32) {
        self.typography.set_code_size(size);
    }

    /// Reset all typography preferences back to defaults.
    pub fn reset_typography(&mut self) {
        self.typography.reset();
    }
}
