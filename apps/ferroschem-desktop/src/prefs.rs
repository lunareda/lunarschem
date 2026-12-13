// SPDX-License-Identifier: GPL-3.0-or-later
//! Lightweight JSON preferences persistence (`prefs.json`) for `ferroschem-desktop`.
//!
//! **Secret boundary (ADR 0007):** API keys and bearer tokens are never stored here.

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use ferroschem_ui_egui::app::startup::StartupLayout;
use ferroschem_ui_egui::{
    CodeFontFamily, DEFAULT_CODE_FONT_SIZE, DEFAULT_UI_FONT_SIZE, FerroSchemUi, NavigationPreset,
    RecentDocEntry, SavedLayout, TYPOGRAPHY_VERSION, UiFontFamily, UiThemeId, WaveformView,
    migrate_typography,
};
use serde_json::{Value, json};

use ferroschem_files::write_file;

const MAX_PREFS_BYTES: u64 = 64 * 1024;
const PREFS_SCHEMA_VERSION: u64 = 1;

/// Persisted UI and typography preferences for the native desktop app.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopPreferences {
    pub theme: String,
    pub palette: String,
    pub navigation_preset: String,
    pub scroll_zooms: bool,
    pub show_ai_features: bool,
    pub auto_fit_on_sim: bool,
    pub empty_canvas_hint: bool,
    pub status_bar: bool,
    pub startup_layout: StartupLayout,
    pub ui_font: String,
    pub code_font: String,
    pub ui_font_size: f32,
    pub code_font_size: f32,
    /// Compact text and spacing, and the shared size roles (`None` follows the base size).
    pub compact: bool,
    pub header_font_size: Option<f32>,
    pub sub_header_font_size: Option<f32>,
    pub label_font_size: Option<f32>,
    /// Panel layout (ADR 0014); absent in older files.
    pub layout: Option<SavedLayout>,
    /// The Start page's recent files; a damaged entry costs that entry only.
    pub recent: Vec<RecentDocEntry>,
    /// Saved waveform views per design path; a damaged view costs that view only.
    pub waveform_views: BTreeMap<String, WaveformView>,
}

impl Default for DesktopPreferences {
    fn default() -> Self {
        Self {
            theme: UiThemeId::default().slug().to_owned(),
            palette: "match_theme".to_owned(),
            navigation_preset: NavigationPreset::default().slug().to_owned(),
            scroll_zooms: true,
            show_ai_features: false,
            auto_fit_on_sim: true,
            empty_canvas_hint: true,
            status_bar: false,
            startup_layout: StartupLayout::default(),
            ui_font: UiFontFamily::default().slug().to_owned(),
            code_font: CodeFontFamily::default().slug().to_owned(),
            ui_font_size: DEFAULT_UI_FONT_SIZE,
            code_font_size: DEFAULT_CODE_FONT_SIZE,
            compact: false,
            header_font_size: None,
            sub_header_font_size: None,
            label_font_size: None,
            layout: None,
            recent: Vec::new(),
            waveform_views: BTreeMap::new(),
        }
    }
}

impl DesktopPreferences {
    /// Capture current preferences from [`FerroSchemUi`].
    #[must_use]
    pub fn from_ui(ui: &FerroSchemUi) -> Self {
        let typo = ui.typography.sanitized();
        Self {
            theme: ui.theme_id.slug().to_owned(),
            palette: ui.palette_choice_slug().to_owned(),
            navigation_preset: ui.navigation.preset.slug().to_owned(),
            scroll_zooms: ui.navigation.scroll_zooms,
            show_ai_features: ui.show_ai_features,
            auto_fit_on_sim: ui.auto_fit_on_sim,
            empty_canvas_hint: ui.empty_canvas_hint,
            status_bar: ui.status_bar,
            startup_layout: ui.startup_layout,
            ui_font: typo.ui_font.slug().to_owned(),
            code_font: typo.code_font.slug().to_owned(),
            ui_font_size: typo.ui_size,
            code_font_size: typo.code_size,
            compact: typo.compact,
            header_font_size: typo.header_size,
            sub_header_font_size: typo.sub_header_size,
            label_font_size: typo.label_size,
            layout: Some(ui.saved_layout()),
            recent: ui.recent_docs.clone(),
            waveform_views: ui.waveform_views.clone(),
        }
    }

