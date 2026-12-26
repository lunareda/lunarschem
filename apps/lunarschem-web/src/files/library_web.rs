// SPDX-License-Identifier: GPL-3.0-or-later
//! Browser folder / PDK bundle import (`WebLibraryHost`), in-memory
//! [`WebLibraryProvider`], and `IndexedDB`-persisted [`PersistedLibraryBundle`]s.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use lunarschem_core::{Document, Schematic, Symbol};
use lunarschem_engine::library::symbol_display_name;
use lunarschem_engine::{
    CatalogEntry, LibraryInfo, LibraryKind, LibraryProvider, PdkEnvironment, PdkPackStatus,
    Session, builtin_pdk_packs,
};
use lunarschem_format::parse_document;
use lunarschem_ui_egui::LunarSchemUi;
use lunarschem_ui_egui::workspace::WorkspaceFileKind;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::file_io::{WebPickedFile, is_schematic_filename, is_symbol_filename};

/// Maximum number of imported library/PDK bundles stored in one browser workspace.
pub const MAX_WEB_LIBRARIES: usize = 8;
/// Maximum total symbol files accepted across a single imported library bundle.
pub const MAX_WEB_LIB_SYMBOLS: usize = 2_048;
/// Maximum total SPICE model/include files accepted across a single imported bundle.
pub const MAX_WEB_LIB_MODELS: usize = 1_024;
/// Maximum single symbol or model file size (2 MiB) accepted during browser library import.
pub const MAX_WEB_LIB_FILE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum text of all imported libraries together: what one simulation run may carry.
pub const MAX_WEB_LIBRARIES_BYTES: usize = lunarschem_engine::MAX_EXTRA_FILE_BYTES;
const MAX_PENDING_LIB_EVENTS: usize = 16;

/// Serializable symbol, schematic, script, and SPICE model bundle persisted in `IndexedDB` (`libraries_v1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedLibraryBundle {
    pub name: String,
    pub kind: LibraryKind,
    pub symbols: BTreeMap<String, String>,
    #[serde(default)]
    pub schematics: BTreeMap<String, String>,
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    #[serde(default)]
    pub scripts: BTreeMap<String, String>,
    /// Verilog and VHDL files.
    #[serde(default)]
    pub hdl: BTreeMap<String, String>,
}

impl PersistedLibraryBundle {
    /// Bytes of text in all files of the bundle.
    fn text_bytes(&self) -> usize {
        [
            &self.symbols,
            &self.schematics,
            &self.models,
            &self.scripts,
            &self.hdl,
        ]
        .into_iter()
        .flat_map(BTreeMap::values)
        .map(String::len)
        .sum()
    }
}

/// Summary returned after ingesting a browser folder or JSON bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebLibraryImportSummary {
    pub bundle_name: String,
    pub kind: LibraryKind,
    pub symbol_count: usize,
    #[serde(default)]
    pub schematic_count: usize,
    pub model_count: usize,
    #[serde(default)]
    pub script_count: usize,
    pub skipped_count: usize,
}

/// Asynchronous library import event delivered back to `WebApp::update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebLibraryEvent {
    Imported {
        bundle_name: String,
        files: Vec<WebPickedFile>,
    },
    PdkPackInstalled {
        pack_id: String,
        symbol_count: usize,
        model_count: usize,
        files: Vec<WebPickedFile>,
    },
    /// How far the download of a pack is; `total` is 0 when the server does not say.
    PdkPackProgress {
        pack_id: String,
        received: u64,
        total: u64,
    },
    PdkPackError {
        pack_id: String,
        error: String,
    },
    Cancelled,
    Error(String),
}

#[derive(Debug, Default)]
struct LibraryChannelInner {
    events: Vec<WebLibraryEvent>,
    egui_ctx: Option<egui::Context>,
}

/// Frame-safe event channel waking `egui::Context` when browser folder import settles.
#[derive(Debug, Clone, Default)]
pub struct WebLibraryChannel {
    inner: Arc<Mutex<LibraryChannelInner>>,
}

