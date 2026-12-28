// SPDX-License-Identifier: GPL-3.0-or-later
//! Versioned persistence schemas, async channel, and [`WebStorageBackend`] trait
//! for `lunarschem-web` offline storage (M7 Phase 2, ADR 0008).
//!
//! **Secret boundary (ADR 0007):** Assistant API keys are strictly absent from all
//! persisted structs and are never written to `IndexedDB` or `localStorage`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use lunarschem_assistant::AiSettings;
use lunarschem_ui_egui::app::startup::StartupLayout;
use lunarschem_ui_egui::{
    CodeFontFamily, DEFAULT_CODE_FONT_SIZE, DEFAULT_UI_FONT_SIZE, LunarSchemUi, NavigationPreset,
    RecentDocEntry, SavedLayout, TYPOGRAPHY_VERSION, UiFontFamily, UiThemeId, UnsavedSource,
    WaveformView, WebSimBackendMode, migrate_typography,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::file_io::MAX_WEB_FILE_BYTES;
use crate::library_web::{MAX_WEB_LIBRARIES_BYTES, PersistedLibraryBundle};
use crate::persist::layouts_web::page_of;

/// Current schema version for all persisted JSON records.
pub const STORAGE_SCHEMA_VERSION: u32 = 1;
/// Debounce interval (seconds) after the last UI/document change before flushing to storage.
pub const AUTO_SAVE_DEBOUNCE_SECS: f64 = 0.75;
/// Maximum number of open tabs persisted in `workspace_v1`.
pub const MAX_PERSISTED_TABS: usize = 16;
/// Maximum number of individual saved/recent documents retained in offline storage.
pub const MAX_SAVED_DOCS: usize = 32;
/// Maximum size in bytes accepted for any single decoded JSON storage record.
pub const MAX_STORAGE_RECORD_BYTES: usize = MAX_WEB_FILE_BYTES + 256 * 1024;
/// Maximum byte size of the record of imported libraries. Import keeps their text under
/// [`MAX_WEB_LIBRARIES_BYTES`]; the rest is room for JSON escapes, so that a record that was
/// saved is always read back.
pub(crate) const MAX_LIBRARIES_RECORD_BYTES: usize = 4 * MAX_WEB_LIBRARIES_BYTES;
/// Maximum byte size of a record with the texts of documents. What is stored is kept below it.
pub(crate) const MAX_TEXTS_RECORD_BYTES: usize = 4 * MAX_WEB_FILE_BYTES;
const MAX_PENDING_STORAGE_EVENTS: usize = 64;

/// Storage key for versioned UI preferences.
pub const KEY_PREFS: &str = "prefs_v1";
/// Storage key for versioned open-tab workspace snapshot + recent index.
pub const KEY_WORKSPACE: &str = "workspace_v1";
/// Storage key for versioned companion `.sym`/`.lsym` symbol cache.
pub const KEY_SYMBOLS: &str = "symbols_v1";
/// Storage key for imported browser folder / PDK bundles.
pub const KEY_LIBRARIES: &str = "libraries_v1";

/// Build the storage key for an individual saved/recent document record.
#[must_use]
pub fn doc_storage_key(doc_id: &str) -> String {
    format!("doc:{doc_id}")
}

fn default_true() -> bool {
    true
}

fn default_ui_font_slug() -> String {
    UiFontFamily::default().slug().to_owned()
}

fn default_code_font_slug() -> String {
    CodeFontFamily::default().slug().to_owned()
}

fn default_ui_font_size() -> f32 {
    DEFAULT_UI_FONT_SIZE
}

fn default_code_font_size() -> f32 {
    DEFAULT_CODE_FONT_SIZE
}

/// Versioned UI preferences persisted across browser reloads (strictly no API keys).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedPreferences {
    pub schema_version: u32,
    pub theme: String,
    pub palette: String,
    pub show_grid: bool,
    pub show_pins: bool,
    #[serde(default = "default_true")]
    pub show_param_labels: bool,
    /// Helper blocks such as PDK corner selectors drawn as compact badges (issue #15).
    #[serde(default)]
    pub compact_helpers: bool,
    /// Keep undo history with the stored tabs (ADR 0035).
    #[serde(default = "default_true")]
    pub keep_history: bool,
    pub navigation_preset: String,
    pub scroll_zooms: bool,
    pub show_ai_features: bool,
    /// Providers from Preferences > AI. Keys are never part of it.
    #[serde(default)]
    pub ai: AiSettings,
    /// Delete saved chats older than this many days; `None` keeps them all.
    #[serde(default)]
    pub chat_retention_days: Option<u32>,
    #[serde(default = "default_true")]
    pub auto_fit_on_sim: bool,
    #[serde(default = "default_true")]
    pub probe_after_sim: bool,
    #[serde(default = "default_true")]
    pub empty_canvas_hint: bool,
    #[serde(default = "default_true")]
    pub show_history_bar: bool,
    #[serde(default)]
    pub status_bar: bool,
    #[serde(default = "default_true")]
    pub double_click_popup_editor: bool,
    #[serde(default)]
    pub startup_layout: StartupLayout,
    /// The user's own address of the documentation; `None` is the built-in one.
    #[serde(default)]
    pub docs_address: Option<String>,
    #[serde(default)]
    pub favorite_components: Vec<String>,
    #[serde(default)]
    pub sim_backend_mode: Option<String>,
    #[serde(default)]
    pub sim_bridge_url: Option<String>,
    #[serde(default = "default_ui_font_slug")]
    pub ui_font: String,
    #[serde(default = "default_code_font_slug")]
    pub code_font: String,
    #[serde(default = "default_ui_font_size")]
    pub ui_font_size: f32,
    #[serde(default = "default_code_font_size")]
    pub code_font_size: f32,
    /// 0 for settings stored before phase 9; see `migrate_typography`.
    #[serde(default)]
    pub typography_version: u32,
    #[serde(default)]
    pub compact: bool,
    #[serde(default)]
    pub header_font_size: Option<f32>,
    #[serde(default)]
    pub sub_header_font_size: Option<f32>,
    #[serde(default)]
    pub label_font_size: Option<f32>,
    /// Panel layout (ADR 0014). Reading it never fails.
    #[serde(default)]
    pub layout: Option<SavedLayout>,
    /// Saved waveform views per design path; a damaged view costs that view only.
    #[serde(default)]
    pub waveform_views: BTreeMap<String, WaveformView>,
}

