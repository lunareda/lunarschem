// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline workspace persistence controller (`WebStorageHost`) for `ferroschem-web`
//! (M7 Phase 2, ADR 0008).
//!
//! Coordinates startup restore, debounced auto-save, corrupt-record recovery, and
//! clickable `Recent` document loading over any [`WebStorageBackend`] (`IndexedDB` on
//! `wasm32`, [`MemoryStorageBackend`] in native unit tests).

use std::collections::BTreeMap;

use ferroschem_ui_egui::{
    AppView, FerroSchemUi, RecentDocEntry, RestoredTabInput, SavedModelImport, SheetFile,
    builtin_samples, infer_export_format,
};

use serde_json::Value;

use crate::chats_web::WebChatHost;
use crate::file_io::{MAX_CACHED_SYMBOLS, MAX_WEB_FILE_BYTES, WebFileIoHost};
use crate::library_web::WebLibraryHost;
use crate::persist::downloaded_models::{self, MODELS_DOC_ID};
pub use crate::persist::layouts_web::MAX_KEPT_LAYOUT_BYTES;
use crate::persist::layouts_web::{LAYOUT_PREFIX, WebLayoutStore};
pub use crate::storage_schema::{
    AUTO_SAVE_DEBOUNCE_SECS, KEY_LIBRARIES, KEY_PREFS, KEY_SYMBOLS, KEY_WORKSPACE,
    MAX_PERSISTED_TABS, MAX_SAVED_DOCS, MAX_STORAGE_RECORD_BYTES, MemoryStorageBackend,
    PersistedLibraries, PersistedPreferences, PersistedSavedDoc, PersistedSheet, PersistedSymbols,
    PersistedTab, PersistedWorkspace, STORAGE_SCHEMA_VERSION, WebStorageBackend, WebStorageChannel,
    WebStorageEvent, doc_storage_key,
};
use crate::storage_schema::{MAX_LIBRARIES_RECORD_BYTES, decode_record, decode_record_up_to};

#[derive(Debug, Clone, PartialEq)]
struct WorkspaceChangeKey {
    prefs: PersistedPreferences,
    tabs: Vec<(u64, u64, String, Option<String>, bool)>,
    sources: Vec<(u64, String)>,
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
            sources: ui.unsaved_sources_key(),
            active_tab: ui.active_tab_index(),
            recent: ui.recent_docs.clone(),
            symbol_cache_version: file_host.symbol_cache_version(),
            library_version: library_host.version(),
        }
    }
}

/// Most text of tabs and edited subcircuit sheets together in the workspace
/// record before further sheets are left out. Half the file limit leaves room
/// for the record's escaping under [`MAX_STORAGE_RECORD_BYTES`].
const MAX_SHEET_TEXT_BYTES: usize = MAX_WEB_FILE_BYTES / 2;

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
    chats: WebChatHost,
    pub(crate) layouts: WebLayoutStore,
    /// Each tab's exported history and its JSON size, by tab id, for the
    /// revision and text it was exported at; exporting again only on change.
    history_cache: BTreeMap<u64, CachedHistory>,
}

/// One tab's history as last exported for storage.
struct CachedHistory {
    revision: u64,
    fingerprint: String,
    history: Option<(Value, usize)>,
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
            history_cache: BTreeMap::new(),
            recovered_corrupt_records: 0,
            last_storage_error: None,
            chats: WebChatHost::default(),
            layouts: WebLayoutStore::new(new_page()),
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

    /// True when every layout with unsaved changes is in browser storage as it is now.
    #[must_use]
    pub fn layouts_stored(&self, ui: &FerroSchemUi) -> bool {
        self.layouts.all_stored(ui)
    }

    /// True while a changed layout waits to be stored, or a stored one to be opened.
    #[must_use]
    pub fn layouts_pending(&self) -> bool {
        self.layouts.is_busy()
    }