impl WebLibraryChannel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    pub fn push_event(&self, event: WebLibraryEvent) {
        if let Ok(mut guard) = self.inner.lock() {
            // Only the newest progress counts, and it must not push out other events.
            let is_progress =
                |e: &WebLibraryEvent| matches!(e, WebLibraryEvent::PdkPackProgress { .. });
            if is_progress(&event) && guard.events.last().is_some_and(is_progress) {
                guard.events.pop();
            }
            if guard.events.len() >= MAX_PENDING_LIB_EVENTS {
                guard.events.remove(0);
            }
            guard.events.push(event);
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    #[must_use]
    pub fn drain_events(&self) -> Vec<WebLibraryEvent> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.events)
    }
}

/// [`LibraryProvider`] backed by imported browser [`PersistedLibraryBundle`]s.
#[derive(Debug, Default)]
pub struct WebLibraryProvider {
    libraries: Vec<LibraryInfo>,
    entries: Vec<CatalogEntry>,
    raw_symbols: BTreeMap<String, String>,
    raw_schematics: BTreeMap<String, String>,
    raw_scripts: BTreeMap<String, String>,
    models: BTreeMap<String, String>,
    pdk_env: PdkEnvironment,
}

impl WebLibraryProvider {
    /// Index imported bundles lazily (extracting header metadata without parsing graphics).
    #[must_use]
    pub fn from_bundles(bundles: &[PersistedLibraryBundle]) -> Self {
        let mut out = Self::default();
        let mut rc_files: Vec<(String, String, bool)> = Vec::new();
        for bundle in bundles {
            let mut count = 0usize;
            for (rel_key, text) in &bundle.symbols {
                let norm = normalize_rel_path(rel_key);
                if norm.is_empty() || out.raw_symbols.contains_key(&norm) {
                    continue;
                }
                let category = norm
                    .split_once('/')
                    .map_or_else(|| bundle.name.clone(), |(first, _)| first.to_owned());
                let (device_type, description) = probe_header_meta(text);
                let mut keywords = vec![bundle.name.clone(), category.clone()];
                if let Some(dt) = &device_type {
                    keywords.push(dt.clone());
                }
                out.entries.push(CatalogEntry {
                    id: norm.clone(),
                    name: symbol_display_name(&norm),
                    library: bundle.name.clone(),
                    library_kind: bundle.kind,
                    category,
                    device_type,
                    description,
                    keywords,
                    pin_count: None,
                });
                out.raw_symbols.insert(norm, text.clone());
                count += 1;
            }
            for (rel_key, text) in &bundle.schematics {
                let norm = normalize_rel_path(rel_key);
                if !norm.is_empty() && !out.raw_schematics.contains_key(&norm) {
                    out.raw_schematics.insert(norm, text.clone());
                }
            }
            for (rel_key, text) in &bundle.scripts {
                let norm = normalize_rel_path(rel_key);
                if norm.is_empty() {
                    continue;
                }
                let base = norm.rsplit('/').next().unwrap_or(&norm);
                if base.eq_ignore_ascii_case("xschemrc") || base.eq_ignore_ascii_case(".xschemrc") {
                    rc_files.push((format!("/{}/{norm}", bundle.name), text.clone(), false));
                } else if base.eq_ignore_ascii_case("lunarschem.toml")
                    || base.eq_ignore_ascii_case("ferroschem.toml")
                {
                    rc_files.push((format!("/{}/{norm}", bundle.name), text.clone(), true));
                } else {
                    out.raw_scripts.entry(norm).or_insert_with(|| text.clone());
                }
            }
            for (rel_key, text) in &bundle.models {
                let norm = normalize_rel_path(rel_key);
                if !norm.is_empty() {
                    out.models
                        .insert(format!("{}/{norm}", bundle.name), text.clone());
                }
            }
            out.libraries.push(LibraryInfo {
                name: bundle.name.clone(),
                kind: bundle.kind,
                root_path: None,
                symbol_count: count,
                model_dirs: Vec::new(),
            });
        }
        if !rc_files.is_empty() {
            let mut probe = Session::new();
            for (path, text, is_toml) in &rc_files {
                let cmd = if *is_toml {
                    "project.config.load_toml"
                } else {
                    "project.config.load_xschemrc"
                };
                let _ = probe.execute(cmd, &json!({ "path": path, "text": text, "source": path }));
            }
            out.pdk_env.vars = probe
                .project_config()
                .pdk
                .vars
                .iter()
                .map(|(name, value)| (name.clone(), run_folder_path(bundles, value)))
                .collect();
        }
        out
    }