    /// Apply loaded preferences onto [`FerroSchemUi`], ignoring unrecognized slugs safely.
    pub fn apply_to_ui(&self, ui: &mut FerroSchemUi) {
        if let Some(theme) = UiThemeId::from_slug(&self.theme) {
            ui.set_theme(theme);
        }
        ui.load_palette_pref(&self.palette);
        if let Some(nav) = NavigationPreset::from_slug(&self.navigation_preset) {
            ui.navigation.apply_preset(nav);
        }
        ui.navigation.scroll_zooms = self.scroll_zooms;
        ui.set_show_ai_features(self.show_ai_features);
        ui.auto_fit_on_sim = self.auto_fit_on_sim;
        ui.empty_canvas_hint = self.empty_canvas_hint;
        ui.status_bar = self.status_bar;
        ui.startup_layout = self.startup_layout;
        if let Some(ui_font) = UiFontFamily::from_slug(&self.ui_font) {
            ui.set_ui_font(ui_font);
        }
        if let Some(code_font) = CodeFontFamily::from_slug(&self.code_font) {
            ui.set_code_font(code_font);
        }
        ui.set_ui_font_size(self.ui_font_size);
        ui.set_code_font_size(self.code_font_size);
        ui.typography.compact = self.compact;
        ui.typography.header_size = self.header_font_size;
        ui.typography.sub_header_size = self.sub_header_font_size;
        ui.typography.label_size = self.label_font_size;
        ui.typography = ui.typography.sanitized();
        // Last: whether the Assistant may open depends on the settings above.
        if let Some(layout) = &self.layout {
            ui.apply_saved_layout(layout);
        }
        if !self.recent.is_empty() {
            ui.set_recent_docs(self.recent.clone());
        }
        ui.waveform_views.clone_from(&self.waveform_views);
    }

