// SPDX-License-Identifier: GPL-3.0-or-later
//! Semantic typography scale, bundled SIL OFL-1.1 typefaces, and user font preferences
//! for `ferroschem-ui-egui`.

use std::sync::Arc;

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, TextStyle};
use serde::{Deserialize, Serialize};

use crate::style::theme::UiTheme;

/// Minimum allowed UI base font size (points).
pub const MIN_UI_FONT_SIZE: f32 = 12.0;
/// Maximum allowed UI base font size (points).
pub const MAX_UI_FONT_SIZE: f32 = 20.0;
/// Default UI base font size (points).
pub const DEFAULT_UI_FONT_SIZE: f32 = 14.0;

/// Minimum allowed monospace code font size (points).
pub const MIN_CODE_FONT_SIZE: f32 = 11.0;
/// Maximum allowed monospace code font size (points).
pub const MAX_CODE_FONT_SIZE: f32 = 18.0;
/// Default monospace code font size (points).
pub const DEFAULT_CODE_FONT_SIZE: f32 = 14.0;

const UI_BOLD_FAMILY_NAME: &str = "ui_bold";
const PANEL_TITLE_STYLE_NAME: &str = "panel_title";
const SECTION_HEADING_STYLE_NAME: &str = "section_heading";

const INTER_REGULAR_BYTES: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_SEMIBOLD_BYTES: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
const IBM_PLEX_REGULAR_BYTES: &[u8] = include_bytes!("../../assets/fonts/IBMPlexSans-Regular.ttf");
const IBM_PLEX_SEMIBOLD_BYTES: &[u8] =
    include_bytes!("../../assets/fonts/IBMPlexSans-SemiBold.ttf");
const JETBRAINS_MONO_REGULAR_BYTES: &[u8] =
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");
const JETBRAINS_MONO_SEMIBOLD_BYTES: &[u8] =
    include_bytes!("../../assets/fonts/JetBrainsMono-SemiBold.ttf");

/// Selectable UI chrome font families (Desktop & Web parity via embedded SIL OFL-1.1 TTFs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiFontFamily {
    #[default]
    Inter,
    IbmPlexSans,
    JetBrainsMono,
    ClassicEgui,
}

impl UiFontFamily {
    /// Human-readable label shown in Preferences.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Inter => "Inter (Clean Sans)",
            Self::IbmPlexSans => "IBM Plex Sans (Technical)",
            Self::JetBrainsMono => "JetBrains Mono (Fixed UI)",
            Self::ClassicEgui => "Classic egui (Ubuntu)",
        }
    }

    /// Stable machine identifier for persisted preferences and bridge APIs.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Inter => "inter",
            Self::IbmPlexSans => "ibm_plex_sans",
            Self::JetBrainsMono => "jetbrains_mono",
            Self::ClassicEgui => "classic_egui",
        }
    }

    /// Parse a persisted slug or display name (case-insensitive).
    #[must_use]
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "inter" | "inter (clean sans)" | "sans" => Some(Self::Inter),
            "ibm_plex_sans" | "ibm plex sans" | "ibm plex sans (technical)" | "plex" => {
                Some(Self::IbmPlexSans)
            }
            "jetbrains_mono" | "jetbrains mono" | "jetbrains mono (fixed ui)" | "mono" => {
                Some(Self::JetBrainsMono)
            }
            "classic_egui" | "classic egui" | "classic egui (ubuntu)" | "ubuntu" | "classic" => {
                Some(Self::ClassicEgui)
            }
            _ => None,
        }
    }

    /// All built-in UI font options in display order.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        [
            Self::Inter,
            Self::IbmPlexSans,
            Self::JetBrainsMono,
            Self::ClassicEgui,
        ]
    }
}

/// Selectable monospace font families for netlists, script console, and technical readouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CodeFontFamily {
    #[default]
    JetBrainsMono,
    Hack,
}