    /// Snapshot imported SPICE model files keyed by `<bundle>/<relative_path>`.
    #[must_use]
    pub fn model_files(&self) -> &BTreeMap<String, String> {
        &self.models
    }
}

impl LibraryProvider for WebLibraryProvider {
    fn libraries(&self) -> &[LibraryInfo] {
        &self.libraries
    }

    fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    fn load_symbol(&self, symbol_ref: &str) -> Result<Option<(String, Symbol)>, String> {
        let Some((key, text)) =
            resolve_with_exts(&self.raw_symbols, symbol_ref, &[".sym", ".lsym", ".fsym"])
        else {
            return Ok(None);
        };
        let doc = parse_document(text)
            .map_err(|e| format!("failed to parse web library symbol `{key}`: {e}"))?;
        match doc {
            Document::Symbol(sym) => Ok(Some((key, sym))),
            Document::Schematic(_) => Err(format!(
                "web library entry `{key}` is a schematic, expected a symbol"
            )),
        }
    }

    fn load_schematic(&self, schematic_ref: &str) -> Result<Option<(String, Schematic)>, String> {
        let Some((key, text)) = resolve_with_exts(
            &self.raw_schematics,
            schematic_ref,
            &[".sch", ".lsch", ".fsch"],
        ) else {
            return Ok(None);
        };
        let doc = parse_document(text)
            .map_err(|e| format!("failed to parse web library schematic `{key}`: {e}"))?;
        match doc {
            Document::Schematic(sch) => Ok(Some((key, sch))),
            Document::Symbol(_) => Err(format!(
                "web library entry `{key}` is a symbol, expected a schematic"
            )),
        }
    }

    fn load_script(&self, script_ref: &str) -> Result<Option<(String, String)>, String> {
        Ok(resolve_raw_script(&self.raw_scripts, script_ref)
            .map(|(key, text)| (key, text.to_owned())))
    }

    fn pdk_environment(&self) -> PdkEnvironment {
        self.pdk_env.clone()
    }
}

/// A path of an imported bundle (`/<bundle>/...`) as the simulator finds it: the browser
/// worker and the local bridge both write the bundles into the folder of the run, so it is
/// relative to that folder. Any other value is left alone.
fn run_folder_path(bundles: &[PersistedLibraryBundle], value: &str) -> String {
    match value.strip_prefix('/') {
        Some(rel)
            if bundles
                .iter()
                .any(|b| Some(b.name.as_str()) == rel.split('/').next()) =>
        {
            rel.to_owned()
        }
        _ => value.to_owned(),
    }
}

/// What a pending folder pick is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PendingFolderAction {
    #[default]
    Library,
    OpenWorkspace,
    AttachWorkspace,
}

/// Host controller managing browser folder / PDK bundle imports and [`WebLibraryProvider`] sync.
#[derive(Debug, Default)]
pub struct WebLibraryHost {
    bundles: Vec<PersistedLibraryBundle>,
    channel: WebLibraryChannel,
    version: u64,
    pending_action: PendingFolderAction,
    /// The libraries of the computer that serves the page, which the browser does not keep.
    served: Vec<PersistedLibraryBundle>,
    served_pdk: PdkEnvironment,
}

