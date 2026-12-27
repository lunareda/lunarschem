// SPDX-License-Identifier: GPL-3.0-or-later
//! Token-driven UI chrome themes ([`UiTheme`], [`UiThemeId`]) decoupled from schematic
//! canvas palettes (`lunarschem_render::LayerPalette`).

use egui::{Color32, CornerRadius, CursorIcon, Frame, Margin, Stroke, Visuals};
use lunarschem_render::PalettePreset;
use serde::{Deserialize, Serialize};

/// Built-in LunarSchem UI chrome themes (independent of canvas palettes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiThemeId {
    /// The default: a warm dark theme tweaked from Gruvbox's hard contrast.
    #[default]
    LunarSchemDark,
    /// The warm light companion of the default.
    LunarSchemLight,
    /// The earlier blue default, renamed (stored as `lunar_blue`).
    LunarBlue,
    LunarLight,
    Gruvbox,
    Solarized,
}

impl UiThemeId {
    /// Human-readable display name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::LunarSchemDark => "LunarSchem Dark",
            Self::LunarSchemLight => "LunarSchem Light",
            Self::LunarBlue => "Lunar Blue",
            Self::LunarLight => "Lunar Light",
            Self::Gruvbox => "Gruvbox",
            Self::Solarized => "Solarized",
        }
    }

    /// Stable machine identifier for persisted preferences and bridge APIs.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::LunarSchemDark => "lunarschem_dark",
            Self::LunarSchemLight => "lunarschem_light",
            Self::LunarBlue => "lunar_blue",
            Self::LunarLight => "lunar_light",
            Self::Gruvbox => "gruvbox",
            Self::Solarized => "solarized",
        }
    }

    /// Parse a persisted theme slug or display name (case-insensitive).
    /// `lunar_dark` was the old default, so it opens the new default. The `ferro` names are in
    /// settings saved before the project was called LunarSchem.
    #[must_use]
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "lunarschem_dark" | "lunarschem dark" | "lunar_dark" | "lunar dark" | "lunardark"
            | "dark" | "ferroschem_dark" | "ferro_dark" => Some(Self::LunarSchemDark),
            "lunarschem_light" | "lunarschem light" | "ferroschem_light" => {
                Some(Self::LunarSchemLight)
            }
            "lunar_blue" | "lunar blue" | "blue" | "ferro_blue" => Some(Self::LunarBlue),
            "lunar_light" | "lunar light" | "lunarlight" | "light" | "ferro_light" => {
                Some(Self::LunarLight)
            }
            "gruvbox" => Some(Self::Gruvbox),
            "solarized" => Some(Self::Solarized),
            _ => None,
        }
    }

    /// All built-in UI chrome themes in display order.
    #[must_use]
    pub const fn all() -> [Self; 6] {
        [
            Self::LunarSchemDark,
            Self::LunarSchemLight,
            Self::LunarBlue,
            Self::LunarLight,
            Self::Gruvbox,
            Self::Solarized,
        ]
    }

    /// The canvas palette that matches this theme, used while the canvas
    /// follows the app theme.
    #[must_use]
    pub const fn canvas_palette(self) -> PalettePreset {
        match self {
            Self::LunarSchemDark => PalettePreset::LunarWarm,
            Self::LunarSchemLight => PalettePreset::LunarWarmLight,
            Self::LunarBlue => PalettePreset::DarkIc,
            Self::LunarLight => PalettePreset::LightCad,
            Self::Gruvbox => PalettePreset::Gruvbox,
            Self::Solarized => PalettePreset::Solarized,
        }
    }
}

/// Design-token set for LunarSchem's CAD-style floating shell chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiTheme {
    pub id: UiThemeId,
    pub is_dark: bool,
    pub surface_base: Color32,
    pub surface_card: Color32,
    pub surface_modal: Color32,
    pub surface_elevated: Color32,
    pub border_subtle: Color32,
    pub border_active: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub info: Color32,
    /// Dims what is behind a dialog or other overlay.
    pub backdrop: Color32,
    pub card_rounding: u8,
    pub pill_rounding: u8,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self::from_id(UiThemeId::default())
    }
}

/// Colours for code views (netlist, script console). Plain text, comments and
/// directives use the theme's text and accent tokens; these four add the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxColors {
    pub keyword: Color32,
    pub type_name: Color32,
    pub string: Color32,
    pub number: Color32,
}

