// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline workspace persistence controller (`WebStorageHost`) for `ferroschem-web`
//! (M7 Phase 2, ADR 0008).
//!
//! Coordinates startup restore, debounced auto-save, corrupt-record recovery, and
//! clickable `Recent` document loading over any [`WebStorageBackend`] (`IndexedDB` on
//! `wasm32`, [`MemoryStorageBackend`] in native unit tests).

use ferroschem_ui_egui::{
    AppView, FerroSchemUi, RecentDocEntry, RestoredTabInput, builtin_samples, infer_export_format,
};

use crate::file_io::{MAX_CACHED_SYMBOLS, MAX_WEB_FILE_BYTES, WebFileIoHost};
use crate::library_web::WebLibraryHost;
use crate::storage_schema::decode_record;
pub use crate::storage_schema::{
    AUTO_SAVE_DEBOUNCE_SECS, KEY_LIBRARIES, KEY_PREFS, KEY_SYMBOLS, KEY_WORKSPACE,
    MAX_PERSISTED_TABS, MAX_SAVED_DOCS, MAX_STORAGE_RECORD_BYTES, MemoryStorageBackend,
    PersistedLibraries, PersistedPreferences, PersistedSavedDoc, PersistedSymbols, PersistedTab,
    PersistedWorkspace, STORAGE_SCHEMA_VERSION, WebStorageBackend, WebStorageChannel,
    WebStorageEvent, doc_storage_key,
};

#[derive(Debug, Clone, PartialEq)]
struct WorkspaceChangeKey {
    prefs: PersistedPreferences,
    tabs: Vec<(u64, u64, String, Option<String>, bool)>,
    active_tab: usize,
    recent: Vec<RecentDocEntry>,
    symbol_cache_version: u64,
    library_version: u64,
}

impl WorkspaceChangeKey {
    fn capture(
        ui: &FerroSchemUi,
        file_host: &WebFileIoHost,
        library_host: &WebLibraryHost,
    ) -> Self {
        let tabs = ui
            .tab_summaries()
            .into_iter()
            .map(|t| (t.id, t.revision, t.file_title, t.source_path, t.dirty))
            .collect();
        Self {
            prefs: PersistedPreferences::from_ui(ui),
            tabs,
            active_tab: ui.active_tab_index(),
            recent: ui.recent_docs.clone(),
            symbol_cache_version: file_host.symbol_cache_version(),
            library_version: library_host.version(),
        }
    }
}

/// Host controller orchestrating offline startup restore, debounced auto-save,
/// corrupt-record recovery, and clickable `Recent` document loading.
pub struct WebStorageHost {
    backend: Box<dyn WebStorageBackend>,
    channel: WebStorageChannel,
    bootstrap_complete: bool,
    initial_revision: Option<u64>,
    last_observed_key: Option<WorkspaceChangeKey>,
    last_persisted_key: Option<WorkspaceChangeKey>,
    pending_save_since: Option<f64>,
    saved_doc_ids: Vec<String>,
    recovered_corrupt_records: usize,
    last_storage_error: Option<String>,
}

impl Default for WebStorageHost {
    fn default() -> Self {
        Self::new()
    }
}

