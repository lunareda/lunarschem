// SPDX-License-Identifier: GPL-3.0-or-later
//! Semantic typography scale, bundled SIL OFL-1.1 typefaces, and user font preferences
//! for `ferroschem-ui-egui`.

use std::sync::Arc;

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, TextStyle};
use serde::{Deserialize, Serialize};

use crate::style::layout::{
    TOUCH_LABEL_FLOOR, apply_touch_metrics, apply_touch_spacing, touch_body,
};
use crate::style::theme::UiTheme;

pub use crate::style::text_roles::{
    code_font_id, header_font, label_font, label_mono_font, small_mono_font_id, sub_header_font,
};

/// Minimum allowed UI base font size (points).
pub const MIN_UI_FONT_SIZE: f32 = 10.0;
/// Maximum allowed UI base font size (points).
pub const MAX_UI_FONT_SIZE: f32 = 15.0;
/// Default UI base font size (points).
pub const DEFAULT_UI_FONT_SIZE: f32 = 13.0;
/// The base size used while Compact is on (points).
pub const COMPACT_UI_FONT_SIZE: f32 = 12.0;
/// Slider ranges for the shared size roles (points).
pub const HEADER_SIZE_RANGE: (f32, f32) = (12.0, 22.0);
pub const SUB_HEADER_SIZE_RANGE: (f32, f32) = (11.0, 18.0);
pub const LABEL_SIZE_RANGE: (f32, f32) = (10.0, 15.0);
/// Panel and dialog titles relative to the base size.
const HEADER_SCALE: f32 = 1.12;
/// Start page headings relative to the header size.
const PAGE_HEADING_SCALE: f32 = 1.43;
const SUB_HEADER_SCALE: f32 = 1.07;
const LABEL_SCALE: f32 = 0.85;
const LABEL_FLOOR: f32 = 9.5;

/// Minimum allowed monospace code font size (points).
pub const MIN_CODE_FONT_SIZE: f32 = 11.0;
/// Maximum allowed monospace code font size (points).
pub const MAX_CODE_FONT_SIZE: f32 = 18.0;
/// Default monospace code font size (points).
pub const DEFAULT_CODE_FONT_SIZE: f32 = 14.0;

/// Version of the stored font settings. Version 1 (phase 9) moved the old defaults forward once.
pub const TYPOGRAPHY_VERSION: u32 = 1;

/// Move font settings stored before [`TYPOGRAPHY_VERSION`] forward once: the old 14 pt default
/// becomes 13 pt and the old default font, Inter, becomes egui's built-in font. Other values are
/// kept (sizes are clamped when applied).
pub fn migrate_typography(stored_version: u32, ui_font: &mut String, ui_size: &mut f32) {
    if stored_version >= 1 {
        return;
    }
    if (*ui_size - 14.0).abs() < 0.01 {
        *ui_size = DEFAULT_UI_FONT_SIZE;
    }
    if ui_font.eq_ignore_ascii_case("inter") {
        *ui_font = UiFontFamily::ClassicEgui.slug().to_owned();
    }
}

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
/// The heavier weight of egui's built-in Ubuntu Light, for headings (Ubuntu Font Licence 1.0).
const UBUNTU_MEDIUM_BYTES: &[u8] = include_bytes!("../../assets/fonts/Ubuntu-Medium.ttf");

/// Selectable UI chrome font families (Desktop & Web parity via embedded SIL OFL-1.1 TTFs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiFontFamily {
    Inter,
    IbmPlexSans,
    JetBrainsMono,
    /// egui's built-in Ubuntu Light, with Ubuntu Medium for headings; the default.
    #[default]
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
            Self::ClassicEgui => "egui default (Ubuntu Light)",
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
            "classic_egui"
            | "classic egui"
            | "classic egui (ubuntu)"
            | "egui default (ubuntu light)"
            | "egui"
            | "ubuntu"
            | "classic" => Some(Self::ClassicEgui),
            _ => None,
        }
    }

    /// All built-in UI font options in display order.
    #[must_use]
    pub const fn all() -> [Self; 4] {
        [
            Self::ClassicEgui,
            Self::Inter,
            Self::IbmPlexSans,
            Self::JetBrainsMono,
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
    /// Body size: ordinary text, buttons, menu items and form values.
    pub ui_size: f32,
    pub code_size: f32,
    /// 12 pt with tighter spacing and bars, whatever `ui_size` says.
    #[serde(default)]
    pub compact: bool,
    /// Panel and dialog titles, plot titles; `None` follows the base size.
    #[serde(default)]
    pub header_size: Option<f32>,
    /// Section headings, pane titles and menu group labels; `None` follows the base size.
    #[serde(default)]
    pub sub_header_size: Option<f32>,
    /// Captions, form labels, badges, hints, legend chips and axis labels; `None` follows the base.
    #[serde(default)]
    pub label_size: Option<f32>,
    /// Bigger text and targets while the user is using fingers. Set every
    /// frame from the input, never saved.
    #[serde(skip)]
    pub touch: bool,
}

/// The four shared text sizes every part of the UI reads, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextRoles {
    pub header: f32,
    pub sub_header: f32,
    pub body: f32,
    pub label: f32,
}