impl Default for PersistedPreferences {
    fn default() -> Self {
        Self {
            schema_version: STORAGE_SCHEMA_VERSION,
            theme: UiThemeId::default().slug().to_owned(),
            palette: lunarschem_ui_egui::app::appearance::MATCH_THEME.to_owned(),
            show_grid: true,
            show_pins: true,
            show_param_labels: true,
            compact_helpers: false,
            keep_history: true,
            navigation_preset: NavigationPreset::default().slug().to_owned(),
            scroll_zooms: true,
            show_ai_features: false,
            ai: AiSettings::default(),
            chat_retention_days: None,
            auto_fit_on_sim: true,
            probe_after_sim: true,
            empty_canvas_hint: true,
            show_history_bar: true,
            status_bar: false,
            double_click_popup_editor: true,
            startup_layout: StartupLayout::default(),
            docs_address: None,
            favorite_components: Vec::new(),
            sim_backend_mode: None,
            sim_bridge_url: None,
            ui_font: default_ui_font_slug(),
            code_font: default_code_font_slug(),
            ui_font_size: DEFAULT_UI_FONT_SIZE,
            code_font_size: DEFAULT_CODE_FONT_SIZE,
            typography_version: TYPOGRAPHY_VERSION,
            compact: false,
            header_font_size: None,
            sub_header_font_size: None,
            label_font_size: None,
            layout: None,
            waveform_views: BTreeMap::new(),
        }
    }
}

