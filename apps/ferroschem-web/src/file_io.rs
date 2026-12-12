// SPDX-License-Identifier: GPL-3.0-or-later
//! Browser file I/O adapter for `ferroschem-web` (M7 Phase 1, ADR 0008).
//!
//! Uses progressive enhancement on `wasm32`:
//! - **File System Access API** (`showOpenFilePicker` / `showSaveFilePicker`) when
//!   available, caching per-tab file handles so `Ctrl/Cmd+S` writes back in place.
//! - **Universal fallback** (`<input type="file" multiple>` and `Blob` + `<a download>`)
//!   on browsers or origins without File System Access support.
//!
//! All routing, size bounds (`16 MiB`), UTF-8 validation, multi-file companion symbol
//! registration, and tab dirty-state transitions live in host-testable Rust so `cargo test`
//! verifies them deterministically without a browser.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ferroschem_core::Document;
use ferroschem_ui_egui::{
    AppView, FerroSchemUi, NetlistExportFormat, SheetFile, file_name_from_path,
};

/// Hard cap (16 MiB) on a single schematic/symbol file loaded in the browser,
/// matching `apps/ferroschem-desktop`.
pub const MAX_WEB_FILE_BYTES: usize = 16 * 1024 * 1024;
/// Hard cap (1 MiB) on `.lua`/`.tcl` script files loaded into the Script Console.
pub const MAX_WEB_SCRIPT_BYTES: usize = 1024 * 1024;
/// Maximum number of files accepted in a single open or drag-and-drop batch.
pub const MAX_OPEN_BATCH_FILES: usize = 64;
/// Maximum number of companion symbols cached across tabs in one browser session.
pub const MAX_CACHED_SYMBOLS: usize = 256;
const MAX_PENDING_FILE_EVENTS: usize = 64;

/// Returns `true` when `filename` uses a symbol extension (`.sym` or `.fsym`).
#[must_use]
pub fn is_symbol_filename(filename: &str) -> bool {
    let lower = filename.trim().to_ascii_lowercase();
    lower.ends_with(".sym") || lower.ends_with(".fsym")
}

/// Returns `true` when `filename` uses a schematic extension (`.sch` or `.fsch`).
#[must_use]
pub fn is_schematic_filename(filename: &str) -> bool {
    let lower = filename.trim().to_ascii_lowercase();
    lower.ends_with(".sch") || lower.ends_with(".fsch")
}

/// Origin of a batch of incoming browser files (determines how standalone `.sym`
/// files are handled when a schematic is already open).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebOpenSource {
    /// Opened explicitly via `File -> Open` / `Ctrl+O`.
    FilePicker,
    /// Dropped onto the canvas via OS drag-and-drop.
    DragDrop,
}

/// One raw file picked or dropped in the browser before validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPickedFile {
    pub name: String,
    pub bytes: Vec<u8>,
    /// Opaque JS `FileSystemFileHandle` ID when opened via File System Access API.
    pub handle_id: Option<u32>,
    /// Set when the browser detected `file.size > MAX_WEB_FILE_BYTES` before reading bytes.
    pub declared_size_bytes: Option<u64>,
}

impl WebPickedFile {
    /// Construct a picked/dropped file from raw bytes (commonly used in drag-and-drop and tests).
    #[must_use]
    pub fn from_bytes(name: impl Into<String>, bytes: Vec<u8>, handle_id: Option<u32>) -> Self {
        Self {
            name: name.into(),
            bytes,
            handle_id,
            declared_size_bytes: None,
        }
    }
}

/// Validate size bounds and UTF-8 encoding for a single browser file.
pub fn validate_picked_utf8(file: &WebPickedFile) -> Result<String, String> {
    let display_name = if file.name.trim().is_empty() {
        "untitled.sch"
    } else {
        file.name.as_str()
    };
    let limit_mib = MAX_WEB_FILE_BYTES / (1024 * 1024);
    if let Some(declared) = file.declared_size_bytes
        && declared > MAX_WEB_FILE_BYTES as u64
    {
        return Err(format!(
            "file `{display_name}` exceeds {limit_mib} MiB limit ({declared} bytes)"
        ));
    }
    if file.bytes.len() > MAX_WEB_FILE_BYTES {
        return Err(format!(
            "file `{display_name}` exceeds {limit_mib} MiB limit"
        ));
    }
    String::from_utf8(file.bytes.clone())
        .map_err(|e| format!("file `{display_name}` is not valid UTF-8: {e}"))
}

/// Outgoing browser file I/O action dispatched by [`WebFileIoHost`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebFileAction {
    OpenDialog,
    SaveHandle {
        tab_id: u64,
        save_id: u64,
        handle_id: u32,
        fallback_name: String,
        text: String,
    },
    DownloadSave {
        tab_id: u64,
        save_id: u64,
        filename: String,
        text: String,
    },
    SaveAsDialog {
        tab_id: u64,
        save_id: u64,
        suggested_name: String,
        is_symbol: bool,
        native_text: String,
        xschem_text: String,
    },
    ExportNetlist {
        format: NetlistExportFormat,
        suggested_name: String,
        content: String,
    },
    OpenRawDialog {
        tab_id: u64,
        append: bool,
    },
    OpenScriptDialog,
    DownloadBytes {
        filename: String,
        mime: String,
        bytes: Vec<u8>,
    },
}

