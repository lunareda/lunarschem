// SPDX-License-Identifier: GPL-3.0-or-later
//! Browser file I/O adapter for `lunarschem-web` (M7 Phase 1, ADR 0008).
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

use lunarschem_core::Document;
use lunarschem_ui_egui::workspace::WorkspaceFileKind;
use lunarschem_ui_egui::{
    AppView, LunarSchemUi, NetlistExportFormat, OpenedHdlFile, ScriptLang, SheetFile,
    file_name_from_path,
};

/// Hard cap (16 MiB) on a single schematic/symbol file loaded in the browser,
/// matching `apps/lunarschem-desktop`.
pub const MAX_WEB_FILE_BYTES: usize = 16 * 1024 * 1024;
/// Hard cap (1 MiB) on `.lua`/`.tcl` script files loaded into the Script Console.
pub const MAX_WEB_SCRIPT_BYTES: usize = 1024 * 1024;
/// Maximum number of files accepted in a single open or drag-and-drop batch.
pub const MAX_OPEN_BATCH_FILES: usize = 64;
/// Maximum number of companion symbols cached across tabs in one browser session.
pub const MAX_CACHED_SYMBOLS: usize = 256;
const MAX_PENDING_FILE_EVENTS: usize = 64;

/// Returns `true` when `filename` uses a symbol extension (`.sym` or `.lsym`).
#[must_use]
pub fn is_symbol_filename(filename: &str) -> bool {
    let lower = filename.trim().to_ascii_lowercase();
    [".sym", ".lsym", ".fsym"]
        .iter()
        .any(|e| lower.ends_with(e))
}