    /// Encode as formatted JSON.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        json!({
            "schema_version": PREFS_SCHEMA_VERSION,
            "theme": self.theme,
            "palette": self.palette,
            "navigation_preset": self.navigation_preset,
            "scroll_zooms": self.scroll_zooms,
            "show_ai_features": self.show_ai_features,
            "auto_fit_on_sim": self.auto_fit_on_sim,
            "empty_canvas_hint": self.empty_canvas_hint,
            "status_bar": self.status_bar,
            "startup_layout": self.startup_layout.to_value(),
            "ui_font": self.ui_font,
            "code_font": self.code_font,
            "ui_font_size": self.ui_font_size,
            "code_font_size": self.code_font_size,
            "typography_version": TYPOGRAPHY_VERSION,
            "compact": self.compact,
            "header_font_size": self.header_font_size,
            "sub_header_font_size": self.sub_header_font_size,
            "label_font_size": self.label_font_size,
            "layout": self.layout,
            "recent": self.recent,
            "waveform_views": self.waveform_views,
        })
    }

    /// Decode from JSON, filling missing/invalid fields with safe defaults.
    #[must_use]
    pub fn from_json_value(val: &Value) -> Option<Self> {
        let obj = val.as_object()?;
        let mut prefs = Self::default();
        if let Some(s) = obj.get("theme").and_then(Value::as_str) {
            prefs.theme = s.to_owned();
        }
        if let Some(s) = obj.get("palette").and_then(Value::as_str) {
            prefs.palette = s.to_owned();
        }
        if let Some(s) = obj.get("navigation_preset").and_then(Value::as_str) {
            prefs.navigation_preset = s.to_owned();
        }
        if let Some(b) = obj.get("scroll_zooms").and_then(Value::as_bool) {
            prefs.scroll_zooms = b;
        }
        if let Some(b) = obj.get("show_ai_features").and_then(Value::as_bool) {
            prefs.show_ai_features = b;
        }
        if let Some(b) = obj.get("auto_fit_on_sim").and_then(Value::as_bool) {
            prefs.auto_fit_on_sim = b;
        }
        if let Some(b) = obj.get("empty_canvas_hint").and_then(Value::as_bool) {
            prefs.empty_canvas_hint = b;
        }
        if let Some(b) = obj.get("status_bar").and_then(Value::as_bool) {
            prefs.status_bar = b;
        }
        if let Some(v) = obj.get("startup_layout") {
            prefs.startup_layout = StartupLayout::from_value(v);
        }
        if let Some(s) = obj.get("ui_font").and_then(Value::as_str) {
            prefs.ui_font = s.to_owned();
        }
        if let Some(s) = obj.get("code_font").and_then(Value::as_str) {
            prefs.code_font = s.to_owned();
        }
        if let Some(n) = obj.get("ui_font_size").and_then(Value::as_f64)
            && n.is_finite()
        {
            prefs.ui_font_size = n as f32;
        }
        if let Some(n) = obj.get("code_font_size").and_then(Value::as_f64)
            && n.is_finite()
        {
            prefs.code_font_size = n as f32;
        }
        let size = |key: &str| {
            obj.get(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
                .map(|n| n as f32)
        };
        prefs.compact = obj.get("compact").and_then(Value::as_bool).unwrap_or(false);
        prefs.header_font_size = size("header_font_size");
        prefs.sub_header_font_size = size("sub_header_font_size");
        prefs.label_font_size = size("label_font_size");
        let version = obj
            .get("typography_version")
            .and_then(Value::as_u64)
            .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
        migrate_typography(version, &mut prefs.ui_font, &mut prefs.ui_font_size);
        prefs.layout = obj
            .get("layout")
            .filter(|v| !v.is_null())
            .map(SavedLayout::from_value);
        prefs.recent = obj
            .get("recent")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
            .collect();
        prefs.waveform_views = WaveformView::map_from_value(obj.get("waveform_views"));
        Some(prefs)
    }

    /// Bounded read from `path`, returning `None` if absent, oversized, or malformed.
    #[must_use]
    pub fn load_from_path(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let mut buf = Vec::new();
        file.take(MAX_PREFS_BYTES + 1).read_to_end(&mut buf).ok()?;
        if (buf.len() as u64) > MAX_PREFS_BYTES {
            return None;
        }
        let val: Value = serde_json::from_slice(&buf).ok()?;
        Self::from_json_value(&val)
    }

    /// Persist preferences to `path`, creating parent directories as needed.
    /// The file is replaced whole (see [`write_file`]).
    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("create prefs dir: {e}"))?;
        }
        let bytes = serde_json::to_vec_pretty(&self.to_json_value())
            .map_err(|e| format!("serialize prefs: {e}"))?;
        write_file(path, &bytes).map_err(|e| format!("write prefs: {e}"))
    }
}