impl WebLibraryHost {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        self.channel.set_context(ctx);
    }

    #[must_use]
    pub const fn channel(&self) -> &WebLibraryChannel {
        &self.channel
    }

    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    #[must_use]
    pub fn bundle_count(&self) -> usize {
        self.bundles.len()
    }

    #[must_use]
    pub fn total_symbol_count(&self) -> usize {
        self.bundles.iter().map(|b| b.symbols.len()).sum()
    }

    #[must_use]
    pub fn bundles_snapshot(&self) -> Vec<PersistedLibraryBundle> {
        self.bundles.clone()
    }

    /// Snapshot imported SPICE model/include files (`<bundle>/<rel_path>`, content) for MEMFS mounting.
    #[must_use]
    pub fn model_files_snapshot(&self) -> Vec<(String, String)> {
        let cap = MAX_WEB_LIBRARIES.saturating_mul(MAX_WEB_LIB_MODELS);
        let mut out = Vec::new();
        for bundle in &self.bundles {
            for (rel_path, text) in &bundle.models {
                if out.len() >= cap {
                    return out;
                }
                let norm = normalize_rel_path(rel_path);
                if !norm.is_empty() {
                    out.push((format!("{}/{norm}", bundle.name), text.clone()));
                }
            }
        }
        out
    }

    /// Show `libraries` of the computer that serves the page, in place of those of the same name.
    pub(crate) fn set_served(
        &mut self,
        ui: &mut LunarSchemUi,
        libraries: Vec<PersistedLibraryBundle>,
        pdk: PdkEnvironment,
    ) {
        for library in libraries {
            match self.served.iter_mut().find(|l| l.name == library.name) {
                Some(old) => *old = library,
                None => self.served.push(library),
            }
        }
        self.served_pdk = pdk;
        self.sync_ui_provider(ui);
    }

    /// Launch the browser folder / directory picker on `wasm32`.
    pub fn request_import_folder(&mut self) {
        self.pending_action = PendingFolderAction::Library;
        #[cfg(target_arch = "wasm32")]
        crate::file_io_wasm::trigger_import_library_folder(self.channel.clone(), false);
    }

    /// Pick a folder to open as the workspace (File > Open Workspace).
    pub fn request_open_workspace(&mut self) {
        self.pending_action = PendingFolderAction::OpenWorkspace;
        #[cfg(target_arch = "wasm32")]
        crate::file_io_wasm::trigger_import_library_folder(self.channel.clone(), true);
    }

    /// Pick an additional folder to attach to the multi-root explorer.
    pub fn request_attach_workspace_folder(&mut self) {
        self.pending_action = PendingFolderAction::AttachWorkspace;
        #[cfg(target_arch = "wasm32")]
        crate::file_io_wasm::trigger_import_library_folder(self.channel.clone(), true);
    }

    /// Asynchronously fetch, verify, and unpack an optional PDK pack archive (`./pdks/<id>.zip`).
    pub fn request_install_pdk_pack(&self, pack_id: &str, url: &str) {
        let id = pack_id.to_owned();
        let url_owned = url.to_owned();
        let channel = self.channel.clone();
        #[cfg(target_arch = "wasm32")]
        {
            let sha256 = lunarschem_engine::find_pdk_pack(pack_id).and_then(|p| p.expected_sha256);
            wasm_bindgen_futures::spawn_local(async move {
                let progress = |received, total| {
                    channel.push_event(WebLibraryEvent::PdkPackProgress {
                        pack_id: id.clone(),
                        received,
                        total,
                    });
                };
                match fetch_and_unpack_pack_wasm(&url_owned, sha256, &progress).await {
                    Ok((symbol_count, model_count, files)) => {
                        channel.push_event(WebLibraryEvent::PdkPackInstalled {
                            pack_id: id,
                            symbol_count,
                            model_count,
                            files,
                        });
                    }
                    Err(error) => {
                        channel.push_event(WebLibraryEvent::PdkPackError { pack_id: id, error });
                    }
                }
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = url_owned;
            channel.push_event(WebLibraryEvent::PdkPackError {
                pack_id: id,
                error: "Browser PDK pack fetch requires a wasm32 browser target".to_owned(),
            });
        }
    }

    /// Remove a managed PDK pack bundle from memory and IndexedDB state.
    pub fn remove_pdk_pack(&mut self, ui: &mut LunarSchemUi, pack_id: &str) {
        let _ = self.remove_bundle(ui, pack_id);
        ui.set_pdk_pack_status(pack_id, PdkPackStatus::NotInstalled);
    }

    /// The text of schematic, symbol, Verilog or VHDL file `rel` in the imported folder `bundle`.
    #[must_use]
    pub fn design_text(&self, bundle: &str, rel: &str) -> Option<&str> {
        let entry = self.bundles.iter().find(|b| b.name == bundle)?;
        entry
            .schematics
            .get(rel)
            .or_else(|| entry.symbols.get(rel))
            .or_else(|| entry.hdl.get(rel))
            .map(String::as_str)
    }

    /// The text of schematic `rel` in the imported folder `bundle`.
    #[must_use]
    pub fn schematic_text(&self, bundle: &str, rel: &str) -> Option<&str> {
        self.bundles
            .iter()
            .find(|b| b.name == bundle)?
            .schematics
            .get(rel)
            .map(String::as_str)
    }

    /// Drain async folder-import events and apply valid bundles to `ui`.
    pub fn pump_events(&mut self, ui: &mut LunarSchemUi) -> usize {
        let events = self.channel.drain_events();
        let count = events.len();
        for ev in events {
            match ev {
                WebLibraryEvent::Imported { bundle_name, files } => {
                    let action = std::mem::take(&mut self.pending_action);
                    match action {
                        PendingFolderAction::OpenWorkspace => {
                            let opened = crate::files::workspace_web::open_picked_workspace(
                                ui,
                                &bundle_name,
                                &files,
                            );
                            let _ = self.ingest_library_files(ui, bundle_name, files);
                            match opened {
                                Ok(()) => ui.clear_error(),
                                Err(err) => ui.report_error(err),
                            }
                        }
                        PendingFolderAction::AttachWorkspace => {
                            let attached = crate::files::workspace_web::attach_picked_workspace(
                                ui,
                                &bundle_name,
                                &files,
                            );
                            let _ = self.ingest_library_files(ui, bundle_name, files);
                            match attached {
                                Ok(()) => ui.clear_error(),
                                Err(err) => ui.report_error(err),
                            }
                        }
                        PendingFolderAction::Library => {
                            match self.ingest_library_files(ui, bundle_name, files) {
                                Ok(_) => ui.clear_error(),
                                Err(err) => ui.report_error(err),
                            }
                        }
                    }
                }
                WebLibraryEvent::PdkPackInstalled {
                    pack_id,
                    symbol_count,
                    model_count,
                    files,
                } => match self.ingest_library_files(ui, pack_id.clone(), files) {
                    Ok(_) => {
                        ui.set_pdk_pack_status(
                            &pack_id,
                            PdkPackStatus::Installed {
                                symbol_count,
                                model_count,
                                source: "browser pack".to_owned(),
                            },
                        );
                        ui.clear_error();
                    }
                    Err(err) => {
                        ui.set_pdk_pack_status(&pack_id, PdkPackStatus::Error(err.clone()));
                        ui.report_error(err);
                    }
                },
                WebLibraryEvent::PdkPackProgress {
                    pack_id,
                    received,
                    total,
                } => {
                    ui.set_pdk_pack_status(&pack_id, PdkPackStatus::Downloading { received, total })
                }
                WebLibraryEvent::PdkPackError { pack_id, error } => {
                    ui.set_pdk_pack_status(&pack_id, PdkPackStatus::Error(error.clone()));
                    ui.report_error(error);
                }
                WebLibraryEvent::Cancelled => self.pending_action = PendingFolderAction::Library,
                WebLibraryEvent::Error(err) => {
                    self.pending_action = PendingFolderAction::Library;
                    ui.report_error(err);
                }
            }
        }
        count
    }

    /// Validate and ingest a folder/bundle of symbol and SPICE model files into `ui`.
    pub fn ingest_library_files(
        &mut self,
        ui: &mut LunarSchemUi,
        bundle_name: String,
        files: Vec<WebPickedFile>,
    ) -> Result<WebLibraryImportSummary, String> {
        let clean_name = sanitize_bundle_name(&bundle_name);
        if files.is_empty() {
            return Err("imported library folder contains no supported files".to_owned());
        }

        let mut symbols = BTreeMap::new();
        let mut schematics = BTreeMap::new();
        let mut models = BTreeMap::new();
        let mut scripts = BTreeMap::new();
        let mut hdl = BTreeMap::new();
        let mut skipped_count = 0usize;

        for file in files {
            let rel = normalize_rel_path(&file.name);
            if rel.is_empty() {
                skipped_count += 1;
                continue;
            }
            if let Some(declared) = file.declared_size_bytes
                && declared > MAX_WEB_LIB_FILE_BYTES as u64
            {
                skipped_count += 1;
                continue;
            }
            if file.bytes.len() > MAX_WEB_LIB_FILE_BYTES {
                skipped_count += 1;
                continue;
            }
            let Ok(text) = String::from_utf8(file.bytes) else {
                skipped_count += 1;
                continue;
            };
            if is_symbol_filename(&rel) {
                if symbols.len() < MAX_WEB_LIB_SYMBOLS {
                    symbols.insert(rel, text);
                } else {
                    skipped_count += 1;
                }
            } else if is_schematic_filename(&rel) {
                if schematics.len() < MAX_WEB_LIB_SYMBOLS {
                    schematics.insert(rel, text);
                } else {
                    skipped_count += 1;
                }
            } else if is_model_filename(&rel) {
                if models.len() < MAX_WEB_LIB_MODELS {
                    models.insert(rel, text);
                } else {
                    skipped_count += 1;
                }
            } else if is_script_filename(&rel) {
                if scripts.len() < MAX_WEB_LIB_MODELS {
                    scripts.insert(rel, text);
                } else {
                    skipped_count += 1;
                }
            } else if WorkspaceFileKind::classify(&rel) == WorkspaceFileKind::Hdl {
                if hdl.len() < MAX_WEB_LIB_MODELS {
                    hdl.insert(rel, text);
                } else {
                    skipped_count += 1;
                }
            } else {
                skipped_count += 1;
            }
        }

        if symbols.is_empty() && schematics.is_empty() && scripts.is_empty() && hdl.is_empty() {
            return Err(format!(
                "folder `{clean_name}` contained no valid `.sym`/`.lsym`, `.sch`/`.lsch`, or script files"
            ));
        }

        let kind = classify_bundle_kind(&clean_name, &symbols);
        let summary = WebLibraryImportSummary {
            bundle_name: clean_name.clone(),
            kind,
            symbol_count: symbols.len(),
            schematic_count: schematics.len(),
            model_count: models.len(),
            script_count: scripts.len(),
            skipped_count,
        };

        let bundle = PersistedLibraryBundle {
            name: clean_name.clone(),
            kind,
            symbols,
            schematics,
            models,
            scripts,
            hdl,
        };
        let others = self.bundles.iter().filter(|b| b.name != clean_name);
        let (count, total) = others.fold((0, bundle.text_bytes()), |(n, sum), b| {
            (n + 1, sum.saturating_add(b.text_bytes()))
        });
        if count >= MAX_WEB_LIBRARIES || total > MAX_WEB_LIBRARIES_BYTES {
            return Err(format!(
                "`{clean_name}` does not fit: the browser keeps up to {MAX_WEB_LIBRARIES} imported libraries and {} MB of files. Remove a library you no longer need, or import a smaller folder.",
                MAX_WEB_LIBRARIES_BYTES / (1024 * 1024)
            ));
        }
        if let Some(existing) = self.bundles.iter_mut().find(|b| b.name == clean_name) {
            *existing = bundle;
        } else {
            self.bundles.push(bundle);
        }

        self.sync_ui_provider(ui);
        Ok(summary)
    }

    /// Remove an imported library bundle by name and refresh `ui`.
    pub fn remove_bundle(&mut self, ui: &mut LunarSchemUi, name: &str) -> bool {
        let before = self.bundles.len();
        self.bundles.retain(|b| b.name != name);
        let removed = self.bundles.len() < before;
        if removed {
            self.sync_ui_provider(ui);
        }
        removed
    }

    /// Restore persisted bundles loaded from `IndexedDB` bootstrap.
    pub fn restore_bundles(&mut self, ui: &mut LunarSchemUi, bundles: Vec<PersistedLibraryBundle>) {
        self.bundles = bundles.into_iter().take(MAX_WEB_LIBRARIES).collect();
        self.sync_ui_provider(ui);
        for spec in builtin_pdk_packs() {
            if let Some(bundle) = self.bundles.iter().find(|b| b.name == spec.id) {
                ui.set_pdk_pack_status(
                    spec.id,
                    PdkPackStatus::Installed {
                        symbol_count: bundle.symbols.len(),
                        model_count: bundle.models.len(),
                        source: "cached in browser".to_owned(),
                    },
                );
            }
        }
    }

    fn sync_ui_provider(&mut self, ui: &mut LunarSchemUi) {
        self.version = self.version.saturating_add(1);
        if self.bundles.is_empty() && self.served.is_empty() {
            ui.set_library_provider(None);
        } else if self.served.is_empty() {
            let provider = Arc::new(WebLibraryProvider::from_bundles(&self.bundles));
            ui.set_library_provider(Some(provider));
        } else {
            let all: Vec<_> = self.served.iter().chain(&self.bundles).cloned().collect();
            let mut provider = WebLibraryProvider::from_bundles(&all);
            // The simulator runs where the PDK is, so its own paths come first.
            let imported = std::mem::replace(&mut provider.pdk_env, self.served_pdk.clone());
            for (name, value) in imported.vars {
                provider.pdk_env.vars.entry(name).or_insert(value);
            }
            ui.set_library_provider(Some(Arc::new(provider)));
        }
        ui.component_picker.invalidate_cache();
    }
}

pub(crate) fn sanitize_bundle_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        "imported_library".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn normalize_rel_path(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let stripped = replaced.strip_prefix("./").unwrap_or(&replaced);
    stripped.trim_start_matches('/').to_owned()
}

fn is_script_filename(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    lower.ends_with(".tcl")
        || lower.ends_with(".lua")
        || base == "xschemrc"
        || base == ".xschemrc"
        || base == "lunarschem.toml"
        || base == "ferroschem.toml"
}

pub(crate) fn is_model_filename(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".lib")
        || lower.ends_with(".spice")
        || lower.ends_with(".sp")
        || lower.ends_with(".inc")
        || lower.ends_with(".mod")
        || lower.ends_with(".cir")
}