impl CodeFontFamily {
    /// Human-readable label shown in Preferences.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::JetBrainsMono => "JetBrains Mono",
            Self::Hack => "Hack (egui default)",
        }
    }

    /// Stable machine identifier for persisted preferences and bridge APIs.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::JetBrainsMono => "jetbrains_mono",
            Self::Hack => "hack",
        }
    }

    /// Parse a persisted slug or display name (case-insensitive).
    #[must_use]
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "jetbrains_mono" | "jetbrains mono" | "jetbrains" => Some(Self::JetBrainsMono),
            "hack" | "hack (egui default)" | "default" => Some(Self::Hack),
            _ => None,
        }
    }

    /// All built-in code font options in display order.
    #[must_use]
    pub const fn all() -> [Self; 2] {
        [Self::JetBrainsMono, Self::Hack]
    }
}

/// User-configurable typography state applied to `egui::Context` each frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TypographyConfig {
    pub ui_font: UiFontFamily,
    pub code_font: CodeFontFamily,
    pub ui_size: f32,
    pub code_size: f32,
}

impl Default for TypographyConfig {
    fn default() -> Self {
        Self {
            ui_font: UiFontFamily::default(),
            code_font: CodeFontFamily::default(),
            ui_size: DEFAULT_UI_FONT_SIZE,
            code_size: DEFAULT_CODE_FONT_SIZE,
        }
    }
}

impl TypographyConfig {
    /// Clamp font sizes to safe finite bounds.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            ui_font: self.ui_font,
            code_font: self.code_font,
            ui_size: sanitize_font_size(
                self.ui_size,
                MIN_UI_FONT_SIZE,
                MAX_UI_FONT_SIZE,
                DEFAULT_UI_FONT_SIZE,
            ),
            code_size: sanitize_font_size(
                self.code_size,
                MIN_CODE_FONT_SIZE,
                MAX_CODE_FONT_SIZE,
                DEFAULT_CODE_FONT_SIZE,
            ),
        }
    }

    /// Set the UI base font size, clamping to `[MIN_UI_FONT_SIZE, MAX_UI_FONT_SIZE]`.
    pub fn set_ui_size(&mut self, size: f32) {
        self.ui_size = sanitize_font_size(
            size,
            MIN_UI_FONT_SIZE,
            MAX_UI_FONT_SIZE,
            DEFAULT_UI_FONT_SIZE,
        );
    }

    /// Set the monospace code font size, clamping to `[MIN_CODE_FONT_SIZE, MAX_CODE_FONT_SIZE]`.
    pub fn set_code_size(&mut self, size: f32) {
        self.code_size = sanitize_font_size(
            size,
            MIN_CODE_FONT_SIZE,
            MAX_CODE_FONT_SIZE,
            DEFAULT_CODE_FONT_SIZE,
        );
    }

    /// Reset all typography settings back to defaults.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Derived adaptive layout metrics so chrome heights/widths never clip larger fonts.
    #[must_use]
    pub fn metrics(&self) -> UiMetrics {
        UiMetrics::from_ui_size(self.sanitized().ui_size)
    }

    /// Apply font definitions (cached per family pair) and the semantic `text_styles` scale.
    pub fn apply(&self, ctx: &egui::Context) {
        let cfg = self.sanitized();
        let cache_id = egui::Id::new("ferroschem_applied_font_families");
        let ready_pass_id = egui::Id::new("ferroschem_fonts_queued_pass");
        let requested_pair = (cfg.ui_font, cfg.code_font);
        let cur_pass = ctx.cumulative_pass_nr();
        let already_loaded = ctx.data(|d| d.get_temp::<(UiFontFamily, CodeFontFamily)>(cache_id));

        if already_loaded != Some(requested_pair) {
            ctx.set_fonts(build_font_definitions(cfg.ui_font, cfg.code_font));
            ctx.data_mut(|d| {
                d.insert_temp(cache_id, requested_pair);
                d.insert_temp(ready_pass_id, cur_pass);
            });
            ctx.request_repaint();
        }

        let queued_pass = ctx
            .data(|d| d.get_temp::<u64>(ready_pass_id))
            .unwrap_or(cur_pass);
        let ui_base = cfg.ui_size;
        let code_base = cfg.code_size;
        // `ctx.set_fonts` takes effect at the next `begin_pass`; use `Proportional` on the
        // frame that queued the change and switch to `ui_bold` once `cumulative_pass_nr` advances.
        let heading_family = if cur_pass > queued_pass {
            ui_bold_family()
        } else {
            FontFamily::Proportional
        };

        ctx.style_mut(|style| {
            style.text_styles.insert(
                TextStyle::Heading,
                FontId::new((ui_base * 1.60).round(), heading_family.clone()),
            );
            style.text_styles.insert(
                panel_title_style(),
                FontId::new((ui_base * 1.20).round(), heading_family.clone()),
            );
            style.text_styles.insert(
                section_heading_style(),
                FontId::new((ui_base * 1.07).round(), heading_family),
            );
            style.text_styles.insert(
                TextStyle::Body,
                FontId::new(ui_base, FontFamily::Proportional),
            );
            style.text_styles.insert(
                TextStyle::Button,
                FontId::new(ui_base, FontFamily::Proportional),
            );
            style.text_styles.insert(
                TextStyle::Monospace,
                FontId::new(code_base, FontFamily::Monospace),
            );
            style.text_styles.insert(
                TextStyle::Small,
                FontId::new((ui_base * 0.85).max(11.5).round(), FontFamily::Proportional),
            );
            style.spacing.interact_size.y = (ui_base + 8.0).max(22.0);
        });
    }
}