impl PersistedPreferences {
    /// Read a stored record field by field, so that one bad value costs only
    /// itself. A record that does not parse, or of another version, is refused.
    pub(crate) fn decode(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_STORAGE_RECORD_BYTES {
            return Err("storage record exceeds maximum byte size".to_owned());
        }
        let stored: Value =
            serde_json::from_str(raw).map_err(|e| format!("corrupt JSON record: {e}"))?;
        let Value::Object(stored) = stored else {
            return Err("preferences are not a JSON object".to_owned());
        };
        let version = stored.get("schema_version").and_then(Value::as_u64);
        if version != Some(u64::from(STORAGE_SCHEMA_VERSION)) {
            return Err(format!("unsupported storage schema_version {version:?}"));
        }
        let mut merged = serde_json::to_value(Self::default()).map_err(|e| e.to_string())?;
        let mut decoded = Self::default();
        for (key, value) in stored {
            // Unknown keys are skipped before the copy below, so that a record
            // full of them costs next to nothing.
            if merged.get(&key).is_none() {
                continue;
            }
            let mut trial = merged.clone();
            if let Some(fields) = trial.as_object_mut() {
                fields.insert(key, value);
            }
            if let Ok(prefs) = Self::deserialize(&trial) {
                decoded = prefs;
                merged = trial;
            }
        }
        Ok(decoded)
    }

    /// Capture current UI preferences from [`LunarSchemUi`].
    #[must_use]
    pub fn from_ui(ui: &LunarSchemUi) -> Self {
        let typo = ui.typography.sanitized();
        Self {
            schema_version: STORAGE_SCHEMA_VERSION,
            theme: ui.theme_id.slug().to_owned(),
            palette: ui.palette_choice_slug().to_owned(),
            show_grid: ui.show_grid,
            show_pins: ui.show_pins,
            show_param_labels: ui.show_param_labels,
            compact_helpers: ui.compact_helpers,
            keep_history: ui.keep_history,
            navigation_preset: ui.navigation.preset.slug().to_owned(),
            scroll_zooms: ui.navigation.scroll_zooms,
            show_ai_features: ui.show_ai_features,
            ai: ui.assistant.settings.clone(),
            chat_retention_days: ui.assistant.history.retention_days,
            auto_fit_on_sim: ui.auto_fit_on_sim,
            probe_after_sim: ui.probe_after_sim,
            empty_canvas_hint: ui.empty_canvas_hint,
            show_history_bar: ui.show_history_bar,
            status_bar: ui.status_bar,
            double_click_popup_editor: ui.double_click_popup_editor,
            startup_layout: ui.startup_layout,
            docs_address: ui.docs.own_address().map(str::to_owned),
            favorite_components: ui.component_picker.favorites.iter().cloned().collect(),
            sim_backend_mode: ui.web_sim.as_ref().map(|c| c.mode.slug().to_owned()),
            sim_bridge_url: ui.web_sim.as_ref().map(|c| c.bridge_url.clone()),
            ui_font: typo.ui_font.slug().to_owned(),
            code_font: typo.code_font.slug().to_owned(),
            ui_font_size: typo.ui_size,
            code_font_size: typo.code_size,
            typography_version: TYPOGRAPHY_VERSION,
            compact: typo.compact,
            header_font_size: typo.header_size,
            sub_header_font_size: typo.sub_header_size,
            label_font_size: typo.label_size,
            layout: Some(ui.saved_layout()),
            waveform_views: ui.waveform_views.clone(),
        }
    }