impl UiTheme {
    /// Syntax colours for code views, light or dark to match the theme.
    #[must_use]
    pub fn syntax(&self) -> SyntaxColors {
        if self.is_dark {
            SyntaxColors {
                keyword: Color32::from_rgb(0x93, 0xc5, 0xfd),
                type_name: Color32::from_rgb(0x67, 0xe8, 0xf9),
                string: Color32::from_rgb(0x86, 0xef, 0xac),
                number: Color32::from_rgb(0xfd, 0xba, 0x74),
            }
        } else {
            SyntaxColors {
                keyword: Color32::from_rgb(0x1d, 0x4e, 0xd8),
                type_name: Color32::from_rgb(0x0f, 0x76, 0x6e),
                string: Color32::from_rgb(0x15, 0x80, 0x3d),
                number: Color32::from_rgb(0xc2, 0x41, 0x0c),
            }
        }
    }

    /// Resolve design tokens for a [`UiThemeId`].
    #[must_use]
    pub const fn from_id(id: UiThemeId) -> Self {
        match id {
            UiThemeId::LunarSchemDark => Self {
                id,
                is_dark: true,
                surface_base: Color32::from_rgb(0x1d, 0x20, 0x21),
                surface_card: Color32::from_rgb(0x27, 0x27, 0x27),
                surface_modal: Color32::from_rgb(0x25, 0x25, 0x25),
                surface_elevated: Color32::from_rgb(0x32, 0x30, 0x2f),
                border_subtle: Color32::from_rgb(0x3c, 0x38, 0x36),
                border_active: Color32::from_rgb(0xfa, 0xbd, 0x2f),
                text_primary: Color32::from_rgb(0xeb, 0xdb, 0xb2),
                text_muted: Color32::from_rgb(0xa8, 0x99, 0x84),
                accent: Color32::from_rgb(0xfe, 0x80, 0x19),
                accent_hover: Color32::from_rgb(0xfa, 0xbd, 0x2f),
                danger: Color32::from_rgb(0xfb, 0x49, 0x34),
                success: Color32::from_rgb(0xb8, 0xbb, 0x26),
                warning: Color32::from_rgb(0xfa, 0xbd, 0x2f),
                info: Color32::from_rgb(0x83, 0xa5, 0x98),
                backdrop: Color32::from_black_alpha(150),
                card_rounding: 8,
                pill_rounding: 14,
            },
            UiThemeId::LunarSchemLight => Self {
                id,
                is_dark: false,
                surface_base: Color32::from_rgb(0xf2, 0xe5, 0xbc),
                surface_card: Color32::from_rgb(0xf9, 0xef, 0xc5),
                surface_modal: Color32::from_rgb(0xfb, 0xf1, 0xc7),
                surface_elevated: Color32::from_rgb(0xeb, 0xdb, 0xb2),
                border_subtle: Color32::from_rgb(0xd5, 0xc4, 0xa1),
                border_active: Color32::from_rgb(0xb5, 0x76, 0x14),
                text_primary: Color32::from_rgb(0x3c, 0x38, 0x36),
                text_muted: Color32::from_rgb(0x7c, 0x6f, 0x64),
                accent: Color32::from_rgb(0xaf, 0x3a, 0x03),
                accent_hover: Color32::from_rgb(0xd6, 0x5d, 0x0e),
                danger: Color32::from_rgb(0x9d, 0x00, 0x06),
                success: Color32::from_rgb(0x79, 0x74, 0x0e),
                warning: Color32::from_rgb(0xb5, 0x76, 0x14),
                info: Color32::from_rgb(0x07, 0x66, 0x78),
                backdrop: Color32::from_black_alpha(90),
                card_rounding: 8,
                pill_rounding: 14,
            },
            UiThemeId::LunarBlue => Self {
                id,
                is_dark: true,
                surface_base: Color32::from_rgb(0x14, 0x18, 0x20),
                surface_card: Color32::from_rgb(0x1b, 0x20, 0x2a),
                surface_modal: Color32::from_rgb(0x19, 0x1e, 0x27),
                surface_elevated: Color32::from_rgb(0x22, 0x28, 0x35),
                border_subtle: Color32::from_rgb(0x2b, 0x33, 0x42),
                border_active: Color32::from_rgb(0x4d, 0x82, 0xc4),
                text_primary: Color32::from_rgb(0xe6, 0xed, 0xf3),
                text_muted: Color32::from_rgb(0x8e, 0x9a, 0xab),
                accent: Color32::from_rgb(0x4a, 0x82, 0xc8),
                accent_hover: Color32::from_rgb(0x6c, 0xa2, 0xe8),
                danger: Color32::from_rgb(0xe0, 0x6c, 0x75),
                success: Color32::from_rgb(0x4a, 0xde, 0x80),
                warning: Color32::from_rgb(0xfb, 0xbf, 0x24),
                info: Color32::from_rgb(0x60, 0xa5, 0xfa),
                backdrop: Color32::from_black_alpha(140),
                card_rounding: 8,
                pill_rounding: 14,
            },
            UiThemeId::LunarLight => Self {
                id,
                is_dark: false,
                surface_base: Color32::from_rgb(0xf2, 0xf5, 0xf9),
                surface_card: Color32::from_rgb(0xff, 0xff, 0xff),
                surface_modal: Color32::from_rgb(0xfc, 0xfd, 0xff),
                surface_elevated: Color32::from_rgb(0xe6, 0xec, 0xf3),
                border_subtle: Color32::from_rgb(0xd2, 0xda, 0xe4),
                border_active: Color32::from_rgb(0x25, 0x6b, 0xc4),
                text_primary: Color32::from_rgb(0x0f, 0x17, 0x2a),
                text_muted: Color32::from_rgb(0x52, 0x60, 0x75),
                accent: Color32::from_rgb(0x1d, 0x63, 0xb8),
                accent_hover: Color32::from_rgb(0x14, 0x4e, 0x96),
                danger: Color32::from_rgb(0xc8, 0x28, 0x29),
                success: Color32::from_rgb(0x15, 0x80, 0x3d),
                warning: Color32::from_rgb(0xa1, 0x62, 0x07),
                info: Color32::from_rgb(0x1d, 0x63, 0xb8),
                backdrop: Color32::from_black_alpha(90),
                card_rounding: 8,
                pill_rounding: 14,
            },
            UiThemeId::Gruvbox => Self {
                id,
                is_dark: true,
                surface_base: Color32::from_rgb(0x28, 0x28, 0x28),
                surface_card: Color32::from_rgb(0x32, 0x30, 0x2f),
                surface_modal: Color32::from_rgb(0x2e, 0x2c, 0x2b),
                surface_elevated: Color32::from_rgb(0x3c, 0x38, 0x36),
                border_subtle: Color32::from_rgb(0x50, 0x49, 0x45),
                border_active: Color32::from_rgb(0xfa, 0xbd, 0x2f),
                text_primary: Color32::from_rgb(0xeb, 0xdb, 0xb2),
                text_muted: Color32::from_rgb(0xa8, 0x99, 0x84),
                accent: Color32::from_rgb(0xfe, 0x80, 0x19),
                accent_hover: Color32::from_rgb(0xfa, 0xbd, 0x2f),
                danger: Color32::from_rgb(0xfb, 0x49, 0x34),
                success: Color32::from_rgb(0xb8, 0xbb, 0x26),
                warning: Color32::from_rgb(0xfa, 0xbd, 0x2f),
                info: Color32::from_rgb(0x83, 0xa5, 0x98),
                backdrop: Color32::from_black_alpha(140),
                card_rounding: 10,
                pill_rounding: 16,
            },
            UiThemeId::Solarized => Self {
                id,
                is_dark: true,
                surface_base: Color32::from_rgb(0x00, 0x2b, 0x36),
                surface_card: Color32::from_rgb(0x07, 0x36, 0x42),
                surface_modal: Color32::from_rgb(0x06, 0x31, 0x3c),
                surface_elevated: Color32::from_rgb(0x0c, 0x43, 0x52),
                border_subtle: Color32::from_rgb(0x24, 0x53, 0x61),
                border_active: Color32::from_rgb(0x2a, 0xa1, 0x98),
                text_primary: Color32::from_rgb(0xee, 0xe8, 0xd5),
                text_muted: Color32::from_rgb(0x93, 0xa1, 0xa1),
                accent: Color32::from_rgb(0x26, 0x8b, 0xd2),
                accent_hover: Color32::from_rgb(0x2a, 0xa1, 0x98),
                danger: Color32::from_rgb(0xdc, 0x32, 0x2f),
                success: Color32::from_rgb(0x85, 0x99, 0x00),
                warning: Color32::from_rgb(0xb5, 0x89, 0x00),
                info: Color32::from_rgb(0x26, 0x8b, 0xd2),
                backdrop: Color32::from_black_alpha(140),
                card_rounding: 10,
                pill_rounding: 16,
            },
        }
    }