fn classify_bundle_kind(name: &str, symbols: &BTreeMap<String, String>) -> LibraryKind {
    let name_l = name.to_ascii_lowercase();
    if name_l.contains("sky130")
        || name_l.contains("gf180")
        || name_l.contains("sg13g2")
        || name_l.contains("pdk")
        || symbols.keys().any(|k| {
            let kl = k.to_ascii_lowercase();
            kl.contains("sky130") || kl.contains("gf180") || kl.contains("sg13g2")
        })
    {
        LibraryKind::Pdk
    } else {
        LibraryKind::User
    }
}

fn probe_header_meta(text: &str) -> (Option<String>, String) {
    let mut device_type = None;
    let mut description = String::new();
    for line in text.lines().take(64) {
        let trimmed = line.trim();
        if device_type.is_none() {
            if let Some(rest) = trimmed.strip_prefix("type=") {
                device_type = Some(rest.trim_matches('"').to_owned());
            } else if let Some(rest) = trimmed.strip_prefix("K {type=") {
                device_type = Some(rest.trim_end_matches('}').trim_matches('"').to_owned());
            } else if let Some(rest) = trimmed.strip_prefix("(prop \"type\" \"")
                && let Some(val) = rest.strip_suffix("\")")
            {
                device_type = Some(val.to_owned());
            }
        }
        if description.is_empty()
            && let Some(rest) = trimmed.strip_prefix("(prop \"description\" \"")
            && let Some(val) = rest.strip_suffix("\")")
        {
            description = val.to_owned();
        }
        if device_type.is_some() && !description.is_empty() {
            break;
        }
    }
    (device_type, description)
}