impl Default for TypographyConfig {
    fn default() -> Self {
        Self {
            ui_font: UiFontFamily::default(),
            code_font: CodeFontFamily::default(),
            ui_size: DEFAULT_UI_FONT_SIZE,
            code_size: DEFAULT_CODE_FONT_SIZE,
            compact: false,
            header_size: None,
            sub_header_size: None,
            label_size: None,
            touch: false,
        }
    }
}

fn role_size(raw: Option<f32>, range: (f32, f32)) -> Option<f32> {
    raw.filter(|v| v.is_finite())
        .map(|v| v.clamp(range.0, range.1))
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
            compact: self.compact,
            header_size: role_size(self.header_size, HEADER_SIZE_RANGE),
            sub_header_size: role_size(self.sub_header_size, SUB_HEADER_SIZE_RANGE),
            label_size: role_size(self.label_size, LABEL_SIZE_RANGE),
            touch: self.touch,
        }
    }

    /// The base size in use: 12 pt while Compact is on.
    #[must_use]
    pub fn base_size(&self) -> f32 {
        let base = if self.compact {
            COMPACT_UI_FONT_SIZE
        } else {
            self.sanitized().ui_size
        };
        if self.touch { touch_body(base) } else { base }
    }

    /// The shared sizes, each from its own setting or from the base size.
    #[must_use]
    pub fn roles(&self) -> TextRoles {
        let cfg = self.sanitized();
        let body = cfg.base_size();
        TextRoles {
            header: cfg.header_size.unwrap_or((body * HEADER_SCALE).round()),
            sub_header: cfg
                .sub_header_size
                .unwrap_or((body * SUB_HEADER_SCALE).round()),
            body,
            label: cfg
                .label_size
                .unwrap_or((body * LABEL_SCALE).max(LABEL_FLOOR).round())
                .max(if cfg.touch { TOUCH_LABEL_FLOOR } else { 0.0 }),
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
        let roles = self.roles();
        let mut metrics = UiMetrics::from_ui_size(roles.body);
        metrics.caption_size = roles.label;
        metrics.badge_font_size = (roles.label * 0.92).round();
        if self.compact {
            metrics.top_bar_height = (roles.body * 2.2).max(30.0).round();
            metrics.history_bar_height = metrics.top_bar_height;
            metrics.icon_button_height = (roles.body + 6.0).round();
        }
        if self.touch {
            apply_touch_metrics(&mut metrics);
        }
        metrics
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
        let roles = cfg.roles();
        let ui_base = roles.body;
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
                FontId::new(
                    (roles.header * PAGE_HEADING_SCALE).round(),
                    heading_family.clone(),
                ),
            );
            style.text_styles.insert(
                panel_title_style(),
                FontId::new(roles.header, heading_family.clone()),
            );
            style.text_styles.insert(
                section_heading_style(),
                FontId::new(roles.sub_header, heading_family),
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
                FontId::new(roles.label, FontFamily::Proportional),
            );
            if cfg.compact {
                style.spacing.interact_size.y = (ui_base + 6.0).max(18.0);
                style.spacing.item_spacing = egui::vec2(6.0, 3.0);
                style.spacing.button_padding = egui::vec2(4.0, 1.0);
            } else {
                style.spacing.interact_size.y = (ui_base + 8.0).max(20.0);
                style.spacing.item_spacing = egui::vec2(8.0, 3.0);
                style.spacing.button_padding = egui::vec2(4.0, 1.0);
            }
            if cfg.touch {
                apply_touch_spacing(style);
            } else {
                style.interaction.interact_radius =
                    egui::style::Interaction::default().interact_radius;
            }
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
            icon_button_height: (base + 8.0).max(20.0).round(),
            caption_size: (base * LABEL_SCALE).max(LABEL_FLOOR).round(),
            badge_font_size: (base * 0.78).max(9.0).round(),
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
        UiFontFamily::ClassicEgui => {
            defs.font_data.insert(
                "Ubuntu-Medium".to_owned(),
                Arc::new(FontData::from_static(UBUNTU_MEDIUM_BYTES)),
            );
            ("Ubuntu-Light", "Ubuntu-Medium")
        }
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