    /// Apply this theme's colors and corner radii onto an [`egui::Context`].
    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.is_dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        visuals.dark_mode = self.is_dark;
        visuals.panel_fill = self.surface_base;
        visuals.window_fill = self.surface_modal;
        visuals.faint_bg_color = self.surface_elevated;
        visuals.extreme_bg_color = self.surface_base;
        visuals.override_text_color = Some(self.text_primary);
        visuals.hyperlink_color = self.accent;
        visuals.interact_cursor = Some(CursorIcon::PointingHand);
        visuals.window_corner_radius = CornerRadius::same(self.card_rounding);
        visuals.window_stroke = Stroke::new(1.0_f32, self.border_subtle);
        // Kept weak enough for `text_primary` to read at 4.5:1 on top of it.
        let selection_strength = match self.id {
            UiThemeId::Gruvbox => 0.09,
            UiThemeId::LunarSchemDark => 0.13,
            UiThemeId::LunarSchemLight => 0.2,
            UiThemeId::Solarized => 0.21,
            UiThemeId::LunarBlue | UiThemeId::LunarLight => 0.24,
        };
        visuals.selection.bg_fill = self.accent.linear_multiply(selection_strength);
        visuals.selection.stroke = Stroke::new(1.0_f32, self.border_active);

        visuals.widgets.noninteractive.bg_fill = self.surface_card;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border_subtle);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

        visuals.widgets.inactive.bg_fill = self.surface_elevated;
        visuals.widgets.inactive.weak_bg_fill = self.surface_elevated;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border_subtle);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

        visuals.widgets.hovered.bg_fill = self.surface_elevated;
        visuals.widgets.hovered.weak_bg_fill = self.surface_elevated;
        // Not the colour of the field that has the keyboard, or two fields look focused at once.
        visuals.widgets.hovered.bg_stroke =
            Stroke::new(1.0_f32, self.text_muted.gamma_multiply(0.6));
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

        visuals.widgets.active.bg_fill = self.accent.linear_multiply(0.25);
        visuals.widgets.active.weak_bg_fill = self.accent.linear_multiply(0.25);
        visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, self.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.active.corner_radius = CornerRadius::same(6);

        // egui grows a hovered or pressed widget's outline by one point past its
        // rect. Panels, scroll areas and the tab strip clip at their edges, so
        // that grown outline was cut off. Outlines stay inside the widget.
        for state in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            state.expansion = 0.0;
        }

        ctx.set_visuals(visuals);
    }

    /// Floating card frame for `Browser`, `Inspector`, and `Ribbon` cards.
    pub fn card_frame(&self) -> Frame {
        Frame::new()
            .fill(self.surface_card)
            .stroke(Stroke::new(1.0_f32, self.border_subtle))
            .corner_radius(CornerRadius::same(self.card_rounding))
            .inner_margin(Margin::same(10))
    }

    /// Nearly opaque floating frame for dialogs, drawers, and overlays so canvas strokes
    /// never bleed through dialog text.
    pub fn modal_frame(&self) -> Frame {
        Frame::new()
            .fill(self.surface_modal)
            .stroke(Stroke::new(1.0_f32, self.border_subtle))
            .corner_radius(CornerRadius::same(self.card_rounding))
            .inner_margin(Margin::same(12))
    }

    /// Rounded pill frame for the floating 2D navigation pill.
    pub fn pill_frame(&self) -> Frame {
        Frame::new()
            .fill(self.surface_card)
            .stroke(Stroke::new(1.0_f32, self.border_subtle))
            .corner_radius(CornerRadius::same(self.pill_rounding))
            .inner_margin(Margin::symmetric(12, 6))
    }

    /// Solid bar frame for the top app bar and bottom history scrubber.
    pub fn bar_frame(&self) -> Frame {
        Frame::new()
            .fill(self.surface_base)
            .stroke(Stroke::new(1.0_f32, self.border_subtle))
            .inner_margin(Margin::symmetric(10, 6))
    }
}

#[cfg(test)]
mod tests;