fn resolve_with_exts<'a>(
    map: &'a BTreeMap<String, String>,
    raw_ref: &str,
    exts: &[&str],
) -> Option<(String, &'a str)> {
    let clean = normalize_rel_path(raw_ref);
    if clean.is_empty() {
        return None;
    }
    if let Some(text) = map.get(&clean) {
        return Some((clean, text.as_str()));
    }
    for variant in ext_variants(&clean, exts) {
        if let Some(text) = map.get(&variant) {
            return Some((variant, text.as_str()));
        }
    }
    let target_base = clean.rsplit('/').next().unwrap_or(&clean);
    let target_variants = ext_variants(target_base, exts);
    for (key, text) in map {
        let key_base = key.rsplit('/').next().unwrap_or(key);
        if key_base == target_base || target_variants.iter().any(|v| v == key_base) {
            return Some((key.clone(), text.as_str()));
        }
    }
    None
}

fn resolve_raw_script<'a>(
    map: &'a BTreeMap<String, String>,
    raw_ref: &str,
) -> Option<(String, &'a str)> {
    let clean = normalize_rel_path(raw_ref);
    if clean.is_empty() {
        return None;
    }
    if let Some(text) = map.get(&clean) {
        return Some((clean, text.as_str()));
    }
    let target_base = clean.rsplit('/').next().unwrap_or(&clean);
    for (key, text) in map {
        let key_base = key.rsplit('/').next().unwrap_or(key);
        if key_base == target_base {
            return Some((key.clone(), text.as_str()));
        }
    }
    None
}