/// Completed asynchronous browser file I/O event delivered back to `WebApp::update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebFileEvent {
    Opened {
        source: WebOpenSource,
        files: Vec<WebPickedFile>,
    },
    RawImported {
        tab_id: u64,
        file_name: String,
        bytes: Vec<u8>,
        append: bool,
    },
    ScriptOpened {
        file: WebPickedFile,
    },
    /// `handle_id` is `None` when the file was downloaded, not written.
    Saved {
        tab_id: u64,
        save_id: u64,
        saved_name: String,
        handle_id: Option<u32>,
    },
    SaveCancelled {
        tab_id: u64,
        save_id: u64,
    },
    SaveFailed {
        tab_id: u64,
        save_id: u64,
        message: String,
    },
    ExportedNetlist {
        format: NetlistExportFormat,
        saved_name: String,
    },
    ExportedBytes {
        saved_name: String,
    },
    Cancelled,
    Error(String),
}

#[derive(Debug, Default)]
struct FileChannelInner {
    events: Vec<WebFileEvent>,
    egui_ctx: Option<egui::Context>,
}

/// Frame-safe event channel waking `egui::Context` when browser file promises settle.
#[derive(Debug, Clone, Default)]
pub struct WebFileChannel {
    inner: Arc<Mutex<FileChannelInner>>,
}

impl WebFileChannel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    pub fn push_event(&self, event: WebFileEvent) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.events.len() >= MAX_PENDING_FILE_EVENTS {
                guard.events.remove(0);
            }
            guard.events.push(event);
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    #[must_use]
    pub fn drain_events(&self) -> Vec<WebFileEvent> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.events)
    }
}

type CustomFileDispatcher = Box<dyn Fn(WebFileAction, WebFileChannel)>;

/// Host state managing browser file dialogs, cached File System Access handles,
/// and companion `.sym`/`.fsym` libraries across workspace tabs.
pub struct WebFileIoHost {
    channel: WebFileChannel,
    tab_handles: BTreeMap<u64, u32>,
    symbol_cache: BTreeMap<String, String>,
    schematic_cache: BTreeMap<String, String>,
    symbol_cache_version: u64,
    custom_dispatcher: Option<CustomFileDispatcher>,
}

impl Default for WebFileIoHost {
    fn default() -> Self {
        Self::new()
    }
}