    /// Why a layout with unsaved changes is not in browser storage, if one cannot be.
    #[must_use]
    pub fn layout_problem(&self) -> Option<&str> {
        self.layouts.problem()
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
        self.backend
            .claim_layouts(self.layouts.page().to_owned(), self.channel.clone());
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

    /// Fulfill [`ferroschem_ui_egui::PlatformRequest::ChatStore`] from browser storage.
    pub fn handle_chat_request(
        &mut self,
        ui: &mut FerroSchemUi,
        request: ferroschem_assistant::chats::ChatStoreRequest,
    ) {
        self.chats
            .handle(ui, request, self.backend.as_ref(), &self.channel);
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
                    // Model files imported on an earlier visit.
                    self.backend
                        .load_document(MODELS_DOC_ID.to_owned(), self.channel.clone());
                }
                WebStorageEvent::DocumentLoaded { doc_id, json } if doc_id == MODELS_DOC_ID => {
                    if let Some(raw) = json {
                        match downloaded_models::decode(&raw) {
                            Ok(models) => ui.restore_downloaded_models(models),
                            Err(_) => self.recover_corrupt_key(&doc_storage_key(MODELS_DOC_ID)),
                        }
                    }
                }
                WebStorageEvent::DocumentLoaded { doc_id, json } => {
                    self.apply_loaded_recent_doc(ui, file_host, &doc_id, json);
                }
                WebStorageEvent::WriteComplete { key } => {
                    self.last_storage_error = None;
                    self.layouts
                        .written(ui, &key, None, self.backend.as_ref(), &self.channel);
                }
                WebStorageEvent::WriteFailed { key, message } if key.starts_with(LAYOUT_PREFIX) => {
                    let failed = Some(message.as_str());
                    self.layouts
                        .written(ui, &key, failed, self.backend.as_ref(), &self.channel);
                }
                WebStorageEvent::WriteFailed { key, message } => {
                    self.last_storage_error =
                        Some(format!("offline storage write `{key}` failed: {message}"));
                }
                WebStorageEvent::LayoutsLeft { keys } => self.layouts.take_over(keys),
                WebStorageEvent::KeyLoaded { key, value } if key.starts_with(LAYOUT_PREFIX) => {
                    let backend = self.backend.as_ref();
                    self.layouts
                        .open(ui, key, value.as_deref(), backend, &self.channel);
                }
                WebStorageEvent::KeyLoaded { key, value } => {
                    self.chats.deliver_record(
                        ui,
                        &key,
                        value,
                        self.backend.as_ref(),
                        &self.channel,
                    );
                }
                WebStorageEvent::Error(err) => {
                    self.last_storage_error = Some(err);
                }
            }
        }
        // After the workspace, whose restore closes every other tab.
        if self.bootstrap_complete {
            self.layouts.read_next(self.backend.as_ref(), &self.channel);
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
        let layouts = self
            .layouts
            .tick(ui, Some(now_secs), self.backend.as_ref(), &self.channel);
        let workspace = self.tick_workspace(ui, file_host, library_host, now_secs);
        match (layouts, workspace) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn tick_workspace(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &WebFileIoHost,
        library_host: &WebLibraryHost,
        now_secs: f64,
    ) -> Option<f64> {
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
            self.flush_workspace(ui, file_host, library_host);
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
        if !self.bootstrap_complete {
            return;
        }
        self.flush_layouts(ui);
        if self.has_pending_save() {
            self.flush_workspace(ui, file_host, library_host);
        }
    }

    /// Immediately persist all modified storage records (`prefs_v1`, `symbols_v1`,
    /// `libraries_v1`, `workspace_v1`, individual `doc:<id>` records, and unsaved layouts).
    pub fn flush_now(
        &mut self,
        ui: &mut FerroSchemUi,
        file_host: &WebFileIoHost,
        library_host: &WebLibraryHost,
    ) {
        self.flush_layouts(ui);
        self.flush_workspace(ui, file_host, library_host);
    }

    fn flush_layouts(&mut self, ui: &mut FerroSchemUi) {
        self.layouts
            .tick(ui, None, self.backend.as_ref(), &self.channel);
    }

    fn flush_workspace(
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
                || p.sources != current.sources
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

    /// `tab_id`'s history exported against `text`, with its JSON size; taken
    /// from the cache while the tab's revision and text are unchanged.
    fn tab_history(
        &mut self,
        ui: &mut FerroSchemUi,
        tab_id: u64,
        revision: u64,
        text: &str,
    ) -> Option<(Value, usize)> {
        if !ui.keep_history {
            return None;
        }
        let fingerprint = ferroschem_engine::text_fingerprint(text);
        if let Some(cached) = self.history_cache.get(&tab_id)
            && cached.revision == revision
            && cached.fingerprint == fingerprint
        {
            return cached.history.clone();
        }
        let history = ui.tab_history_for_text(tab_id, text).and_then(|history| {
            let len = serde_json::to_string(&history).ok()?.len();
            Some((history, len))
        });
        self.history_cache.insert(
            tab_id,
            CachedHistory {
                revision,
                fingerprint,
                history: history.clone(),
            },
        );
        history
    }

    fn persist_workspace_and_docs(&mut self, ui: &mut FerroSchemUi) {
        let summaries = ui.tab_summaries();
        let mut persisted_tabs: Vec<PersistedTab> =
            Vec::with_capacity(summaries.len().min(MAX_PERSISTED_TABS));

        // Text kept in the workspace record so far. Edited subcircuit sheets
        // are kept only while the record stays well under the size a record
        // may have when read back, since an oversized record is dropped whole.
        let mut stored_bytes = 0usize;

        // A tab's file holds its top sheet, also while a subcircuit is shown:
        // `export_tab_text` exports that sheet, and `file_title` names it.
        // Subcircuit sheets with edits in no file go with the tab, so a
        // reload keeps them (ADR 0015).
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

            stored_bytes = stored_bytes.saturating_add(text.len());
            let mut unsaved_sheets = Vec::new();
            for sheet in ui.unsaved_sheets(summary.id).unwrap_or_default() {
                let after = stored_bytes.saturating_add(sheet.text.len());
                if after > MAX_SHEET_TEXT_BYTES {
                    continue;
                }
                stored_bytes = after;
                unsaved_sheets.push(PersistedSheet {
                    name: sheet.name,
                    format: sheet.format,
                    text: sheet.text,
                });
            }

            // Histories go last, while the record stays in budget.
            let history = self
                .tab_history(ui, summary.id, summary.revision, &text)
                .filter(|(_, len)| stored_bytes.saturating_add(*len) <= MAX_SHEET_TEXT_BYTES)
                .map(|(history, len)| {
                    stored_bytes = stored_bytes.saturating_add(len);
                    history
                });

            persisted_tabs.push(PersistedTab {
                title: summary.file_title,
                source_path: summary.source_path,
                format,
                text,
                dirty: summary.dirty,
                unsaved_sheets,
                history,
            });
        }
        let open: Vec<u64> = ui.tab_summaries().iter().map(|t| t.id).collect();
        self.history_cache.retain(|id, _| open.contains(id));

        let mut sources = ui.unsaved_sources();
        sources.retain(|source| {
            let after = stored_bytes.saturating_add(source.text.len());
            let fits = after <= MAX_SHEET_TEXT_BYTES;
            if fits {
                stored_bytes = after;
            }
            fits
        });
        let workspace = PersistedWorkspace {
            schema_version: STORAGE_SCHEMA_VERSION,
            active_tab: ui
                .active_tab_index()
                .min(persisted_tabs.len().saturating_sub(1)),
            tabs: persisted_tabs,
            recent: ui.recent_docs.clone(),
            saved_doc_ids: self.saved_doc_ids.clone(),
            sources,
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

    /// Keep `models` for the Downloaded library, replacing what was kept.
    pub fn store_downloaded_models(&self, models: &[SavedModelImport]) {
        if let Some(json) = downloaded_models::encode(models) {
            self.backend
                .put_json(doc_storage_key(MODELS_DOC_ID), json, self.channel.clone());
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
            && ui.file_tabs().is_empty()
            && self
                .initial_revision
                .is_none_or(|rev| ui.session.revision() == rev);

        if let Some(raw) = prefs_json {
            match PersistedPreferences::decode(&raw) {
                Ok(prefs) => prefs.apply_to_ui(ui),
                Err(_) => self.recover_corrupt_key(KEY_PREFS),
            }
        }
        // Only on a fresh start: a window the user already worked in keeps its layout.
        if untouched_default {
            ui.apply_startup_layout();
        }

        if let Some(raw) = symbols_json {
            match decode_record::<PersistedSymbols>(&raw, |s| s.schema_version) {
                Ok(sym_record) => file_host.hydrate_symbols(&sym_record.symbols),
                Err(_) => self.recover_corrupt_key(KEY_SYMBOLS),
            }
        }

        if let Some(raw) = libraries_json {
            let read =
                decode_record_up_to::<PersistedLibraries>(&raw, MAX_LIBRARIES_RECORD_BYTES, |l| {
                    l.schema_version
                });
            match read {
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
                                    unsaved_sheets: t
                                        .unsaved_sheets
                                        .into_iter()
                                        .map(|s| SheetFile {
                                            name: s.name,
                                            format: s.format,
                                            text: s.text,
                                        })
                                        .collect(),
                                    history: t.history,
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
                                if ui.tab_count() > 1 || !ui.is_active_blank() {
                                    ui.view = AppView::Workspace;
                                }
                            }
                        }
                        for source in ws.sources {
                            if let Err(err) = ui.recover_source(source, None) {
                                ui.report_error(err);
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

        if untouched_default && ui.tab_count() == 1 && ui.is_active_blank() {
            ui.apply_startup_view();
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

/// A name for this run of the app that no other browser tab has.
fn new_page() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        crate::storage_wasm::new_page()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed).to_string()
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