    /// Apply persisted preferences onto [`LunarSchemUi`], falling back cleanly on unknown slugs.
    pub fn apply_to_ui(&self, ui: &mut LunarSchemUi) {
        if let Some(theme) = UiThemeId::from_slug(&self.theme) {
            ui.set_theme(theme);
        }
        ui.load_palette_pref(&self.palette);
        ui.show_grid = self.show_grid;
        ui.show_pins = self.show_pins;
        ui.show_param_labels = self.show_param_labels;
        ui.set_compact_helpers(self.compact_helpers);
        ui.keep_history = self.keep_history;
        if let Some(preset) = NavigationPreset::from_slug(&self.navigation_preset) {
            ui.navigation.apply_preset(preset);
        }
        ui.navigation.scroll_zooms = self.scroll_zooms;
        ui.set_show_ai_features(self.show_ai_features);
        ui.set_ai_settings(self.ai.clone());
        ui.set_chat_retention_days(self.chat_retention_days);
        ui.auto_fit_on_sim = self.auto_fit_on_sim;
        ui.probe_after_sim = self.probe_after_sim;
        ui.empty_canvas_hint = self.empty_canvas_hint;
        ui.show_history_bar = self.show_history_bar;
        ui.status_bar = self.status_bar;
        ui.double_click_popup_editor = self.double_click_popup_editor;
        ui.startup_layout = self.startup_layout;
        // An address that is no web address leaves the built-in one.
        let _ = ui
            .docs
            .set_address(self.docs_address.as_deref().unwrap_or_default());
        ui.component_picker
            .set_favorites(self.favorite_components.clone());
        let mut ui_font = self.ui_font.clone();
        let mut ui_size = self.ui_font_size;
        migrate_typography(self.typography_version, &mut ui_font, &mut ui_size);
        if let Some(font) = UiFontFamily::from_slug(&ui_font) {
            ui.set_ui_font(font);
        }
        if let Some(code_font) = CodeFontFamily::from_slug(&self.code_font) {
            ui.set_code_font(code_font);
        }
        ui.set_ui_font_size(ui_size);
        ui.set_code_font_size(self.code_font_size);
        ui.typography.compact = self.compact;
        ui.typography.header_size = self.header_font_size;
        ui.typography.sub_header_size = self.sub_header_font_size;
        ui.typography.label_size = self.label_font_size;
        ui.typography = ui.typography.sanitized();
        if let Some(cfg) = ui.web_sim.as_mut() {
            if let Some(mode_slug) = self.sim_backend_mode.as_deref()
                && let Some(mode) = WebSimBackendMode::from_slug(mode_slug)
            {
                cfg.mode = mode;
            }
            if let Some(url) = self.sim_bridge_url.as_deref()
                && !url.trim().is_empty()
            {
                cfg.bridge_url = url.to_owned();
            }
        }
        // Last: whether the Assistant may open depends on the settings above.
        if let Some(layout) = &self.layout {
            ui.apply_saved_layout(layout);
        }
        ui.waveform_views.clone_from(&self.waveform_views);
    }
}

/// One persisted open tab inside [`PersistedWorkspace`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedTab {
    pub title: String,
    pub source_path: Option<String>,
    pub format: String,
    /// The top sheet, the one the tab's file holds.
    pub text: String,
    pub dirty: bool,
    /// Subcircuit sheets with edits in no file yet. Records written before
    /// this field existed read as having none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsaved_sheets: Vec<PersistedSheet>,
    /// The design's other sheets and symbols, as their files hold them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<PersistedSheet>,
    /// The tab is saved in the browser's storage under its path (`persist/designs.rs`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_browser: bool,
    /// The tab's undo history, exported against `text` (ADR 0035). Records
    /// written before this field existed read as having none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Value>,
}

/// One edited subcircuit sheet kept with its tab in [`PersistedTab`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedSheet {
    /// The name the hierarchy refers to the sheet by, such as `subcell.sch`.
    pub name: String,
    pub format: String,
    pub text: String,
}

/// Versioned workspace snapshot (open tabs, active tab, recent entries, and saved-doc LRU list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedWorkspace {
    pub schema_version: u32,
    pub active_tab: usize,
    pub tabs: Vec<PersistedTab>,
    pub recent: Vec<RecentDocEntry>,
    #[serde(default)]
    pub saved_doc_ids: Vec<String>,
    /// Verilog and VHDL files with edits in no file. Records written before this field existed
    /// read as having none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<UnsavedSource>,
}