/// Adaptive chrome dimensions derived from `ui_size`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiMetrics {
    pub top_bar_height: f32,
    pub history_bar_height: f32,
    pub home_sidebar_width: f32,
    pub icon_button_height: f32,
    pub caption_size: f32,
    pub badge_font_size: f32,
}

impl UiMetrics {
    /// Compute adaptive layout bounds from a sanitized UI base size.
    #[must_use]
    pub fn from_ui_size(ui_size: f32) -> Self {
        let base = sanitize_font_size(
            ui_size,
            MIN_UI_FONT_SIZE,
            MAX_UI_FONT_SIZE,
            DEFAULT_UI_FONT_SIZE,
        );
        Self {
            top_bar_height: (base * 2.4).max(36.0).round(),
            history_bar_height: (base * 2.4).max(36.0).round(),
            home_sidebar_width: (base * 15.5).max(220.0).round(),
            icon_button_height: (base + 8.0).max(22.0).round(),
            caption_size: (base * 0.85).max(11.5).round(),
            badge_font_size: (base * 0.78).max(10.5).round(),
        }
    }
}

/// Custom `egui::FontFamily` backed by the SemiBold weight of the selected UI font.
#[must_use]
pub fn ui_bold_family() -> FontFamily {
    FontFamily::Name(Arc::from(UI_BOLD_FAMILY_NAME))
}

/// Custom `egui::TextStyle` for floating panel and dialog titles (`1.2x` UI base, SemiBold).
#[must_use]
pub fn panel_title_style() -> TextStyle {
    TextStyle::Name(Arc::from(PANEL_TITLE_STYLE_NAME))
}

/// Custom `egui::TextStyle` for section sub-headings inside panels/dialogs (`1.07x` UI base, SemiBold).
#[must_use]
pub fn section_heading_style() -> TextStyle {
    TextStyle::Name(Arc::from(SECTION_HEADING_STYLE_NAME))
}

/// Styled page-level heading (`Start`, `Preferences`, `Keyboard Shortcuts`, `About FerroSchem`).
#[must_use]
pub fn page_heading(text: impl Into<String>, theme: &UiTheme) -> RichText {
    RichText::new(text)
        .text_style(TextStyle::Heading)
        .color(theme.text_primary)
}

/// Styled floating panel or dialog title (`Browser`, `Inspector`, `Simulation Setup & Log`, ...).
#[must_use]
pub fn panel_title(text: impl Into<String>, theme: &UiTheme) -> RichText {
    RichText::new(text)
        .text_style(panel_title_style())
        .color(theme.text_primary)
}

/// Styled floating panel or dialog title with an explicit accent color.
#[must_use]
pub fn panel_title_accent(text: impl Into<String>, color: Color32) -> RichText {
    RichText::new(text)
        .text_style(panel_title_style())
        .color(color)
}