fn ext_variants(path: &str, exts: &[&str]) -> Vec<String> {
    let own = exts.iter().find(|e| path.ends_with(*e));
    let stem = own.and_then(|e| path.strip_suffix(e)).unwrap_or(path);
    exts.iter()
        .filter(|e| Some(*e) != own)
        .map(|e| format!("{stem}{e}"))
        .collect()
}

#[cfg(target_arch = "wasm32")]
async fn fetch_and_unpack_pack_wasm(
    url: &str,
    sha256: Option<&str>,
    progress: &dyn Fn(u64, u64),
) -> Result<(usize, usize, Vec<WebPickedFile>), String> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    let window = web_sys::window().ok_or_else(|| "browser window is unavailable".to_owned())?;
    let resp_val = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|e| format!("PDK pack fetch failed for `{url}`: {e:?}"))?;
    let resp: web_sys::Response = resp_val
        .dyn_into()
        .map_err(|_| "browser fetch did not return a Response".to_owned())?;
    if !resp.ok() {
        return Err(format!(
            "Optional PDK pack is not hosted on this server (HTTP {} for `{url}`). Use Desktop or Import Library... on local PDK folders.",
            resp.status()
        ));
    }
    // A compressed answer has the length of what is sent, not of the file.
    let header = |name: &str| resp.headers().get(name).ok().flatten();
    let total = header("content-length")
        .filter(|_| header("content-encoding").is_none())
        .and_then(|length| length.parse().ok())
        .unwrap_or(0);
    let body = resp
        .body()
        .ok_or_else(|| "the PDK pack answer has no content".to_owned())?;
    let reader: web_sys::ReadableStreamDefaultReader = body
        .get_reader()
        .dyn_into()
        .map_err(|_| "failed to read the PDK pack answer".to_owned())?;
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        let part = JsFuture::from(reader.read())
            .await
            .map_err(|e| format!("PDK pack transfer interrupted: {e:?}"))?;
        let field = |name: &str| js_sys::Reflect::get(&part, &name.into());
        if field("done").is_ok_and(|done| done.is_truthy()) {
            break;
        }
        let value = field("value").map_err(|e| format!("PDK pack transfer interrupted: {e:?}"))?;
        bytes.extend(js_sys::Uint8Array::new(&value).to_vec());
        progress(bytes.len() as u64, total);
    }
    let unpacked = lunarschem_engine::unpack_pdk_pack_zip(&bytes, sha256)?;
    let files = unpacked
        .files
        .into_iter()
        .map(|(name, text)| {
            let declared_size_bytes = Some(text.len() as u64);
            WebPickedFile {
                name,
                bytes: text.into_bytes(),
                handle_id: None,
                declared_size_bytes,
            }
        })
        .collect();
    Ok((unpacked.symbol_count, unpacked.model_count, files))
}
