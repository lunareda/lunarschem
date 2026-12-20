// SPDX-License-Identifier: GPL-3.0-or-later
//! Lightweight JSON preferences persistence (`prefs.json`) for `ferroschem-desktop`.
//!
//! **Secret boundary (ADR 0007):** API keys and bearer tokens are never stored here.

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use ferroschem_assistant::AiSettings;
use ferroschem_ui_egui::app::startup::StartupLayout;
use ferroschem_ui_egui::{
    CodeFontFamily, DEFAULT_CODE_FONT_SIZE, DEFAULT_UI_FONT_SIZE, FerroSchemUi, NavigationPreset,
    RecentDocEntry, SavedLayout, TYPOGRAPHY_VERSION, UiFontFamily, UiThemeId, WaveformView,
    WorkspacePrefs, migrate_typography,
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
    /// Providers from Preferences > AI. Keys are never part of it.
    pub ai: AiSettings,
    /// Delete saved chats older than this many days; `None` keeps them all.
    pub chat_retention_days: Option<u32>,
    pub auto_fit_on_sim: bool,
    pub probe_after_sim: bool,
    pub show_param_labels: bool,
    /// Helper blocks such as PDK corner selectors drawn as compact badges (issue #15).
    pub compact_helpers: bool,
    /// Keep undo history after a document closes (ADR 0035).
    pub keep_history: bool,
    pub empty_canvas_hint: bool,
    pub show_history_bar: bool,
    pub status_bar: bool,
    pub double_click_popup_editor: bool,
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
    /// Recent and trusted workspaces, and tool paths from Preferences > Tools.
    pub workspaces: WorkspacePrefs,
    /// Look for a new version once a day (ADR 0036).
    pub update_auto_check: bool,
    /// The version the user chose to skip.
    pub update_skipped: Option<String>,
    /// When the last update check started, in seconds since 1970.
    pub update_last_check: Option<u64>,
}

impl Default for DesktopPreferences {
    fn default() -> Self {
        Self {
            theme: UiThemeId::default().slug().to_owned(),
            palette: "match_theme".to_owned(),
            navigation_preset: NavigationPreset::default().slug().to_owned(),
            scroll_zooms: true,
            show_ai_features: false,
            ai: AiSettings::default(),
            chat_retention_days: None,
            auto_fit_on_sim: true,
            probe_after_sim: true,
            show_param_labels: true,
            compact_helpers: false,
            keep_history: true,
            empty_canvas_hint: true,
            show_history_bar: true,
            status_bar: false,
            double_click_popup_editor: true,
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
            workspaces: WorkspacePrefs::default(),
            update_auto_check: true,
            update_skipped: None,
            update_last_check: None,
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
            ai: ui.assistant.settings.clone(),
            chat_retention_days: ui.assistant.history.retention_days,
            auto_fit_on_sim: ui.auto_fit_on_sim,
            probe_after_sim: ui.probe_after_sim,
            show_param_labels: ui.show_param_labels,
            compact_helpers: ui.compact_helpers,
            keep_history: ui.keep_history,
            empty_canvas_hint: ui.empty_canvas_hint,
            show_history_bar: ui.show_history_bar,
            status_bar: ui.status_bar,
            double_click_popup_editor: ui.double_click_popup_editor,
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
            workspaces: ui.workspace_ui.prefs.clone(),
            update_auto_check: ui.app_updates().auto_check(),
            update_skipped: ui.app_updates().skipped(),
            update_last_check: ui.app_updates().last_checked(),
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
        ui.set_ai_settings(self.ai.clone());
        ui.set_chat_retention_days(self.chat_retention_days);
        ui.auto_fit_on_sim = self.auto_fit_on_sim;
        ui.probe_after_sim = self.probe_after_sim;
        ui.show_param_labels = self.show_param_labels;
        ui.set_compact_helpers(self.compact_helpers);
        ui.keep_history = self.keep_history;
        ui.empty_canvas_hint = self.empty_canvas_hint;
        ui.show_history_bar = self.show_history_bar;
        ui.status_bar = self.status_bar;
        ui.double_click_popup_editor = self.double_click_popup_editor;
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
        ui.workspace_ui.prefs.clone_from(&self.workspaces);
        let updates = ui.app_updates();
        updates.set_auto_check(self.update_auto_check);
        updates.set_skipped(self.update_skipped.clone());
        updates.set_last_checked(self.update_last_check);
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
            "ai": serde_json::to_value(&self.ai).unwrap_or(Value::Null),
            "chat_retention_days": self.chat_retention_days,
            "auto_fit_on_sim": self.auto_fit_on_sim,
            "probe_after_sim": self.probe_after_sim,
            "show_param_labels": self.show_param_labels,
            "compact_helpers": self.compact_helpers,
            "keep_history": self.keep_history,
            "empty_canvas_hint": self.empty_canvas_hint,
            "show_history_bar": self.show_history_bar,
            "status_bar": self.status_bar,
            "double_click_popup_editor": self.double_click_popup_editor,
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
            "workspaces": self.workspaces,
            "updates": {
                "auto_check": self.update_auto_check,
                "skipped": self.update_skipped,
                "last_check": self.update_last_check,
            },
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
        // A damaged provider list costs only itself.
        prefs.ai = obj
            .get("ai")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        prefs.chat_retention_days = obj
            .get("chat_retention_days")
            .and_then(Value::as_u64)
            .and_then(|d| u32::try_from(d).ok());
        if let Some(b) = obj.get("auto_fit_on_sim").and_then(Value::as_bool) {
            prefs.auto_fit_on_sim = b;
        }
        if let Some(b) = obj.get("probe_after_sim").and_then(Value::as_bool) {
            prefs.probe_after_sim = b;
        }
        if let Some(b) = obj.get("show_param_labels").and_then(Value::as_bool) {
            prefs.show_param_labels = b;
        }
        if let Some(b) = obj.get("compact_helpers").and_then(Value::as_bool) {
            prefs.compact_helpers = b;
        }
        if let Some(b) = obj.get("keep_history").and_then(Value::as_bool) {
            prefs.keep_history = b;
        }
        if let Some(b) = obj.get("empty_canvas_hint").and_then(Value::as_bool) {
            prefs.empty_canvas_hint = b;
        }
        if let Some(b) = obj.get("show_history_bar").and_then(Value::as_bool) {
            prefs.show_history_bar = b;
        }
        if let Some(b) = obj.get("status_bar").and_then(Value::as_bool) {
            prefs.status_bar = b;
        }
        if let Some(b) = obj
            .get("double_click_popup_editor")
            .and_then(Value::as_bool)
        {
            prefs.double_click_popup_editor = b;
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
        // A damaged workspace list costs only itself.
        prefs.workspaces = obj
            .get("workspaces")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        if let Some(updates) = obj.get("updates").and_then(Value::as_object) {
            if let Some(b) = updates.get("auto_check").and_then(Value::as_bool) {
                prefs.update_auto_check = b;
            }
            prefs.update_skipped = updates
                .get("skipped")
                .and_then(Value::as_str)
                .filter(|v| v.len() <= 64)
                .map(str::to_owned);
            prefs.update_last_check = updates.get("last_check").and_then(Value::as_u64);
        }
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
mod tests;