/// Versioned companion `.sym`/`.lsym` library cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedSymbols {
    pub schema_version: u32,
    pub symbols: BTreeMap<String, String>,
}

/// Versioned imported browser folder / PDK bundles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedLibraries {
    pub schema_version: u32,
    pub bundles: Vec<PersistedLibraryBundle>,
}

/// Versioned standalone document stored under `doc:<id>` so closed `Recent` items can re-open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedSavedDoc {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub format: String,
    pub text: String,
}

/// Asynchronous storage event delivered back to `WebApp::update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebStorageEvent {
    BootstrapLoaded {
        prefs_json: Option<String>,
        workspace_json: Option<String>,
        symbols_json: Option<String>,
        libraries_json: Option<String>,
    },
    DocumentLoaded {
        doc_id: String,
        json: Option<String>,
    },
    WriteComplete {
        key: String,
    },
    /// A record asked for with [`WebStorageBackend::load_key`].
    KeyLoaded {
        key: String,
        value: Option<String>,
    },
    /// A record could not be written.
    WriteFailed {
        key: String,
        message: String,
    },
    /// The answer to [`WebStorageBackend::claim_layouts`].
    LayoutsLeft {
        keys: Vec<String>,
    },
    Error(String),
}

#[derive(Debug, Default)]
struct StorageChannelInner {
    events: Vec<WebStorageEvent>,
    egui_ctx: Option<egui::Context>,
}

/// Frame-safe event channel waking `egui::Context` when `IndexedDB` transactions complete.
#[derive(Debug, Clone, Default)]
pub struct WebStorageChannel {
    inner: Arc<Mutex<StorageChannelInner>>,
}

impl WebStorageChannel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    pub fn push_event(&self, event: WebStorageEvent) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.events.len() >= MAX_PENDING_STORAGE_EVENTS {
                guard.events.remove(0);
            }
            guard.events.push(event);
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    #[must_use]
    pub fn drain_events(&self) -> Vec<WebStorageEvent> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.events)
    }
}

/// Platform-abstracted key-value storage backend (`IndexedDB` on `wasm32`, in-memory fake on native).
pub trait WebStorageBackend {
    fn load_bootstrap(&self, channel: WebStorageChannel);
    fn put_json(&self, key: String, value: String, channel: WebStorageChannel);
    fn load_document(&self, doc_id: String, channel: WebStorageChannel);
    fn delete_key(&self, key: String, channel: WebStorageChannel);
    /// Read one record; answered with [`WebStorageEvent::KeyLoaded`].
    fn load_key(&self, key: String, channel: WebStorageChannel);
    /// Hold the name `page` while this page runs, and take over the layouts of pages that no longer
    /// hold theirs; answered with [`WebStorageEvent::LayoutsLeft`].
    fn claim_layouts(&self, page: String, channel: WebStorageChannel);
}

/// Host-testable in-memory implementation of [`WebStorageBackend`].
#[derive(Debug, Clone, Default)]
pub struct MemoryStorageBackend {
    entries: Arc<Mutex<BTreeMap<String, String>>>,
    write_count: Arc<Mutex<usize>>,
    /// Pages that still run.
    pages: Arc<Mutex<BTreeSet<String>>>,
    /// Why writes fail, when they do.
    refusal: Arc<Mutex<Option<String>>>,
}