impl WebStorageHost {
    /// Create a storage host using `IndexedDB` on `wasm32` or [`MemoryStorageBackend`] on native.
    #[must_use]
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        let backend: Box<dyn WebStorageBackend> =
            Box::new(crate::storage_wasm::IndexedDbBackend::new());
        #[cfg(not(target_arch = "wasm32"))]
        let backend: Box<dyn WebStorageBackend> = Box::new(MemoryStorageBackend::new());
        Self::with_backend(backend)
    }

    /// Construct a storage host backed by a caller-supplied [`WebStorageBackend`] (for tests).
    #[must_use]
    pub fn with_backend(backend: Box<dyn WebStorageBackend>) -> Self {
        Self {
            backend,
            channel: WebStorageChannel::new(),
            bootstrap_complete: false,
            initial_revision: None,
            last_observed_key: None,
            last_persisted_key: None,
            pending_save_since: None,
            saved_doc_ids: Vec::new(),
            recovered_corrupt_records: 0,
            last_storage_error: None,
        }
    }

    pub fn set_context(&self, ctx: egui::Context) {
        self.channel.set_context(ctx);
    }

    /// True once the initial asynchronous startup load has settled.
    #[must_use]
    pub const fn is_bootstrap_complete(&self) -> bool {
        self.bootstrap_complete
    }

    /// True when edits/preferences are waiting for the auto-save debounce window to fire.
    #[must_use]
    pub const fn has_pending_save(&self) -> bool {
        self.pending_save_since.is_some()
    }

    /// Number of corrupt storage records detected and cleaned up during this session.
    #[must_use]
    pub const fn recovered_corrupt_records(&self) -> usize {
        self.recovered_corrupt_records
    }

    /// Most recent non-fatal storage error reported by the backend, if any.
    #[must_use]
    pub fn last_storage_error(&self) -> Option<&str> {
        self.last_storage_error.as_deref()
    }

    /// Kick off the asynchronous startup load of preferences, symbols, and workspace tabs.
    pub fn request_bootstrap(&mut self, ui: &FerroSchemUi) {
        self.initial_revision = Some(ui.session.revision());
        self.backend.load_bootstrap(self.channel.clone());
    }

    /// Fulfill [`ferroschem_ui_egui::PlatformRequest::OpenRecent`]: switch immediately if the
    /// document is already open in a tab, otherwise load it asynchronously from offline storage.
    pub fn request_open_recent(&mut self, ui: &mut FerroSchemUi, doc_id: String) {
        if let Some(index) = ui.find_open_recent(&doc_id) {
            ui.reveal_tab(index);
            return;
        }
        self.backend.load_document(doc_id, self.channel.clone());
    }

    /// Drain all settled storage events and apply startup restores or `OpenRecent` loads to `ui`.
    pub fn pump_events(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &mut WebFileIoHost,
        library_host: &mut WebLibraryHost,
    ) -> usize {
        let events = self.channel.drain_events();
        let count = events.len();
        for event in events {
            match event {
                WebStorageEvent::BootstrapLoaded {
                    prefs_json,
                    workspace_json,
                    symbols_json,
                    libraries_json,
                } => {
                    self.apply_bootstrap(
                        ui,
                        file_host,
                        library_host,
                        prefs_json,
                        workspace_json,
                        symbols_json,
                        libraries_json,
                    );
                }
                WebStorageEvent::DocumentLoaded { doc_id, json } => {
                    self.apply_loaded_recent_doc(ui, file_host, &doc_id, json);
                }
                WebStorageEvent::WriteComplete { .. } => {
                    self.last_storage_error = None;
                }
                WebStorageEvent::Error(err) => {
                    self.last_storage_error = Some(err);
                }
            }
        }
        count
    }

    /// Poll workspace changes and flush debounced auto-saves once `AUTO_SAVE_DEBOUNCE_SECS`
    /// have elapsed since the last modification.
    ///
    /// Returns `Some(remaining_secs)` while a debounced save is waiting so the `eframe` loop
    /// can schedule `ctx.request_repaint_after(...)` even when the user stops moving the pointer.
    pub fn tick(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &WebFileIoHost,
        library_host: &WebLibraryHost,
        now_secs: f64,
    ) -> Option<f64> {
        if !self.bootstrap_complete || !now_secs.is_finite() {
            return None;
        }
        let current = WorkspaceChangeKey::capture(ui, file_host, library_host);
        if self.last_observed_key.as_ref() != Some(&current) {
            self.last_observed_key = Some(current);
            self.pending_save_since = Some(now_secs);
        }

        let since = self.pending_save_since?;
        let elapsed = (now_secs - since).max(0.0);
        if elapsed >= AUTO_SAVE_DEBOUNCE_SECS {
            // Not in the middle of a drag or resize; look again shortly.
            if ui.pointer_held() {
                return Some(AUTO_SAVE_DEBOUNCE_SECS);
            }
            self.flush_now(ui, file_host, library_host);
            None
        } else {
            Some((AUTO_SAVE_DEBOUNCE_SECS - elapsed).max(0.05))
        }
    }

    /// Write what still waits for the debounce, when the page loses focus or the
    /// app shuts down. Nothing is written before the startup load has settled,
    /// which would replace the stored records by defaults.
    pub fn flush_pending(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &WebFileIoHost,
        library_host: &WebLibraryHost,
    ) {
        if self.bootstrap_complete && self.has_pending_save() {
            self.flush_now(ui, file_host, library_host);
        }
    }

    /// Immediately persist all modified storage records (`prefs_v1`, `symbols_v1`,
    /// `libraries_v1`, `workspace_v1`, and individual `doc:<id>` records).
    pub fn flush_now(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &WebFileIoHost,
        library_host: &WebLibraryHost,
    ) {
        let current = WorkspaceChangeKey::capture(ui, file_host, library_host);
        let prev = self.last_persisted_key.clone();

        let prefs_changed = prev.as_ref().is_none_or(|p| p.prefs != current.prefs);
        if prefs_changed && let Ok(json) = serde_json::to_string(&current.prefs) {
            self.backend
                .put_json(KEY_PREFS.to_owned(), json, self.channel.clone());
        }

        let symbols_changed = prev
            .as_ref()
            .is_none_or(|p| p.symbol_cache_version != current.symbol_cache_version);
        if symbols_changed {
            let record = PersistedSymbols {
                schema_version: STORAGE_SCHEMA_VERSION,
                symbols: file_host
                    .symbol_cache()
                    .iter()
                    .take(MAX_CACHED_SYMBOLS)
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            };
            if let Ok(json) = serde_json::to_string(&record) {
                self.backend
                    .put_json(KEY_SYMBOLS.to_owned(), json, self.channel.clone());
            }
        }

        let libraries_changed = prev
            .as_ref()
            .is_none_or(|p| p.library_version != current.library_version);
        if libraries_changed {
            let record = PersistedLibraries {
                schema_version: STORAGE_SCHEMA_VERSION,
                bundles: library_host.bundles_snapshot(),
            };
            if let Ok(json) = serde_json::to_string(&record) {
                self.backend
                    .put_json(KEY_LIBRARIES.to_owned(), json, self.channel.clone());
            }
        }

        let workspace_changed = prev.as_ref().is_none_or(|p| {
            p.tabs != current.tabs
                || p.active_tab != current.active_tab
                || p.recent != current.recent
        });
        if workspace_changed {
            self.persist_workspace_and_docs(ui);
        }

        self.last_observed_key = Some(current.clone());
        self.last_persisted_key = Some(current);
        self.pending_save_since = None;
    }

    fn persist_workspace_and_docs(&mut self, ui: &mut FerroSchemUi) {
        let summaries = ui.tab_summaries();
        let mut persisted_tabs: Vec<PersistedTab> =
            Vec::with_capacity(summaries.len().min(MAX_PERSISTED_TABS));

        // A tab's file holds its top sheet, also while a subcircuit is shown:
        // `export_tab_text` exports that sheet, and `file_title` names it.
        for summary in summaries.into_iter().take(MAX_PERSISTED_TABS) {
            let format = summary
                .source_path
                .as_deref()
                .map_or_else(
                    || infer_export_format(&summary.file_title),
                    infer_export_format,
                )
                .to_owned();
            let Ok(text) = ui.export_tab_text(summary.id, &format) else {
                continue;
            };
            if text.len() > MAX_WEB_FILE_BYTES {
                continue;
            }
            let doc_id = summary
                .source_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&summary.file_title)
                .to_owned();

            // Persist individual document so clicking it later in `Recent` restores it even
            // after its tab is closed and the browser reloads.
            if !doc_id.trim().is_empty() {
                let saved_doc = PersistedSavedDoc {
                    schema_version: STORAGE_SCHEMA_VERSION,
                    id: doc_id.clone(),
                    name: summary.file_title.clone(),
                    format: format.clone(),
                    text: text.clone(),
                };
                if let Ok(json) = serde_json::to_string(&saved_doc) {
                    self.record_saved_doc_id(&doc_id);
                    self.backend
                        .put_json(doc_storage_key(&doc_id), json, self.channel.clone());
                }
            }

            persisted_tabs.push(PersistedTab {
                title: summary.file_title,
                source_path: summary.source_path,
                format,
                text,
                dirty: summary.dirty,
            });
        }

        let workspace = PersistedWorkspace {
            schema_version: STORAGE_SCHEMA_VERSION,
            active_tab: ui
                .active_tab_index()
                .min(persisted_tabs.len().saturating_sub(1)),
            tabs: persisted_tabs,
            recent: ui.recent_docs.clone(),
            saved_doc_ids: self.saved_doc_ids.clone(),
        };
        if let Ok(json) = serde_json::to_string(&workspace) {
            self.backend
                .put_json(KEY_WORKSPACE.to_owned(), json, self.channel.clone());
        }
    }

    fn record_saved_doc_id(&mut self, doc_id: &str) {
        self.saved_doc_ids.retain(|existing| existing != doc_id);
        self.saved_doc_ids.insert(0, doc_id.to_owned());
        while self.saved_doc_ids.len() > MAX_SAVED_DOCS {
            if let Some(evicted) = self.saved_doc_ids.pop() {
                self.backend
                    .delete_key(doc_storage_key(&evicted), self.channel.clone());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_bootstrap(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &mut WebFileIoHost,
        library_host: &mut WebLibraryHost,
        prefs_json: Option<String>,
        workspace_json: Option<String>,
        symbols_json: Option<String>,
        libraries_json: Option<String>,
    ) {
        // Capture whether the user already edited or opened anything while the async
        // IndexedDB bootstrap was in flight (before bootstrap itself mutates `ui`).
        let untouched_default = ui.tab_count() == 1
            && !ui.is_active_dirty()
            && self
                .initial_revision
                .is_none_or(|rev| ui.session.revision() == rev);

        if let Some(raw) = prefs_json {
            match PersistedPreferences::decode(&raw) {
                Ok(prefs) => prefs.apply_to_ui(ui),
                Err(_) => self.recover_corrupt_key(KEY_PREFS),
            }
        }

        if let Some(raw) = symbols_json {
            match decode_record::<PersistedSymbols>(&raw, |s| s.schema_version) {
                Ok(sym_record) => file_host.hydrate_symbols(&sym_record.symbols),
                Err(_) => self.recover_corrupt_key(KEY_SYMBOLS),
            }
        }

        if let Some(raw) = libraries_json {
            match decode_record::<PersistedLibraries>(&raw, |l| l.schema_version) {
                Ok(lib_record) => library_host.restore_bundles(ui, lib_record.bundles),
                Err(_) => self.recover_corrupt_key(KEY_LIBRARIES),
            }
        }

        if let Some(raw) = workspace_json {
            match decode_record::<PersistedWorkspace>(&raw, |w| w.schema_version) {
                Ok(ws) => {
                    self.saved_doc_ids =
                        ws.saved_doc_ids.into_iter().take(MAX_SAVED_DOCS).collect();
                    if untouched_default {
                        if !ws.tabs.is_empty() {
                            let companion_vec: Vec<(String, String)> = file_host
                                .symbol_cache()
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect();
                            let inputs: Vec<RestoredTabInput> = ws
                                .tabs
                                .into_iter()
                                .take(MAX_PERSISTED_TABS)
                                .map(|t| RestoredTabInput {
                                    title: t.title,
                                    source_path: t.source_path,
                                    text: t.text,
                                    dirty: t.dirty,
                                })
                                .collect();
                            let expected = inputs.len();
                            let restored =
                                ui.replace_workspace_tabs(inputs, ws.active_tab, &companion_vec);
                            if restored < expected {
                                self.recovered_corrupt_records = self
                                    .recovered_corrupt_records
                                    .saturating_add(expected - restored);
                            }
                            if restored > 0 {
                                ui.fit_to_view();
                            }
                        }
                        if !ws.recent.is_empty() {
                            ui.set_recent_docs(ws.recent);
                        }
                    }
                }
                Err(_) => self.recover_corrupt_key(KEY_WORKSPACE),
            }
        }

        let baseline = WorkspaceChangeKey::capture(ui, file_host, library_host);
        self.last_observed_key = Some(baseline.clone());
        self.last_persisted_key = Some(baseline);
        self.pending_save_since = None;
        self.bootstrap_complete = true;
    }

    fn apply_loaded_recent_doc(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &WebFileIoHost,
        doc_id: &str,
        json: Option<String>,
    ) {
        if let Some(raw) = json {
            match decode_record::<PersistedSavedDoc>(&raw, |d| d.schema_version) {
                Ok(saved) => {
                    match ui.open_document(&saved.name, &saved.text, Some(saved.id.clone())) {
                        Ok(_) => {
                            seed_symbols_into_active(ui, file_host);
                            ui.view = AppView::Workspace;
                            ui.fit_to_view();
                            ui.clear_error();
                            return;
                        }
                        Err(err) => {
                            self.recover_corrupt_key(&doc_storage_key(doc_id));
                            ui.report_error(format!(
                                "stored recent document `{doc_id}` was unreadable and removed: {err}"
                            ));
                            return;
                        }
                    }
                }
                Err(_) => {
                    self.recover_corrupt_key(&doc_storage_key(doc_id));
                }
            }
        }

        if let Some(sample) = builtin_samples()
            .iter()
            .find(|s| s.id == doc_id || s.doc_name == doc_id)
        {
            ui.open_sample(sample);
            ui.fit_to_view();
            ui.clear_error();
            return;
        }

        ui.report_error(format!(
            "recent document `{doc_id}` is not stored in offline browser storage"
        ));
    }

    fn recover_corrupt_key(&mut self, key: &str) {
        self.recovered_corrupt_records = self.recovered_corrupt_records.saturating_add(1);
        self.backend
            .delete_key(key.to_owned(), self.channel.clone());
    }
}

fn seed_symbols_into_active(ui: &mut FerroSchemUi, file_host: &WebFileIoHost) {
    for sample in builtin_samples() {
        for &(sym_name, sym_text) in sample.symbols {
            let _ = ui.register_symbol_text(sym_name, sym_text);
        }
    }
    for (sym_name, sym_text) in file_host.symbol_cache() {
        let _ = ui.register_symbol_text(sym_name, sym_text);
    }
    ui.sync_from_revision();
}

#[cfg(test)]
mod tests {
    use ferroschem_assistant::SecretString;
    use ferroschem_core::Point;
    use ferroschem_render::PalettePreset;
    use ferroschem_ui_egui::{NavigationPreset, PanelId, PanelPlacement, UiThemeId, WireElbowMode};
    use serde_json::json;

    use super::*;
    use crate::bridge::{WebHosts, handle_web_platform_requests};
    use crate::file_io::WebPickedFile;

    const CUSTOM_SYM: &str = "\
v {xschem version=3.4.5 file_version=1.2}
G {}
K {type=resistor
format=\"@name @pinlist @value\"
template=\"name=R1 value=1k\"}
V {}
S {}
E {}
L 4 0 -20 0 20 {}
B 5 -2.5 -22.5 2.5 -17.5 {name=P dir=inout}
B 5 -2.5 17.5 2.5 22.5 {name=M dir=inout}
";

    const CUSTOM_SCH: &str = "\
v {xschem version=3.4.5 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
N 0 -60 0 -20 {lab=VIN}
N 0 20 0 60 {lab=GND}
C {custom_r.sym} 0 0 0 0 {name=R1 value=4.7k}
";

    #[test]
    fn round_trips_preferences_tabs_symbols_and_recent_across_simulated_reload()
    -> Result<(), String> {
        let backend = MemoryStorageBackend::new();
        let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();

        storage.request_bootstrap(&ui);
        assert_eq!(
            storage.pump_events(&mut ui, &mut file_host, &mut lib_host),
            1
        );
        assert!(storage.is_bootstrap_complete());

        ui.set_theme(UiThemeId::Gruvbox);
        ui.set_palette(PalettePreset::Paper);
        ui.set_ui_font(ferroschem_ui_egui::UiFontFamily::IbmPlexSans);
        ui.set_code_font(ferroschem_ui_egui::CodeFontFamily::Hack);
        ui.set_ui_font_size(17.5);
        ui.set_code_font_size(15.0);
        ui.show_grid = false;
        ui.show_pins = false;
        ui.navigation.apply_preset(NavigationPreset::ClassicCad);
        ui.navigation.scroll_zooms = false;
        ui.set_show_ai_features(true);
        ui.component_picker.toggle_favorite("devices/res.sym");
        ui.enable_web_sim();
        if let Some(cfg) = ui.web_sim.as_mut() {
            cfg.mode = ferroschem_ui_egui::WebSimBackendMode::LocalBridge;
            cfg.bridge_url = "http://127.0.0.1:18410".to_owned();
            cfg.bridge_token = "ephemeral-bridge-token".to_owned();
        }
        lib_host.ingest_library_files(
            &mut ui,
            "sky130A".to_owned(),
            vec![WebPickedFile::from_bytes(
                "sky130_fd_pr/nfet.sym",
                CUSTOM_SYM.as_bytes().to_vec(),
                None,
            )],
        )?;

        file_host.ingest_dropped_files(
            &mut ui,
            vec![
                WebPickedFile::from_bytes("amp.sch", CUSTOM_SCH.as_bytes().to_vec(), None),
                WebPickedFile::from_bytes("custom_r.sym", CUSTOM_SYM.as_bytes().to_vec(), None),
            ],
        );
        ui.commit_wire(
            Point::new(0.0, -60.0),
            Point::new(80.0, -60.0),
            WireElbowMode::HorizontalFirst,
        );
        assert!(ui.is_active_dirty());
        assert_eq!(ui.tab_count(), 2);

        storage.flush_now(&mut ui, &file_host, &lib_host);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

        let mut ui2 = FerroSchemUi::new();
        ui2.enable_web_sim();
        let mut file_host2 = WebFileIoHost::new();
        let mut lib_host2 = WebLibraryHost::new();
        let mut storage2 = WebStorageHost::with_backend(Box::new(backend));
        storage2.request_bootstrap(&ui2);
        assert_eq!(
            storage2.pump_events(&mut ui2, &mut file_host2, &mut lib_host2),
            1
        );

        assert_eq!(ui2.theme_id, UiThemeId::Gruvbox);
        assert_eq!(ui2.palette_preset, PalettePreset::Paper);
        assert_eq!(
            ui2.typography.ui_font,
            ferroschem_ui_egui::UiFontFamily::IbmPlexSans
        );
        assert_eq!(
            ui2.typography.code_font,
            ferroschem_ui_egui::CodeFontFamily::Hack
        );
        assert!((ui2.typography.ui_size - 17.5).abs() < 1e-4);
        assert!((ui2.typography.code_size - 15.0).abs() < 1e-4);
        assert!(!ui2.show_grid);
        assert!(!ui2.show_pins);
        assert_eq!(ui2.navigation.preset, NavigationPreset::ClassicCad);
        assert!(!ui2.navigation.scroll_zooms);
        assert!(ui2.show_ai_features);
        assert!(ui2.component_picker.favorites.contains("devices/res.sym"));
        assert_eq!(
            ui2.web_sim.as_ref().map(|c| c.mode),
            Some(ferroschem_ui_egui::WebSimBackendMode::LocalBridge)
        );
        assert_eq!(
            ui2.web_sim.as_ref().map(|c| c.bridge_url.as_str()),
            Some("http://127.0.0.1:18410")
        );
        assert_eq!(
            ui2.web_sim.as_ref().map(|c| c.bridge_token.as_str()),
            Some("")
        );
        assert_eq!(lib_host2.bundle_count(), 1);
        assert_eq!(lib_host2.total_symbol_count(), 1);
        assert_eq!(ui2.tab_count(), 2);
        assert_eq!(ui2.active_tab_index(), 1);
        assert_eq!(ui2.session.document_name.as_deref(), Some("amp.sch"));
        assert!(ui2.is_active_dirty());
        assert_eq!(file_host2.cached_symbol_count(), 1);
        assert!(ui2.session.library.contains_symbol("custom_r.sym"));

        let spice = ui2
            .session
            .execute("netlist.spice", &json!({}))
            .map_err(|e| e.to_string())?;
        assert!(
            spice
                .get("spice")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s.contains("R1 VIN GND 4.7k"))
        );
        Ok(())
    }

    #[test]
    fn debounced_autosave_coalesces_rapid_edits_until_interval_elapses() {
        let backend = MemoryStorageBackend::new();
        let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();

        storage.request_bootstrap(&ui);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
        assert_eq!(backend.write_count(), 0);

        ui.set_theme(UiThemeId::Solarized);
        assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.0).is_some());
        assert!(storage.has_pending_save());
        assert_eq!(backend.write_count(), 0);

        ui.show_grid = false;
        assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.5).is_some());
        assert_eq!(backend.write_count(), 0);

        assert!(storage.tick(&mut ui, &file_host, &lib_host, 2.0).is_some());
        assert_eq!(backend.write_count(), 0);

        assert!(storage.tick(&mut ui, &file_host, &lib_host, 2.30).is_none());
        assert!(!storage.has_pending_save());
        assert!(backend.write_count() > 0);
        let writes_after_flush = backend.write_count();

        assert!(storage.tick(&mut ui, &file_host, &lib_host, 5.0).is_none());
        assert_eq!(backend.write_count(), writes_after_flush);
    }

    #[test]
    fn open_recent_restores_closed_saved_doc_and_falls_back_to_builtin_samples() {
        let backend = MemoryStorageBackend::new();
        let mut hosts = WebHosts {
            storage: WebStorageHost::with_backend(Box::new(backend)),
            ..WebHosts::new()
        };
        let mut ui = FerroSchemUi::new();

        hosts.storage.request_bootstrap(&ui);
        let _ = hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

        hosts.file.ingest_dropped_files(
            &mut ui,
            vec![
                WebPickedFile::from_bytes("amp.sch", CUSTOM_SCH.as_bytes().to_vec(), None),
                WebPickedFile::from_bytes("custom_r.sym", CUSTOM_SYM.as_bytes().to_vec(), None),
            ],
        );
        hosts
            .storage
            .flush_now(&mut ui, &hosts.file, &hosts.library);
        let _ = hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

        assert!(ui.close_tab(1));
        assert_eq!(ui.tab_count(), 1);
        ui.view = AppView::Home;
        ui.request_open_recent("amp.sch");
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(
            hosts
                .storage
                .pump_events(&mut ui, &mut hosts.file, &mut hosts.library),
            1
        );

        assert_eq!(ui.view, AppView::Workspace);
        assert_eq!(ui.tab_count(), 2);
        assert_eq!(ui.session.document_name.as_deref(), Some("amp.sch"));
        assert!(ui.session.library.contains_symbol("custom_r.sym"));
        assert_eq!(ui.last_error(), None);

        assert!(ui.switch_tab(0));
        ui.request_open_recent("amp.sch");
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(ui.tab_count(), 2);
        assert_eq!(ui.session.document_name.as_deref(), Some("amp.sch"));

        ui.request_open_recent("divider.fsch");
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(
            hosts
                .storage
                .pump_events(&mut ui, &mut hosts.file, &mut hosts.library),
            1
        );
        assert_eq!(ui.session.document_name.as_deref(), Some("divider.fsch"));
        assert_eq!(ui.last_error(), None);
    }

    #[test]
    fn corrupt_records_recover_gracefully_without_crashing() {
        let backend = MemoryStorageBackend::new();
        backend.insert_raw(KEY_PREFS, "{ not valid json!!!");
        backend.insert_raw(KEY_SYMBOLS, r#"{"schema_version":999,"symbols":{}}"#);
        backend.insert_raw(
            KEY_WORKSPACE,
            serde_json::to_string(&PersistedWorkspace {
                schema_version: STORAGE_SCHEMA_VERSION,
                active_tab: 1,
                tabs: vec![
                    PersistedTab {
                        title: "broken.fsch".to_owned(),
                        source_path: None,
                        format: "native".to_owned(),
                        text: "(((unterminated".to_owned(),
                        dirty: false,
                    },
                    PersistedTab {
                        title: "good.fsch".to_owned(),
                        source_path: Some("good.fsch".to_owned()),
                        format: "native".to_owned(),
                        text: "(ferroschem_sch (version 1))\n".to_owned(),
                        dirty: true,
                    },
                ],
                recent: vec![RecentDocEntry::new("good.fsch", "good.fsch")],
                saved_doc_ids: Vec::new(),
            })
            .unwrap_or_default(),
        );

        let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();

        storage.request_bootstrap(&ui);
        assert_eq!(
            storage.pump_events(&mut ui, &mut file_host, &mut lib_host),
            1
        );

        assert!(storage.is_bootstrap_complete());
        assert_eq!(storage.recovered_corrupt_records(), 3);
        let snap = backend.snapshot();
        assert!(!snap.contains_key(KEY_PREFS));
        assert!(!snap.contains_key(KEY_SYMBOLS));
        assert_eq!(ui.tab_count(), 1);
        assert_eq!(ui.session.document_name.as_deref(), Some("good.fsch"));
        assert!(ui.is_active_dirty());
    }

    #[test]
    fn storage_never_persists_assistant_api_keys() {
        let backend = MemoryStorageBackend::new();
        let mut hosts = WebHosts {
            storage: WebStorageHost::with_backend(Box::new(backend.clone())),
            ..WebHosts::new()
        };
        let mut ui = FerroSchemUi::new();

        hosts.storage.request_bootstrap(&ui);
        let _ = hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

        let secret = "sk-live-secret-must-never-hit-indexeddb";
        let bridge_secret = "bridge-bearer-token-must-never-hit-indexeddb";
        ui.set_show_ai_features(true);
        ui.save_assistant_api_key(SecretString::new(secret));
        ui.enable_web_sim();
        if let Some(cfg) = ui.web_sim.as_mut() {
            cfg.mode = ferroschem_ui_egui::WebSimBackendMode::LocalBridge;
            cfg.bridge_token = bridge_secret.to_owned();
        }
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert!(ui.assistant.has_api_key());

        hosts
            .storage
            .flush_now(&mut ui, &hosts.file, &hosts.library);
        let _ = hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

        let persisted = backend.snapshot();
        assert!(persisted.contains_key(KEY_PREFS));
        for (k, v) in &persisted {
            assert!(!k.contains(secret), "secret leaked in key `{k}`");
            assert!(!v.contains(secret), "secret leaked in value for `{k}`");
            assert!(
                !k.contains(bridge_secret),
                "bridge token leaked in key `{k}`"
            );
            assert!(
                !v.contains(bridge_secret),
                "bridge token leaked in value for `{k}`"
            );
        }
    }

    #[test]
    fn startup_restore_does_not_clobber_user_edits_made_before_bootstrap_settles() {
        let backend = MemoryStorageBackend::new();
        backend.insert_raw(
            KEY_WORKSPACE,
            serde_json::to_string(&PersistedWorkspace {
                schema_version: STORAGE_SCHEMA_VERSION,
                active_tab: 0,
                tabs: vec![PersistedTab {
                    title: "old_session.fsch".to_owned(),
                    source_path: Some("old_session.fsch".to_owned()),
                    format: "native".to_owned(),
                    text: "(ferroschem_sch (version 1))\n".to_owned(),
                    dirty: false,
                }],
                recent: Vec::new(),
                saved_doc_ids: Vec::new(),
            })
            .unwrap_or_default(),
        );

        let mut storage = WebStorageHost::with_backend(Box::new(backend));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();
        storage.request_bootstrap(&ui);

        ui.open_new_tab();
        assert_eq!(ui.tab_count(), 2);

        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
        assert_eq!(ui.tab_count(), 2);
        assert_eq!(ui.session.document_name.as_deref(), Some("Untitled.fsch"));
    }

    #[test]
    fn saved_doc_index_evicts_oldest_entries_beyond_cap() {
        let backend = MemoryStorageBackend::new();
        let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();
        storage.request_bootstrap(&ui);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

        for i in 0..(MAX_SAVED_DOCS + 4) {
            let name = format!("sheet_{i}.fsch");
            let _ = ui.load_document_text(&name, "(ferroschem_sch (version 1))\n");
            storage.flush_now(&mut ui, &file_host, &lib_host);
            let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
        }

        let snap = backend.snapshot();
        let doc_keys = snap.keys().filter(|k| k.starts_with("doc:")).count();
        assert!(
            doc_keys <= MAX_SAVED_DOCS,
            "expected <= {MAX_SAVED_DOCS} stored docs, found {doc_keys}"
        );
    }

    /// A host that has loaded what `backend` holds, as after a reload.
    fn booted_from(backend: &MemoryStorageBackend) -> (WebStorageHost, FerroSchemUi) {
        let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();
        storage.request_bootstrap(&ui);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
        (storage, ui)
    }

    #[test]
    fn auto_save_inside_a_subcircuit_keeps_the_top_sheet_under_its_own_name() -> Result<(), String>
    {
        // Auto-save used to store the child sheet shown under the parent's path.
        let backend = MemoryStorageBackend::new();
        let (mut storage, mut ui) = booted_from(&backend);
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let top = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
        ui.open_document("top.sch", top, Some("top.sch".to_owned()))?;
        ui.register_schematic_text(
            "subcell.sch",
            "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n",
        )?;
        ui.descend_hierarchy("x1")?;
        ui.commit_wire(
            Point::new(0.0, 200.0),
            Point::new(40.0, 200.0),
            WireElbowMode::HorizontalFirst,
        );
        storage.flush_now(&mut ui, &file_host, &lib_host);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

        let (_, mut reloaded) = booted_from(&backend);
        let restored = reloaded
            .tab_summaries()
            .into_iter()
            .find(|t| t.source_path.as_deref() == Some("top.sch"))
            .ok_or("the tab of top.sch was not restored")?;
        assert_eq!(restored.title, "top.sch");
        let text = reloaded.export_tab_text(restored.id, "xschem")?;
        assert!(text.contains("subcell.sym"), "the top sheet: {text}");
        assert!(!text.contains("lab=SUB"), "not the child sheet: {text}");
        Ok(())
    }

    #[test]
    fn the_panel_layout_survives_a_simulated_reload() -> Result<(), String> {
        let backend = MemoryStorageBackend::new();
        let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();
        storage.request_bootstrap(&ui);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

        ui.set_panel_placement(PanelId::Erc, PanelPlacement::DockBottom);
        ui.open_panel(PanelId::Erc);
        ui.set_panel_placement(PanelId::FindReplace, PanelPlacement::Floating);
        ui.open_panel(PanelId::FindReplace);
        ui.panels.get_mut(PanelId::FindReplace).floating_pos = Some(egui::Pos2::new(200.0, 150.0));
        ui.set_panel_placement(PanelId::Waveforms, PanelPlacement::DockRight);
        ui.open_panel(PanelId::Waveforms);
        storage.flush_now(&mut ui, &file_host, &lib_host);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

        let (_, reloaded) = booted_from(&backend);
        assert_eq!(reloaded.saved_layout(), ui.saved_layout());
        assert_eq!(
            reloaded.panels.get(PanelId::Erc).placement,
            PanelPlacement::DockBottom
        );
        assert!(reloaded.panels.get(PanelId::Erc).open);
        assert_eq!(
            reloaded.panels.get(PanelId::FindReplace).floating_pos,
            Some(egui::Pos2::new(200.0, 150.0))
        );
        Ok(())
    }

    #[test]
    fn a_damaged_layout_keeps_the_other_preferences_and_a_damaged_preference_keeps_the_layout() {
        let backend = MemoryStorageBackend::new();
        backend.insert_raw(
            KEY_PREFS,
            json!({
                "schema_version": 1,
                "theme": "gruvbox",
                "ui_font_size": 17.5,
                "layout": "garbage"
            })
            .to_string(),
        );
        let (_, ui) = booted_from(&backend);
        assert_eq!(ui.theme_id, UiThemeId::Gruvbox);
        assert!((ui.typography.ui_size - 17.5).abs() < 1e-4);
        assert_eq!(ui.saved_layout(), FerroSchemUi::new().saved_layout());

        let backend = MemoryStorageBackend::new();
        backend.insert_raw(
            KEY_PREFS,
            json!({
                "schema_version": 1,
                "theme": 5,
                "ui_font_size": "big",
                "layout": { "version": 1,
                    "panels": [{ "panel": "erc", "open": true, "placement": "right" }] }
            })
            .to_string(),
        );
        let (_, ui) = booted_from(&backend);
        assert!(ui.panels.get(PanelId::Erc).open);
        assert_eq!(
            ui.panels.get(PanelId::Erc).placement,
            PanelPlacement::DockRight
        );
    }

    #[test]
    fn the_api_key_stays_out_of_storage_with_the_assistant_open_in_the_layout() {
        let backend = MemoryStorageBackend::new();
        let mut hosts = WebHosts {
            storage: WebStorageHost::with_backend(Box::new(backend.clone())),
            ..WebHosts::new()
        };
        let mut ui = FerroSchemUi::new();
        hosts.storage.request_bootstrap(&ui);
        let _ = hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

        let secret = "sk-open-assistant-secret-must-not-reach-storage";
        ui.set_show_ai_features(true);
        ui.set_panel_placement(PanelId::Assistant, PanelPlacement::DockLeft);
        ui.open_panel(PanelId::Assistant);
        ui.save_assistant_api_key(SecretString::new(secret));
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert!(ui.panels.assistant.open);

        hosts
            .storage
            .flush_now(&mut ui, &hosts.file, &hosts.library);
        let _ = hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

        let persisted = backend.snapshot();
        assert!(
            persisted
                .get(KEY_PREFS)
                .is_some_and(|v| v.contains("\"layout\""))
        );
        for (k, v) in &persisted {
            assert!(!k.contains(secret), "secret leaked in key `{k}`");
            assert!(!v.contains(secret), "secret leaked in value for `{k}`");
        }
    }

    #[test]
    fn flush_pending_writes_a_waiting_change_at_once_and_writes_nothing_when_nothing_changed() {
        let backend = MemoryStorageBackend::new();
        let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let mut ui = FerroSchemUi::new();

        storage.flush_pending(&mut ui, &file_host, &lib_host);
        assert_eq!(
            backend.write_count(),
            0,
            "nothing before the startup load settles"
        );

        storage.request_bootstrap(&ui);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
        storage.flush_pending(&mut ui, &file_host, &lib_host);
        assert_eq!(backend.write_count(), 0, "nothing changed");

        ui.set_theme(UiThemeId::Solarized);
        assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.0).is_some());
        assert_eq!(backend.write_count(), 0, "still waiting for the debounce");
        storage.flush_pending(&mut ui, &file_host, &lib_host);
        assert!(!storage.has_pending_save());
        assert!(backend.write_count() > 0, "written without waiting");

        let writes = backend.write_count();
        storage.flush_pending(&mut ui, &file_host, &lib_host);
        assert_eq!(
            backend.write_count(),
            writes,
            "nothing pending, nothing written"
        );
    }

    #[test]
    fn a_preferences_record_full_of_unknown_keys_loads_quickly_and_keeps_its_values() {
        let mut record = serde_json::Map::new();
        record.insert("schema_version".to_owned(), json!(1));
        record.insert("theme".to_owned(), json!("gruvbox"));
        record.insert("ui_font_size".to_owned(), json!(17.5));
        for i in 0..20_000 {
            record.insert(format!("unknown_key_{i}"), json!(i));
        }
        let backend = MemoryStorageBackend::new();
        backend.insert_raw(KEY_PREFS, serde_json::Value::Object(record).to_string());

        let started = std::time::Instant::now();
        let (_, ui) = booted_from(&backend);
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "took {took:?}");
        assert_eq!(ui.theme_id, UiThemeId::Gruvbox);
        assert!((ui.typography.ui_size - 17.5).abs() < 1e-4);
    }
}