/// Returns `true` when `filename` uses a schematic extension (`.sch` or `.lsch`).
#[must_use]
pub fn is_schematic_filename(filename: &str) -> bool {
    let lower = filename.trim().to_ascii_lowercase();
    [".sch", ".lsch", ".fsch"]
        .iter()
        .any(|e| lower.ends_with(e))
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

/// Show a Verilog or VHDL file in Digital Sources.
fn open_hdl_file(ui: &mut LunarSchemUi, file: WebPickedFile) {
    if file.bytes.len() > MAX_WEB_FILE_BYTES {
        ui.report_error(format!("`{}` is larger than 16 MiB", file.name));
        return;
    }
    match String::from_utf8(file.bytes) {
        Ok(text) => ui.deliver_hdl_files(vec![OpenedHdlFile {
            path: file.name,
            text,
            disk_path: None,
        }]),
        Err(_) => ui.report_error(format!("`{}` is not UTF-8 text", file.name)),
    }
}

/// Show a dropped script in the Script Console. Dropping it does not run it.
fn open_script(ui: &mut LunarSchemUi, file: &WebPickedFile) {
    let lower = file.name.to_ascii_lowercase();
    let lang = if lower.ends_with(".lua") {
        ScriptLang::Lua
    } else if lower.ends_with(".tcl") {
        ScriptLang::Tcl
    } else {
        ui.report_error(format!(
            "`{}`: Python scripts run in the desktop app",
            file.name
        ));
        return;
    };
    match validate_picked_utf8(file) {
        Ok(code) => {
            ui.script_console.load_code(lang, code);
            ui.view = AppView::Workspace;
            ui.open_script_console();
        }
        Err(e) => ui.report_error(e),
    }
}

/// Largest layout the browser reads; GDSII files run larger than schematics.
pub const MAX_WEB_LAYOUT_BYTES: usize = 64 * 1024 * 1024;

/// Why a layout or waveform file is too large to open, if it is.
fn over_limit(file: &WebPickedFile) -> Option<String> {
    let limit = if WorkspaceFileKind::classify(&file.name) == WorkspaceFileKind::Layout {
        MAX_WEB_LAYOUT_BYTES
    } else {
        MAX_WEB_FILE_BYTES
    };
    let size = file
        .declared_size_bytes
        .map_or(file.bytes.len() as u64, |n| n.max(file.bytes.len() as u64));
    (size > limit as u64).then(|| {
        format!(
            "file `{}` exceeds {} MiB limit",
            file.name,
            limit / (1024 * 1024)
        )
    })
}

mod messages;
pub use messages::{WebFileAction, WebFileChannel, WebFileEvent};

type CustomFileDispatcher = Box<dyn Fn(WebFileAction, WebFileChannel)>;

/// Host state managing browser file dialogs, cached File System Access handles,
/// and companion `.sym`/`.lsym` libraries across workspace tabs.
pub struct WebFileIoHost {
    channel: WebFileChannel,
    tab_handles: BTreeMap<u64, u32>,
    symbol_cache: BTreeMap<String, String>,
    schematic_cache: BTreeMap<String, String>,
    symbol_cache_version: u64,
    /// Edited subcircuit sheets of a save under way, by save id. They are
    /// written only once the design is.
    held_sheets: BTreeMap<u64, Vec<SheetFile>>,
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
            held_sheets: BTreeMap::new(),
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
            held_sheets: BTreeMap::new(),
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
    pub fn prune_closed_tabs(&mut self, ui: &LunarSchemUi) {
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
            if is_symbol_filename(&sheet.name) {
                let symbol = (sheet.name.clone(), sheet.text.clone());
                self.hydrate_symbols(&BTreeMap::from([symbol]));
            } else if self.schematic_cache.len() < MAX_CACHED_SYMBOLS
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

    /// Keep the edited subcircuit sheets of the save `save_id` until it is done:
    /// they are written then, and dropped when it was cancelled or failed.
    pub fn hold_sheets(&mut self, save_id: u64, sheets: Vec<SheetFile>) {
        if !sheets.is_empty() {
            self.held_sheets.insert(save_id, sheets);
        }
    }

    /// Dispatch Save As for `tab_id`, pre-exporting both native (`.lsch`/`.lsym`) and
    /// xschem (`.sch`/`.sym`) serializations so the async picker can write the exact
    /// format chosen by the user without blocking or losing user activation.
    pub fn dispatch_save_as(
        &self,
        ui: &mut LunarSchemUi,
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

    /// Read `rel_path` of the opened folder `folder` and open it by what it is.
    pub fn dispatch_open_folder_file(&self, folder: &str, rel_path: &str) {
        self.dispatch_action(WebFileAction::OpenFolderFile {
            folder: folder.to_owned(),
            rel_path: rel_path.to_owned(),
        });
    }

    /// Dispatch a browser text file picker for a Digital panel source.
    pub fn dispatch_open_hdl_dialog(&self) {
        self.dispatch_action(WebFileAction::OpenHdlDialog);
    }

    /// Dispatch a browser binary file picker for GDSII layouts.
    pub fn dispatch_open_layout_dialog(&self) {
        self.dispatch_action(WebFileAction::OpenLayoutDialog);
    }

    /// Dispatch a browser binary file picker for a GDSII file with cells to place in layout `tab_id`.
    pub fn dispatch_open_cell_file_dialog(&self, tab_id: u64) {
        self.dispatch_action(WebFileAction::OpenCellFileDialog { tab_id });
    }

    /// Dispatch a browser binary file picker for waveform files.
    pub fn dispatch_open_waveforms_dialog(&self) {
        self.dispatch_action(WebFileAction::OpenWaveformsDialog);
    }

    /// Dispatch a browser binary file picker for a component model file.
    pub fn dispatch_open_model_dialog(&self) {
        self.dispatch_action(WebFileAction::OpenModelDialog);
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
    pub fn ingest_dropped_files(&mut self, ui: &mut LunarSchemUi, files: Vec<WebPickedFile>) {
        if files.is_empty() {
            return;
        }
        self.apply_opened_batch(ui, WebOpenSource::DragDrop, files);
    }

    /// Drain all completed browser file events and apply them to `ui`.
    pub fn pump_events(&mut self, ui: &mut LunarSchemUi) -> usize {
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
                WebFileEvent::LayoutsOpened { files } => {
                    let files: Vec<(String, Vec<u8>)> = files
                        .into_iter()
                        .map(|file| (file.name, file.bytes))
                        .collect();
                    ui.open_picked_layout_bytes(&files);
                }
                WebFileEvent::CellFileOpened { tab_id, file } => {
                    ui.pick_cell_file_bytes(tab_id, &file.name, file.bytes);
                }
                WebFileEvent::WaveformsOpened { files } => {
                    for file in files {
                        ui.open_waveform_bytes(&file.name, &file.bytes);
                    }
                }
                WebFileEvent::ModelOpened { file } => {
                    ui.deliver_model_file(&file.name, file.bytes);
                }
                WebFileEvent::HdlOpened { file } => open_hdl_file(ui, file),
                WebFileEvent::FolderFileOpened { file, beside } => {
                    if let Some(limit) = over_limit(&file) {
                        ui.report_error(limit);
                    } else if WorkspaceFileKind::classify(&file.name) == WorkspaceFileKind::Model {
                        // To read, as on the desktop. A model is imported from the library.
                        open_hdl_file(ui, file);
                    } else if WorkspaceFileKind::classify(&file.name) == WorkspaceFileKind::Layout {
                        // Its tab has the file's name, as when it is picked by itself.
                        let name = file.name.rsplit('/').next().unwrap_or(&file.name);
                        ui.open_layout_bytes(name, &file.bytes, &beside);
                    } else {
                        self.apply_opened_batch(ui, WebOpenSource::FilePicker, vec![file]);
                    }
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
                    let held = self.held_sheets.remove(&save_id);
                    // Without a handle the file was only downloaded, and so are the sheets always.
                    let applied = match handle_id {
                        Some(hid) => {
                            let applied = if held.is_some() {
                                ui.finish_download(tab_id, save_id, saved_name)
                            } else {
                                ui.finish_save(tab_id, save_id, Some(saved_name))
                            };
                            // An outdated answer must not rebind the tab to its file.
                            if applied {
                                self.tab_handles.insert(tab_id, hid);
                            }
                            applied
                        }
                        None => ui.finish_download(tab_id, save_id, saved_name),
                    };
                    if applied {
                        if let Some(sheets) = held {
                            self.save_sheet_files(sheets);
                        }
                        ui.clear_error();
                    }
                }
                WebFileEvent::SaveCancelled { tab_id, save_id } => {
                    self.held_sheets.remove(&save_id);
                    ui.abandon_save(tab_id, save_id);
                }
                WebFileEvent::SaveFailed {
                    tab_id,
                    save_id,
                    message,
                } => {
                    self.held_sheets.remove(&save_id);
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
                | WebFileAction::OpenScriptDialog
                | WebFileAction::OpenHdlDialog
                | WebFileAction::OpenLayoutDialog
                | WebFileAction::OpenCellFileDialog { .. }
                | WebFileAction::OpenWaveformsDialog
                | WebFileAction::OpenFolderFile { .. }
                | WebFileAction::OpenModelDialog => {
                    self.channel.push_event(WebFileEvent::Error(
                        "browser file picker is only available on wasm32 targets".to_owned(),
                    ));
                }
            }
        }
    }

    fn apply_opened_batch(
        &mut self,
        ui: &mut LunarSchemUi,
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

        // Other files open by what they are, after the designs they may belong to.
        let (files, results): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| WorkspaceFileKind::classify(&file.name).is_design());
        if !files.is_empty() {
            self.apply_opened_designs(ui, source, files);
        }
        // Layouts opened together may be the cells of one another.
        let beside: Vec<(String, Vec<u8>)> = results
            .iter()
            .filter(|file| lunarschem_engine::is_text_layout(&file.name))
            .map(|file| (file.name.clone(), file.bytes.clone()))
            .collect();
        for file in results {
            if let Some(limit) = over_limit(&file) {
                ui.report_error(limit);
                continue;
            }
            match WorkspaceFileKind::classify(&file.name) {
                WorkspaceFileKind::Layout => ui.open_layout_bytes(&file.name, &file.bytes, &beside),
                WorkspaceFileKind::Hdl => open_hdl_file(ui, file),
                WorkspaceFileKind::Model => ui.deliver_model_file(&file.name, file.bytes),
                WorkspaceFileKind::Script => open_script(ui, &file),
                _ => ui.open_waveform_bytes(&file.name, &file.bytes),
            }
        }
    }

    /// Open schematics in tabs, and register or open symbols.
    fn apply_opened_designs(
        &mut self,
        ui: &mut LunarSchemUi,
        source: WebOpenSource,
        files: Vec<WebPickedFile>,
    ) {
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
            // - Explicit File -> Open of a single `.sym`/`.lsym` opens it in a tab so the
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
        ui: &mut LunarSchemUi,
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
mod tests;