impl MemoryStorageBackend {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or overwrite a raw JSON string directly (useful for testing corrupt records).
    pub fn insert_raw(&self, key: impl Into<String>, value: impl Into<String>) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.insert(key.into(), value.into());
        }
    }

    /// Snapshot all currently stored key/value pairs for test assertions.
    #[must_use]
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        self.entries
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Every page that used this storage is closed, as before a reload.
    pub fn close_pages(&self) {
        if let Ok(mut pages) = self.pages.lock() {
            pages.clear();
        }
    }

    /// Let writes fail with `reason`, as when the browser's storage is full.
    pub fn refuse_writes(&self, reason: Option<&str>) {
        if let Ok(mut refusal) = self.refusal.lock() {
            *refusal = reason.map(str::to_owned);
        }
    }

    /// Number of `put_json` calls executed against this backend.
    #[must_use]
    pub fn write_count(&self) -> usize {
        self.write_count.lock().map(|c| *c).unwrap_or(0)
    }
}

impl WebStorageBackend for MemoryStorageBackend {
    fn load_bootstrap(&self, channel: WebStorageChannel) {
        let (prefs_json, workspace_json, symbols_json, libraries_json) = self
            .entries
            .lock()
            .map(|guard| {
                (
                    guard.get(KEY_PREFS).cloned(),
                    guard.get(KEY_WORKSPACE).cloned(),
                    guard.get(KEY_SYMBOLS).cloned(),
                    guard.get(KEY_LIBRARIES).cloned(),
                )
            })
            .unwrap_or((None, None, None, None));
        channel.push_event(WebStorageEvent::BootstrapLoaded {
            prefs_json,
            workspace_json,
            symbols_json,
            libraries_json,
        });
    }

    fn put_json(&self, key: String, value: String, channel: WebStorageChannel) {
        if let Some(message) = self.refusal.lock().ok().and_then(|r| r.clone()) {
            channel.push_event(WebStorageEvent::WriteFailed { key, message });
            return;
        }
        if let Ok(mut guard) = self.entries.lock() {
            guard.insert(key.clone(), value);
        }
        if let Ok(mut count) = self.write_count.lock() {
            *count = count.saturating_add(1);
        }
        channel.push_event(WebStorageEvent::WriteComplete { key });
    }

    fn load_document(&self, doc_id: String, channel: WebStorageChannel) {
        let key = doc_storage_key(&doc_id);
        let json = self
            .entries
            .lock()
            .ok()
            .and_then(|guard| guard.get(&key).cloned());
        channel.push_event(WebStorageEvent::DocumentLoaded { doc_id, json });
    }

    fn delete_key(&self, key: String, _channel: WebStorageChannel) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.remove(&key);
        }
    }

    fn load_key(&self, key: String, channel: WebStorageChannel) {
        let value = self
            .entries
            .lock()
            .ok()
            .and_then(|guard| guard.get(&key).cloned());
        channel.push_event(WebStorageEvent::KeyLoaded { key, value });
    }

    fn claim_layouts(&self, page: String, channel: WebStorageChannel) {
        let (Ok(mut pages), Ok(entries)) = (self.pages.lock(), self.entries.lock()) else {
            return;
        };
        let left = |key: &&String| page_of(key).is_some_and(|owner| !pages.contains(owner));
        let keys: Vec<String> = entries.keys().filter(left).cloned().collect();
        pages.extend(
            keys.iter()
                .filter_map(|key| page_of(key))
                .map(str::to_owned),
        );
        pages.insert(page);
        channel.push_event(WebStorageEvent::LayoutsLeft { keys });
    }
}

/// Decode a schema-versioned JSON storage record of up to `max_bytes`.
pub(crate) fn decode_record_up_to<T>(
    raw: &str,
    max_bytes: usize,
    version_of: impl Fn(&T) -> u32,
) -> Result<T, String>
where
    T: for<'de> Deserialize<'de>,
{
    if raw.len() > max_bytes {
        return Err("storage record exceeds maximum byte size".to_owned());
    }
    let parsed: T = serde_json::from_str(raw).map_err(|e| format!("corrupt JSON record: {e}"))?;
    let version = version_of(&parsed);
    if version != STORAGE_SCHEMA_VERSION {
        return Err(format!("unsupported storage schema_version {version}"));
    }
    Ok(parsed)
}