/// Styled section sub-heading inside a card or dialog (`Layers`, `Properties`, `Categories`, ...).
#[must_use]
pub fn section_heading(text: impl Into<String>, theme: &UiTheme) -> RichText {
    RichText::new(text)
        .text_style(section_heading_style())
        .color(theme.text_primary)
}

/// Styled muted helper caption (strictly secondary notes/hints — never headings or field labels).
#[must_use]
pub fn muted_caption(text: impl Into<String>, theme: &UiTheme) -> RichText {
    RichText::new(text)
        .text_style(TextStyle::Small)
        .color(theme.text_muted)
}

/// Resolve the active monospace code font from `ui.style()`.
#[must_use]
pub fn code_font_id(ui: &egui::Ui) -> FontId {
    TextStyle::Monospace.resolve(ui.style())
}

/// Resolve a slightly smaller monospace font (e.g., for compact diffs/readouts) that still scales with user preferences.
#[must_use]
pub fn small_mono_font_id(ui: &egui::Ui) -> FontId {
    let base = TextStyle::Monospace.resolve(ui.style()).size;
    FontId::monospace((base * 0.88).max(11.0).round())
}

fn sanitize_font_size(raw: f32, min: f32, max: f32, default: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(min, max)
    } else {
        default
    }
}

/// Build `egui::FontDefinitions` combining `egui` fallback emoji/default fonts with the active
/// SIL OFL-1.1 UI and code typefaces.
#[must_use]
pub fn build_font_definitions(ui_font: UiFontFamily, code_font: CodeFontFamily) -> FontDefinitions {
    let mut defs = FontDefinitions::default();

    let (ui_reg_key, ui_bold_key): (&str, &str) = match ui_font {
        UiFontFamily::Inter => {
            defs.font_data.insert(
                "Inter-Regular".to_owned(),
                Arc::new(FontData::from_static(INTER_REGULAR_BYTES)),
            );
            defs.font_data.insert(
                "Inter-SemiBold".to_owned(),
                Arc::new(FontData::from_static(INTER_SEMIBOLD_BYTES)),
            );
            ("Inter-Regular", "Inter-SemiBold")
        }
        UiFontFamily::IbmPlexSans => {
            defs.font_data.insert(
                "IBMPlexSans-Regular".to_owned(),
                Arc::new(FontData::from_static(IBM_PLEX_REGULAR_BYTES)),
            );
            defs.font_data.insert(
                "IBMPlexSans-SemiBold".to_owned(),
                Arc::new(FontData::from_static(IBM_PLEX_SEMIBOLD_BYTES)),
            );
            ("IBMPlexSans-Regular", "IBMPlexSans-SemiBold")
        }
        UiFontFamily::JetBrainsMono => {
            defs.font_data.insert(
                "JetBrainsMono-Regular".to_owned(),
                Arc::new(FontData::from_static(JETBRAINS_MONO_REGULAR_BYTES)),
            );
            defs.font_data.insert(
                "JetBrainsMono-SemiBold".to_owned(),
                Arc::new(FontData::from_static(JETBRAINS_MONO_SEMIBOLD_BYTES)),
            );
            ("JetBrainsMono-Regular", "JetBrainsMono-SemiBold")
        }
        UiFontFamily::ClassicEgui => ("Ubuntu-Light", "Ubuntu-Light"),
    };

    let code_key: &str = match code_font {
        CodeFontFamily::JetBrainsMono => {
            defs.font_data
                .entry("JetBrainsMono-Regular".to_owned())
                .or_insert_with(|| Arc::new(FontData::from_static(JETBRAINS_MONO_REGULAR_BYTES)));
            "JetBrainsMono-Regular"
        }
        CodeFontFamily::Hack => "Hack",
    };

    let fallback_tail: Vec<String> = ["Ubuntu-Light", "NotoEmoji-Regular", "emoji-icon-font"]
        .into_iter()
        .filter(|name| defs.font_data.contains_key(*name))
        .map(str::to_owned)
        .collect();

    let mut prop_chain = Vec::with_capacity(1 + fallback_tail.len());
    if defs.font_data.contains_key(ui_reg_key) {
        prop_chain.push(ui_reg_key.to_owned());
    }
    for fb in &fallback_tail {
        if !prop_chain.contains(fb) {
            prop_chain.push(fb.clone());
        }
    }
    defs.families.insert(FontFamily::Proportional, prop_chain);

    let mut bold_chain = Vec::with_capacity(2 + fallback_tail.len());
    if defs.font_data.contains_key(ui_bold_key) {
        bold_chain.push(ui_bold_key.to_owned());
    }
    if defs.font_data.contains_key(ui_reg_key) && !bold_chain.contains(&ui_reg_key.to_owned()) {
        bold_chain.push(ui_reg_key.to_owned());
    }
    for fb in &fallback_tail {
        if !bold_chain.contains(fb) {
            bold_chain.push(fb.clone());
        }
    }
    defs.families.insert(ui_bold_family(), bold_chain);

    let mut mono_chain = Vec::with_capacity(2 + fallback_tail.len());
    if defs.font_data.contains_key(code_key) {
        mono_chain.push(code_key.to_owned());
    }
    for fb in ["Hack", "NotoEmoji-Regular", "emoji-icon-font"] {
        if defs.font_data.contains_key(fb) && !mono_chain.contains(&fb.to_owned()) {
            mono_chain.push(fb.to_owned());
        }
    }
    defs.families.insert(FontFamily::Monospace, mono_chain);

    defs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_scale_strictly_preserves_heading_over_body_and_caption() {
        let ctx = egui::Context::default();
        let cfg = TypographyConfig::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| cfg.apply(ctx));
        let _ = ctx.run(egui::RawInput::default(), |ctx| cfg.apply(ctx));

        let style = ctx.style();
        let heading = style.text_styles.get(&TextStyle::Heading).map(|f| f.size);
        let panel = style.text_styles.get(&panel_title_style()).map(|f| f.size);
        let section = style
            .text_styles
            .get(&section_heading_style())
            .map(|f| f.size);
        let body = style.text_styles.get(&TextStyle::Body).map(|f| f.size);
        let button = style.text_styles.get(&TextStyle::Button).map(|f| f.size);
        let small = style.text_styles.get(&TextStyle::Small).map(|f| f.size);

        assert!(heading > panel && panel > section && section > body);
        assert_eq!(body, button);
        assert!(body > small);
        assert_eq!(
            style
                .text_styles
                .get(&panel_title_style())
                .map(|f| &f.family),
            Some(&ui_bold_family())
        );
    }

    #[test]
    fn all_font_family_slugs_round_trip_and_build_definitions() {
        for ui_font in UiFontFamily::all() {
            assert_eq!(UiFontFamily::from_slug(ui_font.slug()), Some(ui_font));
            for code_font in CodeFontFamily::all() {
                assert_eq!(CodeFontFamily::from_slug(code_font.slug()), Some(code_font));
                let defs = build_font_definitions(ui_font, code_font);
                assert!(defs.families.contains_key(&FontFamily::Proportional));
                assert!(defs.families.contains_key(&ui_bold_family()));
                assert!(defs.families.contains_key(&FontFamily::Monospace));
            }
        }
    }

    #[test]
    fn non_finite_and_out_of_range_sizes_clamp_safely() {
        let mut cfg = TypographyConfig::default();
        cfg.set_ui_size(f32::NAN);
        assert_eq!(cfg.ui_size, DEFAULT_UI_FONT_SIZE);
        cfg.set_ui_size(99.0);
        assert_eq!(cfg.ui_size, MAX_UI_FONT_SIZE);
        cfg.set_ui_size(4.0);
        assert_eq!(cfg.ui_size, MIN_UI_FONT_SIZE);

        cfg.set_code_size(f32::INFINITY);
        assert_eq!(cfg.code_size, DEFAULT_CODE_FONT_SIZE);
        cfg.set_code_size(40.0);
        assert_eq!(cfg.code_size, MAX_CODE_FONT_SIZE);
        cfg.set_code_size(3.0);
        assert_eq!(cfg.code_size, MIN_CODE_FONT_SIZE);
    }
}