/// Default OS config path (`$XDG_CONFIG_HOME/ferroschem/prefs.json` or `~/.config/ferroschem/prefs.json`).
#[must_use]
pub fn default_prefs_path() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join("ferroschem").join("prefs.json"))
    } else if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(PathBuf::from(xdg).join("ferroschem").join("prefs.json"))
    } else {
        env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("ferroschem")
                .join("prefs.json")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferroschem_ui_egui::PanelPlacement;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn round_trips_preferences_and_recovers_safely_from_corrupt_json() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("ferroschem_prefs_test_{nanos}"));
        let path = dir.join("prefs.json");

        let mut ui = FerroSchemUi::new();
        ui.set_theme(UiThemeId::Solarized);
        ui.set_palette_slug("paper");
        ui.set_ui_font(UiFontFamily::IbmPlexSans);
        ui.set_code_font(CodeFontFamily::Hack);
        ui.set_ui_font_size(15.0);
        ui.set_code_font_size(16.0);
        ui.set_show_ai_features(true);

        let captured = DesktopPreferences::from_ui(&ui);
        captured.save_to_path(&path)?;

        let loaded = DesktopPreferences::load_from_path(&path)
            .ok_or_else(|| "expected saved preferences to reload".to_owned())?;
        let mut ui2 = FerroSchemUi::new();
        loaded.apply_to_ui(&mut ui2);
        assert_eq!(ui2.theme_id, UiThemeId::Solarized);
        assert_eq!(ui2.typography.ui_font, UiFontFamily::IbmPlexSans);
        assert_eq!(ui2.typography.code_font, CodeFontFamily::Hack);
        assert!((ui2.typography.ui_size - 15.0).abs() < 1e-4);
        assert!((ui2.typography.code_size - 16.0).abs() < 1e-4);
        assert!(ui2.show_ai_features);

        fs::write(&path, b"{not valid json").map_err(|e| e.to_string())?;
        assert!(DesktopPreferences::load_from_path(&path).is_none());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn an_old_file_without_a_layout_keeps_every_other_preference() -> Result<(), String> {
        let old = json!({
            "schema_version": 1,
            "theme": "solarized",
            "palette": "paper",
            "scroll_zooms": false,
            "ui_font_size": 15.0,
        });
        let loaded = DesktopPreferences::from_json_value(&old).ok_or("old file")?;
        assert_eq!(loaded.layout, None);
        assert_eq!(loaded.palette, "paper");
        assert!(!loaded.scroll_zooms);

        let mut ui = FerroSchemUi::new();
        loaded.apply_to_ui(&mut ui);
        assert_eq!(ui.theme_id, UiThemeId::Solarized);
        assert!(!ui.navigation.scroll_zooms);
        assert!((ui.typography.ui_size - 15.0).abs() < 1e-4);
        // Without a stored layout the panels are as a new app has them.
        assert_eq!(ui.saved_layout(), FerroSchemUi::new().saved_layout());
        Ok(())
    }

    #[test]
    fn old_theme_and_palette_names_open_the_intended_choice() -> Result<(), String> {
        // `ferro_dark` and `dark_ic` were written for everyone who kept the old
        // defaults: they open the new default, with the canvas following it.
        let old = json!({ "theme": "ferro_dark", "palette": "dark_ic" });
        let mut ui = FerroSchemUi::new();
        DesktopPreferences::from_json_value(&old)
            .ok_or("old defaults")?
            .apply_to_ui(&mut ui);
        assert_eq!(ui.theme_id, UiThemeId::FerroSchemDark);
        assert!(ui.canvas_follows_theme());
        ui.set_theme(UiThemeId::Solarized);
        assert_eq!(ui.palette_preset.as_str(), "solarized");

        // A palette someone picked stays fixed when the theme changes.
        let picked = json!({ "theme": "ferro_blue", "palette": "paper" });
        let mut ui = FerroSchemUi::new();
        DesktopPreferences::from_json_value(&picked)
            .ok_or("picked palette")?
            .apply_to_ui(&mut ui);
        assert_eq!(ui.theme_id, UiThemeId::FerroBlue);
        ui.set_theme(UiThemeId::Gruvbox);
        assert_eq!(ui.palette_preset.as_str(), "paper");
        assert_eq!(DesktopPreferences::from_ui(&ui).palette, "paper");
        Ok(())
    }

    #[test]
    fn old_font_defaults_move_forward_once_and_other_sizes_are_clamped() -> Result<(), String> {
        let old = json!({ "ui_font": "inter", "ui_font_size": 14.0 });
        let mut ui = FerroSchemUi::new();
        DesktopPreferences::from_json_value(&old)
            .ok_or("old defaults")?
            .apply_to_ui(&mut ui);
        assert_eq!(ui.typography.ui_font, UiFontFamily::ClassicEgui);
        assert!((ui.typography.ui_size - 13.0).abs() < f32::EPSILON);

        let large = json!({ "ui_font": "ibm_plex_sans", "ui_font_size": 15.0 });
        let mut ui = FerroSchemUi::new();
        DesktopPreferences::from_json_value(&large)
            .ok_or("large")?
            .apply_to_ui(&mut ui);
        assert_eq!(ui.typography.ui_font, UiFontFamily::IbmPlexSans);
        assert!((ui.typography.ui_size - 15.0).abs() < f32::EPSILON);

        // Saved again, the file carries the version, so a later 14 pt choice stays 14.
        ui.set_ui_font_size(14.0);
        ui.set_ui_font(UiFontFamily::Inter);
        let saved = DesktopPreferences::from_ui(&ui).to_json_value();
        let mut again = FerroSchemUi::new();
        DesktopPreferences::from_json_value(&saved)
            .ok_or("saved")?
            .apply_to_ui(&mut again);
        assert_eq!(again.typography.ui_font, UiFontFamily::Inter);
        assert!((again.typography.ui_size - 14.0).abs() < f32::EPSILON);
        Ok(())
    }

    #[test]
    fn a_damaged_layout_keeps_every_other_preference() -> Result<(), String> {
        let damaged = [
            json!({ "version": 1, "panels": [{ "panel": 3 }, "junk"], "active": 5 }),
            json!({ "version": 1, "panels": "many", "dock_size": "wide" }),
            json!({ "version": 1, "panels": [{ "panel": "erc", "pos": "x", "size": {} }] }),
            json!([1, 2]),
        ];
        for layout in damaged {
            let file = json!({
                "theme": "solarized",
                "ui_font_size": 15.0,
                "scroll_zooms": false,
                "layout": layout.clone(),
            });
            let loaded = DesktopPreferences::from_json_value(&file).ok_or("damaged layout")?;
            assert!(loaded.layout.is_some(), "{layout}: a layout is read");
            let mut ui = FerroSchemUi::new();
            loaded.apply_to_ui(&mut ui);
            assert_eq!(ui.theme_id, UiThemeId::Solarized, "{layout}");
            assert!(!ui.navigation.scroll_zooms, "{layout}");
            assert!((ui.typography.ui_size - 15.0).abs() < 1e-4, "{layout}");
        }

        // The other way round: bad values beside a good layout.
        let file = json!({
            "theme": 5,
            "ui_font_size": "big",
            "palette": 7,
            "layout": { "version": 1,
                "panels": [{ "panel": "erc", "open": true, "placement": "right" }] },
        });
        let loaded = DesktopPreferences::from_json_value(&file).ok_or("bad preferences")?;
        let mut ui = FerroSchemUi::new();
        loaded.apply_to_ui(&mut ui);
        assert!(ui.panels.erc.open);
        assert_eq!(ui.panels.erc.placement, PanelPlacement::DockRight);
        Ok(())
    }

    #[test]
    fn a_damaged_recent_list_loads_the_entries_that_are_valid() -> Result<(), String> {
        let file = json!({
            "theme": "solarized",
            "recent": [
                { "id": "/designs/amp.fsch", "name": "amp.fsch", "opened_at": 1_700_000_000, "pinned": true },
                "junk",
                { "name": "no_id.fsch" },
                { "id": "/designs/old.sch", "name": "old.sch" },
            ],
        });
        let loaded = DesktopPreferences::from_json_value(&file).ok_or("damaged recents")?;
        let mut ui = FerroSchemUi::new();
        loaded.apply_to_ui(&mut ui);
        let ids: Vec<&str> = ui.recent_docs.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["/designs/amp.fsch", "/designs/old.sch"]);
        assert!(ui.recent_docs[0].pinned);
        assert_eq!(ui.recent_docs[1].opened_at, 0, "an old entry has no time");
        assert_eq!(ui.theme_id, UiThemeId::Solarized, "the rest still loads");
        Ok(())
    }
}
