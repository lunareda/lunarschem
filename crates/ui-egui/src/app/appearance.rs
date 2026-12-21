// SPDX-License-Identifier: GPL-3.0-or-later
//! Theme, canvas palette and fonts. The canvas follows the app theme unless a
//! palette is picked as an override (phase 7).

use egui::Color32;
use ferroschem_render::{LayerPalette, PalettePreset};

use crate::app::FerroSchemUi;
use crate::canvas::paint::to_color32;
use crate::style::theme::UiThemeId;
use crate::style::typography::{CodeFontFamily, UiFontFamily};

/// The stored value for "the canvas follows the app theme".
pub const MATCH_THEME: &str = "match_theme";

impl FerroSchemUi {
    /// Switch the app theme. While the canvas follows the theme, it changes too.
    pub fn set_theme(&mut self, id: UiThemeId) {
        self.theme_id = id;
        self.resolve_palette();
    }

    /// Cycle through built-in UI chrome themes (kept for the command search).
    pub fn cycle_theme(&mut self) {
        let all = UiThemeId::all();
        let cur = all.iter().position(|&t| t == self.theme_id).unwrap_or(0);
        let next = all.get((cur + 1) % all.len()).copied().unwrap_or_default();
        self.set_theme(next);
    }

    /// Pick a fixed canvas palette (an override of the theme's own).
    pub fn set_palette(&mut self, preset: PalettePreset) {
        self.palette_override = Some(preset);
        self.resolve_palette();
    }

    /// Let the canvas follow the app theme again (`None`), or fix it to a palette.
    pub fn set_palette_choice(&mut self, choice: Option<PalettePreset>) {
        self.palette_override = choice;
        self.resolve_palette();
    }

    /// Whether the canvas follows the app theme ("Canvas follows app theme").
    #[must_use]
    pub const fn canvas_follows_theme(&self) -> bool {
        self.palette_override.is_none()
    }

    /// Turn "Canvas follows app theme" on or off. Turning it off keeps the
    /// palette shown at that moment as the override.
    pub fn set_canvas_follows_theme(&mut self, follow: bool) {
        self.palette_override = if follow {
            None
        } else {
            Some(self.palette_preset)
        };
        self.resolve_palette();
    }

    /// The stored palette choice: `match_theme` or a preset's name.
    #[must_use]
    pub fn palette_choice_slug(&self) -> &'static str {
        self.palette_override
            .map_or(MATCH_THEME, PalettePreset::as_str)
    }

    /// Parse a palette slug (`match_theme`, `ferro_warm`, `dark_ic`, `paper`, ...)
    /// and apply it. Returns `false` for an unknown name.
    pub fn set_palette_slug(&mut self, raw: &str) -> bool {
        let raw = raw.trim().to_ascii_lowercase();
        if raw == MATCH_THEME || raw == "match" {
            self.set_palette_choice(None);
            return true;
        }
        let parsed = match raw.as_str() {
            "dark ic" | "dark" => Some(PalettePreset::DarkIc),
            "light cad" | "light" => Some(PalettePreset::LightCad),
            other => PalettePreset::from_name(other),
        };
        if let Some(preset) = parsed {
            self.set_palette(preset);
            true
        } else {
            false
        }
    }

    /// Read a palette stored in preferences. `dark_ic` was written for everyone
    /// who never picked one, so it, an empty value and unknown values mean
    /// "match theme"; any other preset stays an override.
    pub fn load_palette_pref(&mut self, raw: &str) {
        let raw = raw.trim().to_ascii_lowercase();
        if raw.is_empty() || raw == "dark_ic" || !self.set_palette_slug(&raw) {
            self.set_palette_choice(None);
        }
    }

    /// Make `palette_preset` the override or the theme's own palette.
    pub(crate) fn resolve_palette(&mut self) {
        self.palette_preset = self
            .palette_override
            .unwrap_or_else(|| self.theme_id.canvas_palette());
    }

    /// The canvas palette's selection colour and its eight net highlight colours.
    #[must_use]
    pub fn canvas_accents(&self) -> (Color32, [Color32; 8]) {
        let palette = LayerPalette::from_preset(self.palette_preset);
        (
            to_color32(palette.selection),
            palette.highlights.map(to_color32),
        )
    }

    /// Set the active UI font family.
    pub fn set_ui_font(&mut self, font: UiFontFamily) {
        self.typography.ui_font = font;
    }

    /// Set the active monospace code font family.
    pub fn set_code_font(&mut self, font: CodeFontFamily) {
        self.typography.code_font = font;
    }

    /// Set the base UI font size (clamped to `[10.0, 15.0]`).
    pub fn set_ui_font_size(&mut self, size: f32) {
        self.typography.set_ui_size(size);
    }

    /// Set the monospace code font size (clamped to `[11.0, 18.0]`).
    pub fn set_code_font_size(&mut self, size: f32) {
        self.typography.set_code_size(size);
    }

    /// Set the size of schematic text on the canvas, in percent of its own size.
    pub fn set_canvas_text_percent(&mut self, percent: u16) {
        self.typography.set_canvas_text_percent(percent);
    }

    /// The factor schematic text is drawn at on the canvas.
    #[must_use]
    pub fn canvas_text_scale(&self) -> f64 {
        f64::from(self.typography.sanitized().canvas_text_percent) / 100.0
    }

    /// Reset all typography preferences back to defaults.
    pub fn reset_typography(&mut self) {
        self.typography.reset();
    }
}