impl WebFileIoHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            channel: WebFileChannel::new(),
            tab_handles: BTreeMap::new(),
            symbol_cache: BTreeMap::new(),
            schematic_cache: BTreeMap::new(),
            symbol_cache_version: 0,
            custom_dispatcher: None,
        }
    }

    /// Construct a host with an injected test dispatcher (used in host-side unit tests).
    #[must_use]
    pub fn with_dispatcher(dispatcher: impl Fn(WebFileAction, WebFileChannel) + 'static) -> Self {
        Self {
            channel: WebFileChannel::new(),
            tab_handles: BTreeMap::new(),
            symbol_cache: BTreeMap::new(),
            schematic_cache: BTreeMap::new(),
            symbol_cache_version: 0,
            custom_dispatcher: Some(Box::new(dispatcher)),
        }
    }

    #[must_use]
    pub fn channel(&self) -> WebFileChannel {
        self.channel.clone()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        self.channel.set_context(ctx);
    }

    /// Returns `true` if `tab_id` is currently bound to a browser `FileSystemFileHandle`.
    #[must_use]
    pub fn has_file_handle(&self, tab_id: u64) -> bool {
        self.tab_handles.contains_key(&tab_id)
    }

    /// Number of companion symbols cached across tabs in this browser session.
    #[must_use]
    pub fn cached_symbol_count(&self) -> usize {
        self.symbol_cache.len()
    }

    /// Borrow the session-scoped companion symbol cache (`name -> source text`).
    #[must_use]
    pub fn symbol_cache(&self) -> &BTreeMap<String, String> {
        &self.symbol_cache
    }

    /// Monotonic version counter incremented whenever `symbol_cache` changes.
    #[must_use]
    pub const fn symbol_cache_version(&self) -> u64 {
        self.symbol_cache_version
    }

    /// Seed cached companion symbols restored from offline `IndexedDB` storage.
    pub fn hydrate_symbols(&mut self, symbols: &BTreeMap<String, String>) {
        let mut changed = false;
        for (name, text) in symbols {
            if self.symbol_cache.len() >= MAX_CACHED_SYMBOLS
                && !self.symbol_cache.contains_key(name)
            {
                break;
            }
            if self.symbol_cache.get(name) != Some(text) {
                self.symbol_cache.insert(name.clone(), text.clone());
                changed = true;
            }
        }
        if changed {
            self.symbol_cache_version = self.symbol_cache_version.saturating_add(1);
        }
    }

    /// Forget any cached browser file handle associated with a closed tab.
    pub fn forget_tab_handle(&mut self, tab_id: u64) {
        if let Some(handle_id) = self.tab_handles.remove(&tab_id) {
            #[cfg(target_arch = "wasm32")]
            crate::file_io_wasm::forget_handle(handle_id);
            #[cfg(not(target_arch = "wasm32"))]
            let _ = handle_id;
        }
    }

    /// Forget any cached browser file handles for tabs that are no longer open in `ui`.
    pub fn prune_closed_tabs(&mut self, ui: &FerroSchemUi) {
        if self.tab_handles.is_empty() {
            return;
        }
        let open_ids: std::collections::BTreeSet<u64> =
            ui.tab_summaries().into_iter().map(|t| t.id).collect();
        let closed: Vec<u64> = self
            .tab_handles
            .keys()
            .copied()
            .filter(|id| !open_ids.contains(id))
            .collect();
        for tab_id in closed {
            self.forget_tab_handle(tab_id);
        }
    }

    /// Dispatch a browser Open File dialog (File System Access API or `<input type="file">`).
    pub fn dispatch_open_dialog(&self) {
        self.dispatch_action(WebFileAction::OpenDialog);
    }

    /// Dispatch a Save operation for `tab_id`: writes directly to its bound
    /// `FileSystemFileHandle` when available, otherwise triggers a browser download.
    pub fn dispatch_save_file(&self, tab_id: u64, save_id: u64, path: String, text: String) {
        if let Some(&handle_id) = self.tab_handles.get(&tab_id) {
            self.dispatch_action(WebFileAction::SaveHandle {
                tab_id,
                save_id,
                handle_id,
                fallback_name: path,
                text,
            });
        } else {
            self.dispatch_action(WebFileAction::DownloadSave {
                tab_id,
                save_id,
                filename: path,
                text,
            });
        }
    }

    /// Hand each edited subcircuit sheet of a save to the browser as a file of
    /// its own name, and keep it as the sheet loaded with the design.
    ///
    /// The browser gives no folder to write next to the design, so the sheets
    /// are downloads, as a design without a file handle is.
    pub fn save_sheet_files(&mut self, sheets: Vec<SheetFile>) {
        for sheet in sheets {
            if self.schematic_cache.len() < MAX_CACHED_SYMBOLS
                || self.schematic_cache.contains_key(&sheet.name)
            {
                self.schematic_cache
                    .insert(sheet.name.clone(), sheet.text.clone());
            }
            let filename = file_name_from_path(&sheet.name).to_owned();
            self.dispatch_download_bytes(
                filename,
                "text/plain".to_owned(),
                sheet.text.into_bytes(),
            );
        }
    }

    /// Dispatch Save As for `tab_id`, pre-exporting both native (`.fsch`/`.fsym`) and
    /// xschem (`.sch`/`.sym`) serializations so the async picker can write the exact
    /// format chosen by the user without blocking or losing user activation.
    pub fn dispatch_save_as(
        &self,
        ui: &mut FerroSchemUi,
        tab_id: u64,
        save_id: u64,
        suggested_name: String,
        is_symbol: bool,
    ) {
        let texts = ui
            .export_tab_text(tab_id, "native")
            .and_then(|native| Ok((native, ui.export_tab_text(tab_id, "xschem")?)));
        let (native_text, xschem_text) = match texts {
            Ok(texts) => texts,
            Err(err) => {
                ui.abandon_save(tab_id, save_id);
                ui.report_error(err);
                return;
            }
        };
        self.dispatch_action(WebFileAction::SaveAsDialog {
            tab_id,
            save_id,
            suggested_name,
            is_symbol,
            native_text,
            xschem_text,
        });
    }

    /// Dispatch netlist download / Save File Picker for `suggested_name` and `format`.
    pub fn dispatch_export_netlist(
        &self,
        format: NetlistExportFormat,
        suggested_name: String,
        content: String,
    ) {
        self.dispatch_action(WebFileAction::ExportNetlist {
            format,
            suggested_name,
            content,
        });
    }

    /// Dispatch a browser binary file picker for `.raw` SPICE waveform files.
    pub fn dispatch_open_raw_dialog(&self, tab_id: u64, append: bool) {
        self.dispatch_action(WebFileAction::OpenRawDialog { tab_id, append });
    }

    /// Dispatch a browser text file picker for `.lua` or `.tcl` Script Console scripts.
    pub fn dispatch_open_script_dialog(&self) {
        self.dispatch_action(WebFileAction::OpenScriptDialog);
    }

    /// Dispatch a browser binary Blob download for `.raw`, `.svg`, or `.png` artifacts.
    pub fn dispatch_download_bytes(&self, filename: String, mime: String, bytes: Vec<u8>) {
        self.dispatch_action(WebFileAction::DownloadBytes {
            filename,
            mime,
            bytes,
        });
    }

    /// Process a batch of files dropped onto the browser canvas (schematics and/or symbols).
    pub fn ingest_dropped_files(&mut self, ui: &mut FerroSchemUi, files: Vec<WebPickedFile>) {
        if files.is_empty() {
            return;
        }
        self.apply_opened_batch(ui, WebOpenSource::DragDrop, files);
    }

    /// Drain all completed browser file events and apply them to `ui`.
    pub fn pump_events(&mut self, ui: &mut FerroSchemUi) -> usize {
        let events = self.channel.drain_events();
        let count = events.len();
        for event in events {
            match event {
                WebFileEvent::Opened { source, files } => {
                    self.apply_opened_batch(ui, source, files);
                }
                WebFileEvent::RawImported {
                    tab_id,
                    file_name,
                    bytes,
                    append,
                } => {
                    ui.deliver_raw_import_to(tab_id, &file_name, &bytes, append, None);
                }
                WebFileEvent::ScriptOpened { file } => {
                    if let Some(declared) = file.declared_size_bytes
                        && declared > MAX_WEB_SCRIPT_BYTES as u64
                    {
                        ui.report_error(format!(
                            "script `{}` exceeds 1 MiB limit ({declared} bytes)",
                            file.name
                        ));
                        continue;
                    }
                    if file.bytes.len() > MAX_WEB_SCRIPT_BYTES {
                        ui.report_error(format!("script `{}` exceeds 1 MiB limit", file.name));
                        continue;
                    }
                    match String::from_utf8(file.bytes) {
                        Ok(code) => ui.deliver_script_file_and_run(&file.name, &code),
                        Err(e) => {
                            ui.report_error(format!(
                                "script `{}` is not valid UTF-8: {e}",
                                file.name
                            ));
                        }
                    }
                }
                WebFileEvent::Saved {
                    tab_id,
                    save_id,
                    saved_name,
                    handle_id,
                } => {
                    // Without a handle the file was only downloaded.
                    let applied = match handle_id {
                        Some(hid) => {
                            let applied = ui.finish_save(tab_id, save_id, Some(saved_name));
                            // An outdated answer must not rebind the tab to its file.
                            if applied {
                                self.tab_handles.insert(tab_id, hid);
                            }
                            applied
                        }
                        None => ui.finish_download(tab_id, save_id, saved_name),
                    };
                    if applied {
                        ui.clear_error();
                    }
                }
                WebFileEvent::SaveCancelled { tab_id, save_id } => {
                    ui.abandon_save(tab_id, save_id);
                }
                WebFileEvent::SaveFailed {
                    tab_id,
                    save_id,
                    message,
                } => {
                    ui.abandon_save(tab_id, save_id);
                    ui.report_error(message);
                }
                WebFileEvent::ExportedNetlist { .. }
                | WebFileEvent::ExportedBytes { .. }
                | WebFileEvent::Cancelled => {}
                WebFileEvent::Error(err) => {
                    ui.report_error(err);
                }
            }
        }
        count
    }

    fn dispatch_action(&self, action: WebFileAction) {
        if let Some(dispatcher) = self.custom_dispatcher.as_ref() {
            dispatcher(action, self.channel.clone());
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            crate::file_io_wasm::dispatch(action, self.channel.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            match action {
                WebFileAction::DownloadSave {
                    tab_id,
                    save_id,
                    filename,
                    ..
                } => {
                    self.channel.push_event(WebFileEvent::Saved {
                        tab_id,
                        save_id,
                        saved_name: filename,
                        handle_id: None,
                    });
                }
                WebFileAction::SaveAsDialog {
                    tab_id,
                    save_id,
                    suggested_name,
                    ..
                } => {
                    self.channel.push_event(WebFileEvent::Saved {
                        tab_id,
                        save_id,
                        saved_name: suggested_name,
                        handle_id: None,
                    });
                }
                WebFileAction::ExportNetlist {
                    format,
                    suggested_name,
                    ..
                } => {
                    self.channel.push_event(WebFileEvent::ExportedNetlist {
                        format,
                        saved_name: suggested_name,
                    });
                }
                WebFileAction::DownloadBytes { filename, .. } => {
                    self.channel.push_event(WebFileEvent::ExportedBytes {
                        saved_name: filename,
                    });
                }
                WebFileAction::SaveHandle {
                    tab_id, save_id, ..
                } => {
                    self.channel.push_event(WebFileEvent::SaveFailed {
                        tab_id,
                        save_id,
                        message: "browser file picker is only available on wasm32 targets"
                            .to_owned(),
                    });
                }
                WebFileAction::OpenDialog
                | WebFileAction::OpenRawDialog { .. }
                | WebFileAction::OpenScriptDialog => {
                    self.channel.push_event(WebFileEvent::Error(
                        "browser file picker is only available on wasm32 targets".to_owned(),
                    ));
                }
            }
        }
    }

    fn apply_opened_batch(
        &mut self,
        ui: &mut FerroSchemUi,
        source: WebOpenSource,
        files: Vec<WebPickedFile>,
    ) {
        if files.is_empty() {
            return;
        }
        if files.len() > MAX_OPEN_BATCH_FILES {
            ui.report_error(format!(
                "cannot open more than {MAX_OPEN_BATCH_FILES} files at once"
            ));
            return;
        }

        // Validate every file before mutating tabs or symbol caches.
        let mut decoded_schematics: Vec<(String, String, Option<u32>)> = Vec::new();
        let mut decoded_symbols: Vec<(String, String, Option<u32>)> = Vec::new();
        for file in &files {
            let text = match validate_picked_utf8(file) {
                Ok(t) => t,
                Err(err) => {
                    ui.report_error(err);
                    return;
                }
            };
            let name = if file.name.trim().is_empty() {
                "dropped.sch".to_owned()
            } else {
                file.name.clone()
            };
            if is_symbol_filename(&name) {
                decoded_symbols.push((name, text, file.handle_id));
            } else {
                decoded_schematics.push((name, text, file.handle_id));
            }
        }

        // Dropping symbols onto an open schematic registers them rather than
        // opening them.
        let symbols_only = decoded_schematics.is_empty();
        let register_onto_active_schematic = source == WebOpenSource::DragDrop
            && ui.view == AppView::Workspace
            && matches!(ui.session.document, Document::Schematic(_));

        // A file that would open a tab, but whose name is taken by a tab with
        // other content, is reported and left out, caches included.
        let mut conflict: Option<String> = None;
        let mut refuse_taken_names = |files: &mut Vec<(String, String, Option<u32>)>| {
            files.retain(|(name, text, _)| match ui.find_open_path(name) {
                Some(index) if !ui.tab_holds_text(index, name, text) => {
                    ui.reveal_tab(index);
                    conflict = Some(format!(
                        "`{name}` is already open. Close that tab to open another file with this name."
                    ));
                    false
                }
                _ => true,
            });
        };
        refuse_taken_names(&mut decoded_schematics);
        if symbols_only && decoded_symbols.len() == 1 && !register_onto_active_schematic {
            refuse_taken_names(&mut decoded_symbols);
        }

        // Cache all incoming symbols first (bounded at MAX_CACHED_SYMBOLS).
        let mut cache_mutated = false;
        for (sym_name, sym_text, _) in &decoded_symbols {
            if (self.symbol_cache.len() < MAX_CACHED_SYMBOLS
                || self.symbol_cache.contains_key(sym_name))
                && self.symbol_cache.get(sym_name) != Some(sym_text)
            {
                self.symbol_cache.insert(sym_name.clone(), sym_text.clone());
                cache_mutated = true;
            }
        }
        if cache_mutated {
            self.symbol_cache_version = self.symbol_cache_version.saturating_add(1);
        }
        for (sch_name, sch_text, _) in &decoded_schematics {
            if self.schematic_cache.len() < MAX_CACHED_SYMBOLS
                || self.schematic_cache.contains_key(sch_name)
            {
                self.schematic_cache
                    .insert(sch_name.clone(), sch_text.clone());
            }
        }

        let mut last_err = conflict;

        if !symbols_only {
            for (doc_name, doc_text, handle_id) in decoded_schematics {
                // A tab already open keeps its own handle: this may be another
                // file of the same name, which saving must not overwrite.
                let was_open = ui.find_open_path(&doc_name).is_some();
                match ui.open_document(&doc_name, &doc_text, Some(doc_name.clone())) {
                    Ok(tab_id) => {
                        if let Some(hid) = handle_id.filter(|_| !was_open) {
                            self.tab_handles.insert(tab_id, hid);
                        }
                        self.register_cached_assets_into_active(ui, &mut last_err);
                        ui.view = AppView::Workspace;
                        ui.fit_to_view();
                    }
                    Err(err) => {
                        last_err = Some(format!("failed to open `{doc_name}`: {err}"));
                    }
                }
            }
        } else if !decoded_symbols.is_empty() {
            // Only symbol files were provided.
            // - Drag-and-drop onto an open schematic registers them as companion symbols.
            // - Explicit File -> Open of a single `.sym`/`.fsym` opens it in a tab so the
            //   user can inspect/view the symbol directly (matching desktop behavior).
            if register_onto_active_schematic || decoded_symbols.len() > 1 {
                for (sym_name, sym_text, _) in decoded_symbols {
                    if let Err(err) = ui.register_symbol_text(&sym_name, &sym_text) {
                        last_err = Some(format!("failed to register symbol `{sym_name}`: {err}"));
                    }
                }
                ui.sync_from_revision();
            } else if let Some((sym_name, sym_text, handle_id)) = decoded_symbols.into_iter().next()
            {
                let was_open = ui.find_open_path(&sym_name).is_some();
                match ui.open_document(&sym_name, &sym_text, Some(sym_name.clone())) {
                    Ok(tab_id) => {
                        if let Some(hid) = handle_id.filter(|_| !was_open) {
                            self.tab_handles.insert(tab_id, hid);
                        }
                        ui.view = AppView::Workspace;
                        ui.fit_to_view();
                    }
                    Err(err) => {
                        last_err = Some(format!("failed to open `{sym_name}`: {err}"));
                    }
                }
            }
        }

        match last_err {
            Some(err) => ui.report_error(err),
            None => ui.clear_error(),
        }
    }

    fn register_cached_assets_into_active(
        &self,
        ui: &mut FerroSchemUi,
        last_err: &mut Option<String>,
    ) {
        for (sym_name, sym_text) in &self.symbol_cache {
            if let Err(err) = ui.register_symbol_text(sym_name, sym_text) {
                *last_err = Some(format!("failed to register symbol `{sym_name}`: {err}"));
            }
        }
        for (sch_name, sch_text) in &self.schematic_cache {
            if let Err(err) = ui.register_schematic_text(sch_name, sch_text) {
                *last_err = Some(format!("failed to register schematic `{sch_name}`: {err}"));
            }
        }
        ui.sync_from_revision();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;
    use crate::bridge::{WebHosts, handle_web_platform_requests};

    const SAMPLE_SYM: &str = "\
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

    const SAMPLE_SCH: &str = "\
v {xschem version=3.4.5 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
N 0 -60 0 -20 {lab=VIN}
N 0 20 0 60 {lab=GND}
C {res.sym} 0 0 0 0 {name=R1 value=10k}
";

    #[test]
    fn validates_utf8_and_size_caps_without_panicking() {
        let ok = WebPickedFile::from_bytes("a.sch", b"v {}\n".to_vec(), None);
        assert!(validate_picked_utf8(&ok).is_ok());

        let bad_utf8 = WebPickedFile::from_bytes("bad.sch", vec![0xff, 0xfe], None);
        assert!(validate_picked_utf8(&bad_utf8).is_err());

        let too_large = WebPickedFile {
            name: "huge.sch".to_owned(),
            bytes: Vec::new(),
            handle_id: None,
            declared_size_bytes: Some((MAX_WEB_FILE_BYTES as u64) + 1),
        };
        assert!(validate_picked_utf8(&too_large).is_err());
    }

    #[test]
    fn open_multi_file_batch_loads_schematic_and_registers_companion_symbols() -> Result<(), String>
    {
        let file_host = WebFileIoHost::with_dispatcher(|action, channel| {
            if matches!(action, WebFileAction::OpenDialog) {
                channel.push_event(WebFileEvent::Opened {
                    source: WebOpenSource::FilePicker,
                    files: vec![
                        WebPickedFile::from_bytes(
                            "amp.sch",
                            SAMPLE_SCH.as_bytes().to_vec(),
                            Some(7),
                        ),
                        WebPickedFile::from_bytes("res.sym", SAMPLE_SYM.as_bytes().to_vec(), None),
                    ],
                });
            }
        });
        let mut hosts = WebHosts {
            file: file_host,
            ..WebHosts::new()
        };

        let mut ui = FerroSchemUi::new();
        let initial_tabs = ui.tab_count();
        ui.request_open_file();
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.file.pump_events(&mut ui), 1);

        assert_eq!(ui.tab_count(), initial_tabs + 1);
        assert_eq!(ui.session.document_name.as_deref(), Some("amp.sch"));
        assert!(hosts.file.has_file_handle(ui.active_tab_id()));
        assert_eq!(hosts.file.cached_symbol_count(), 1);
        assert!(ui.session.library.contains_symbol("res.sym"));
        assert_eq!(ui.last_error(), None);
        assert!(!ui.is_active_dirty());

        // Verify companion symbol resolved properly for SPICE netlisting.
        let spice = ui
            .session
            .execute("netlist.spice", &json!({}))
            .map_err(|e| e.to_string())?;
        assert!(
            spice
                .get("spice")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s.contains("R1 VIN GND 10k"))
        );
        Ok(())
    }

    #[test]
    fn drag_drop_symbol_onto_active_schematic_registers_into_library() {
        let mut file_host = WebFileIoHost::new();
        let mut ui = FerroSchemUi::new();
        let _ = ui.open_document_in_new_tab("board.sch", SAMPLE_SCH, Some("board.sch".to_owned()));
        ui.view = AppView::Workspace;
        assert!(!ui.session.library.contains_symbol("res.sym"));

        file_host.ingest_dropped_files(
            &mut ui,
            vec![WebPickedFile::from_bytes(
                "res.sym",
                SAMPLE_SYM.as_bytes().to_vec(),
                None,
            )],
        );
        assert_eq!(ui.session.document_name.as_deref(), Some("board.sch"));
        assert!(ui.session.library.contains_symbol("res.sym"));
        assert_eq!(ui.last_error(), None);
    }

    #[test]
    fn a_second_file_of_an_open_name_is_reported_not_shown_as_the_first() -> Result<(), String> {
        for source in [WebOpenSource::FilePicker, WebOpenSource::DragDrop] {
            let mut file_host = WebFileIoHost::new();
            let mut ui = FerroSchemUi::new();
            let pick = |text: &str| {
                vec![WebPickedFile::from_bytes(
                    "amp.sch",
                    text.as_bytes().to_vec(),
                    None,
                )]
            };
            file_host.apply_opened_batch(&mut ui, source, pick(SAMPLE_SCH));
            let amp = ui.active_tab_id();
            ui.session
                .execute(
                    "sch.wire.add",
                    &json!({ "a": [0, 100], "b": [40, 100], "route": "direct" }),
                )
                .map_err(|e| e.to_string())?;
            let edited = ui.export_tab_text(amp, "xschem")?;
            assert!(ui.switch_tab(0));
            let tabs = ui.tab_count();

            // The same file again, despite the unsaved edit: just switch.
            file_host.apply_opened_batch(&mut ui, source, pick(SAMPLE_SCH));
            assert_eq!((ui.tab_count(), ui.active_tab_id()), (tabs, amp));
            assert_eq!(ui.last_error(), None, "{source:?}");

            assert!(ui.switch_tab(0));
            let other = "v {xschem version=3.4.8}\nN 0 0 90 0 {lab=OTHER}\n";
            file_host.apply_opened_batch(&mut ui, source, pick(other));
            assert_eq!((ui.tab_count(), ui.active_tab_id()), (tabs, amp));
            assert_eq!(ui.export_tab_text(amp, "xschem")?, edited);
            assert!(ui.is_active_dirty());
            assert_eq!(
                ui.last_error(),
                Some(
                    "`amp.sch` is already open. Close that tab to open another file with this name."
                ),
                "{source:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn save_as_binds_handle_and_subsequent_save_writes_in_place() -> Result<(), String> {
        let observed: Arc<Mutex<Vec<WebFileAction>>> = Arc::new(Mutex::new(Vec::new()));
        let observed_clone = Arc::clone(&observed);

        let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
            if let Ok(mut log) = observed_clone.lock() {
                log.push(action.clone());
            }
            match action {
                WebFileAction::SaveAsDialog {
                    tab_id,
                    save_id,
                    native_text,
                    xschem_text,
                    ..
                } => {
                    assert!(native_text.contains("(ferroschem_sch"));
                    assert!(xschem_text.contains("xschem"));
                    channel.push_event(WebFileEvent::Saved {
                        tab_id,
                        save_id,
                        saved_name: "edited.sch".to_owned(),
                        handle_id: Some(42),
                    });
                }
                WebFileAction::SaveHandle {
                    tab_id,
                    save_id,
                    handle_id,
                    fallback_name,
                    ..
                } => {
                    assert_eq!(handle_id, 42);
                    channel.push_event(WebFileEvent::Saved {
                        tab_id,
                        save_id,
                        saved_name: fallback_name,
                        handle_id: Some(handle_id),
                    });
                }
                _ => {}
            }
        });
        let mut hosts = WebHosts {
            file: file_host,
            ..WebHosts::new()
        };

        let mut ui = FerroSchemUi::new();
        ui.open_new_tab();
        ui.session
            .execute(
                "sch.wire.add",
                &json!({ "a": [0.0, 0.0], "b": [40.0, 0.0], "lab": "N1" }),
            )
            .map_err(|e| e.to_string())?;
        assert!(ui.is_active_dirty());

        // First Save on an untitled tab triggers SaveAsDialog and binds handle 42.
        ui.request_save();
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        assert!(!ui.is_active_dirty());
        assert_eq!(ui.session.document_name.as_deref(), Some("edited.sch"));
        assert!(hosts.file.has_file_handle(ui.active_tab_id()));

        // Edit again -> subsequent Save uses SaveHandle(42) directly without SaveAsDialog.
        ui.session
            .execute(
                "sch.wire.add",
                &json!({ "a": [40.0, 0.0], "b": [80.0, 0.0], "lab": "N2" }),
            )
            .map_err(|e| e.to_string())?;
        assert!(ui.is_active_dirty());

        ui.request_save();
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        assert!(!ui.is_active_dirty());

        let log = observed.lock().map_err(|e| e.to_string())?;
        assert_eq!(log.len(), 2);
        assert!(matches!(log[0], WebFileAction::SaveAsDialog { .. }));
        assert!(matches!(
            log[1],
            WebFileAction::SaveHandle { handle_id: 42, .. }
        ));
        Ok(())
    }

    #[test]
    fn save_then_close_closes_for_a_written_file_but_not_for_a_download() -> Result<(), String> {
        for handle_id in [Some(5), None] {
            let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
                if let WebFileAction::SaveAsDialog {
                    tab_id, save_id, ..
                } = action
                {
                    channel.push_event(WebFileEvent::Saved {
                        tab_id,
                        save_id,
                        saved_name: "kept.fsch".to_owned(),
                        handle_id,
                    });
                }
            });
            let mut hosts = WebHosts {
                file: file_host,
                ..WebHosts::new()
            };
            let mut ui = FerroSchemUi::new();
            ui.open_new_tab();
            ui.session
                .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
                .map_err(|e| e.to_string())?;
            assert!(!ui.request_close_tab(1));
            // Enter answers the question with Save.
            let ctx = egui::Context::default();
            let enter = egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [Vec::new(), vec![enter]] {
                let input = egui::RawInput {
                    events,
                    ..egui::RawInput::default()
                };
                let _ = ctx.run(input, |ctx| ui.ui(ctx));
            }
            handle_web_platform_requests(&mut ui, &mut hosts);
            assert_eq!(hosts.file.pump_events(&mut ui), 1);
            let notices = ui.toasts.texts().collect::<Vec<_>>();
            if handle_id.is_some() {
                assert_eq!(ui.tab_count(), 1);
                assert!(notices.is_empty(), "{notices:?}");
            } else {
                assert_eq!(ui.tab_count(), 2);
                assert!(!ui.is_active_dirty());
                assert_eq!(
                    notices,
                    ["Downloaded kept.fsch. Check the file, then close the tab."]
                );
                // Saved, so closing now asks nothing.
                assert!(ui.request_close_tab(1));
            }
        }
        Ok(())
    }

    #[test]
    fn save_as_that_is_cancelled_or_fails_leaves_the_tab_changed() -> Result<(), String> {
        for failure in [None, Some("disk full")] {
            let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
                if let WebFileAction::SaveAsDialog {
                    tab_id, save_id, ..
                } = action
                {
                    channel.push_event(match failure {
                        None => WebFileEvent::SaveCancelled { tab_id, save_id },
                        Some(message) => WebFileEvent::SaveFailed {
                            tab_id,
                            save_id,
                            message: message.to_owned(),
                        },
                    });
                }
            });
            let mut hosts = WebHosts {
                file: file_host,
                ..WebHosts::new()
            };
            let mut ui = FerroSchemUi::new();
            ui.session
                .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
                .map_err(|e| e.to_string())?;
            ui.request_save();
            handle_web_platform_requests(&mut ui, &mut hosts);
            assert_eq!(hosts.file.pump_events(&mut ui), 1);
            assert!(ui.is_active_dirty());
            assert_eq!(ui.last_error(), failure);
        }
        Ok(())
    }

    #[test]
    fn export_netlist_opens_preview_and_dispatches_download() {
        let exported: Arc<Mutex<Vec<(NetlistExportFormat, String)>>> =
            Arc::new(Mutex::new(Vec::new()));
        let exported_clone = Arc::clone(&exported);

        let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
            if let WebFileAction::ExportNetlist {
                format,
                suggested_name,
                content,
            } = action
            {
                assert!(content.contains("R1"));
                if let Ok(mut list) = exported_clone.lock() {
                    list.push((format, suggested_name.clone()));
                }
                channel.push_event(WebFileEvent::ExportedNetlist {
                    format,
                    saved_name: suggested_name,
                });
            }
        });
        let mut hosts = WebHosts {
            file: file_host,
            ..WebHosts::new()
        };

        let mut ui = FerroSchemUi::new();
        ui.request_export_netlist(NetlistExportFormat::Spice);
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        assert!(ui.panels.netlist.open);
        assert!(
            ui.netlist_preview
                .text
                .as_deref()
                .is_some_and(|s| s.contains("R1"))
        );
        assert_eq!(exported.lock().map(|v| v.len()).ok(), Some(1));
    }

    #[test]
    fn cancelled_picker_produces_no_error_toast() {
        let file_host = WebFileIoHost::with_dispatcher(|_, channel| {
            channel.push_event(WebFileEvent::Cancelled);
        });
        let mut hosts = WebHosts {
            file: file_host,
            ..WebHosts::new()
        };
        let mut ui = FerroSchemUi::new();
        ui.request_open_file();
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        assert_eq!(ui.last_error(), None);
    }

    #[test]
    fn invalid_batch_leaves_existing_tabs_untouched_and_reports_error() {
        let mut file_host = WebFileIoHost::new();
        let mut ui = FerroSchemUi::new();
        let initial_tabs = ui.tab_count();
        let initial_doc = ui.session.document_name.clone();

        file_host.ingest_dropped_files(
            &mut ui,
            vec![
                WebPickedFile::from_bytes("good.sch", SAMPLE_SCH.as_bytes().to_vec(), None),
                WebPickedFile::from_bytes("corrupt.sch", vec![0xff, 0xfe, 0xfd], None),
            ],
        );

        assert_eq!(ui.tab_count(), initial_tabs);
        assert_eq!(ui.session.document_name, initial_doc);
        assert!(
            ui.last_error()
                .is_some_and(|msg| msg.contains("corrupt.sch"))
        );
    }

    #[test]
    fn opening_single_symbol_via_picker_opens_symbol_tab_and_caches_for_future_schematics() {
        let mut file_host = WebFileIoHost::new();
        let mut ui = FerroSchemUi::new();

        file_host.channel().push_event(WebFileEvent::Opened {
            source: WebOpenSource::FilePicker,
            files: vec![WebPickedFile::from_bytes(
                "res.sym",
                SAMPLE_SYM.as_bytes().to_vec(),
                Some(9),
            )],
        });
        assert_eq!(file_host.pump_events(&mut ui), 1);
        assert!(matches!(ui.session.document, Document::Symbol(_)));
        assert_eq!(ui.session.document_name.as_deref(), Some("res.sym"));
        assert_eq!(file_host.cached_symbol_count(), 1);
        let sym_tab_id = ui.active_tab_id();
        assert!(file_host.has_file_handle(sym_tab_id));

        // Opening a schematic later automatically resolves the previously cached `res.sym`.
        file_host.ingest_dropped_files(
            &mut ui,
            vec![WebPickedFile::from_bytes(
                "later.sch",
                SAMPLE_SCH.as_bytes().to_vec(),
                None,
            )],
        );
        assert_eq!(ui.session.document_name.as_deref(), Some("later.sch"));
        assert!(ui.session.library.contains_symbol("res.sym"));

        // Closing the symbol tab prunes its cached JS file handle.
        let sym_index = ui
            .tab_summaries()
            .iter()
            .find(|t| t.id == sym_tab_id)
            .map(|t| t.index);
        if let Some(idx) = sym_index {
            assert!(ui.close_tab(idx));
        }
        file_host.prune_closed_tabs(&ui);
        assert!(!file_host.has_file_handle(sym_tab_id));
    }

    #[test]
    fn batch_drop_registers_companion_subcircuit_schematics_for_hierarchy() {
        let sub_sym = "v {xschem version=3.4.8 file_version=1.2}\nK {type=subcircuit\nformat=\"@name @pinlist @symname\"\ntemplate=\"name=X1\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=A dir=inout}\n";
        let sub_sch = "v {xschem version=3.4.8 file_version=1.2}\nC {devices/iopin.sym} -20 0 0 0 {name=pA lab=A}\nC {devices/res.sym} 0 0 0 0 {name=R1 value=1k m=1}\nN -20 0 0 0 {lab=A}\n";
        let top_sch =
            "v {xschem version=3.4.8 file_version=1.2}\nC {sub_cell.sym} 0 0 0 0 {name=X1}\n";

        let mut file_host = WebFileIoHost::new();
        let mut ui = FerroSchemUi::new();
        file_host.ingest_dropped_files(
            &mut ui,
            vec![
                WebPickedFile::from_bytes("sub_cell.sym", sub_sym.as_bytes().to_vec(), None),
                WebPickedFile::from_bytes("sub_cell.sch", sub_sch.as_bytes().to_vec(), None),
                WebPickedFile::from_bytes("top.sch", top_sch.as_bytes().to_vec(), None),
            ],
        );
        assert_eq!(ui.session.document_name.as_deref(), Some("top.sch"));
        assert!(ui.session.library.contains_symbol("sub_cell.sym"));
        assert!(ui.session.library.contains_schematic("sub_cell.sch"));
        assert!(ui.descend_hierarchy("X1").is_ok());
        assert_eq!(ui.session.document_name.as_deref(), Some("sub_cell.sch"));
    }
}
