// SPDX-License-Identifier: GPL-3.0-or-later
//! Browser folder / PDK bundle import (`WebLibraryHost`), in-memory
//! [`WebLibraryProvider`], and `IndexedDB`-persisted [`PersistedLibraryBundle`]s.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ferroschem_core::{Document, Schematic, Symbol};
use ferroschem_engine::library::symbol_display_name;
use ferroschem_engine::{
    CatalogEntry, LibraryInfo, LibraryKind, LibraryProvider, PdkEnvironment, Session,
};
use ferroschem_format::parse_document;
use ferroschem_ui_egui::FerroSchemUi;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::file_io::{WebPickedFile, is_schematic_filename, is_symbol_filename};

/// Maximum number of imported library/PDK bundles stored in one browser workspace.
pub const MAX_WEB_LIBRARIES: usize = 8;
/// Maximum total symbol files accepted across a single imported library bundle.
pub const MAX_WEB_LIB_SYMBOLS: usize = 1_024;
/// Maximum total SPICE model/include files accepted across a single imported bundle.
pub const MAX_WEB_LIB_MODELS: usize = 256;
/// Maximum single symbol or model file size (2 MiB) accepted during browser library import.
pub const MAX_WEB_LIB_FILE_BYTES: usize = 2 * 1024 * 1024;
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
                } else if base.eq_ignore_ascii_case("ferroschem.toml") {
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
            out.pdk_env.vars = probe.project_config().pdk.vars.clone();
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
            resolve_with_exts(&self.raw_symbols, symbol_ref, &[".sym", ".fsym"])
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
        let Some((key, text)) =
            resolve_with_exts(&self.raw_schematics, schematic_ref, &[".sch", ".fsch"])
        else {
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

/// Host controller managing browser folder / PDK bundle imports and [`WebLibraryProvider`] sync.
#[derive(Debug, Default)]
pub struct WebLibraryHost {
    bundles: Vec<PersistedLibraryBundle>,
    channel: WebLibraryChannel,
    version: u64,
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

    /// Launch the browser folder / directory picker on `wasm32`.
    pub fn request_import_folder(&mut self) {
        #[cfg(target_arch = "wasm32")]
        crate::file_io_wasm::trigger_import_library_folder(self.channel.clone());
    }

    /// Drain async folder-import events and apply valid bundles to `ui`.
    pub fn pump_events(&mut self, ui: &mut FerroSchemUi) -> usize {
        let events = self.channel.drain_events();
        let count = events.len();
        for ev in events {
            match ev {
                WebLibraryEvent::Imported { bundle_name, files } => {
                    match self.ingest_library_files(ui, bundle_name, files) {
                        Ok(_) => ui.last_command_error = None,
                        Err(err) => ui.last_command_error = Some(err),
                    }
                }
                WebLibraryEvent::Cancelled => {}
                WebLibraryEvent::Error(err) => ui.last_command_error = Some(err),
            }
        }
        count
    }

    /// Validate and ingest a folder/bundle of symbol and SPICE model files into `ui`.
    pub fn ingest_library_files(
        &mut self,
        ui: &mut FerroSchemUi,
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
            } else {
                skipped_count += 1;
            }
        }

        if symbols.is_empty() && schematics.is_empty() && scripts.is_empty() {
            return Err(format!(
                "folder `{clean_name}` contained no valid `.sym`/`.fsym`, `.sch`/`.fsch`, or script files"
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
        };
        if let Some(existing) = self.bundles.iter_mut().find(|b| b.name == clean_name) {
            *existing = bundle;
        } else {
            if self.bundles.len() >= MAX_WEB_LIBRARIES {
                self.bundles.remove(0);
            }
            self.bundles.push(bundle);
        }

        self.sync_ui_provider(ui);
        Ok(summary)
    }

    /// Remove an imported library bundle by name and refresh `ui`.
    pub fn remove_bundle(&mut self, ui: &mut FerroSchemUi, name: &str) -> bool {
        let before = self.bundles.len();
        self.bundles.retain(|b| b.name != name);
        let removed = self.bundles.len() < before;
        if removed {
            self.sync_ui_provider(ui);
        }
        removed
    }

    /// Restore persisted bundles loaded from `IndexedDB` bootstrap.
    pub fn restore_bundles(&mut self, ui: &mut FerroSchemUi, bundles: Vec<PersistedLibraryBundle>) {
        self.bundles = bundles.into_iter().take(MAX_WEB_LIBRARIES).collect();
        self.sync_ui_provider(ui);
    }

    fn sync_ui_provider(&mut self, ui: &mut FerroSchemUi) {
        self.version = self.version.saturating_add(1);
        if self.bundles.is_empty() {
            ui.set_library_provider(None);
        } else {
            let provider = Arc::new(WebLibraryProvider::from_bundles(&self.bundles));
            ui.set_library_provider(Some(provider));
        }
        ui.component_picker.invalidate_cache();
    }
}

fn sanitize_bundle_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        "imported_library".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn normalize_rel_path(raw: &str) -> String {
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
        || base == "ferroschem.toml"
}

fn is_model_filename(path: &str) -> bool {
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
    exts: &[&str; 2],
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

fn ext_variants(path: &str, exts: &[&str; 2]) -> Vec<String> {
    if let Some(stem) = path.strip_suffix(exts[0]) {
        vec![format!("{stem}{}", exts[1])]
    } else if let Some(stem) = path.strip_suffix(exts[1]) {
        vec![format!("{stem}{}", exts[0])]
    } else {
        vec![format!("{path}{}", exts[0]), format!("{path}{}", exts[1])]
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn ingests_web_pdk_bundle_searches_inspects_and_removes() -> Result<(), String> {
        let mut ui = FerroSchemUi::new();
        let mut host = WebLibraryHost::new();

        let files = vec![
            WebPickedFile::from_bytes(
                "sky130_fd_pr/nfet_01v8.sym",
                b"v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=nmos\ntemplate=\"name=M1 model=sky130_fd_pr__nfet_01v8 L=0.15 W=1\"}\nV {}\nS {}\nE {}\nB 5 -2.5 -2.5 2.5 2.5 {name=D dir=inout}\n".to_vec(),
                None,
            ),
            WebPickedFile::from_bytes(
                "models/sky130.lib.spice",
                b".lib tt\n.endl tt\n".to_vec(),
                None,
            ),
            WebPickedFile::from_bytes("README.txt", b"ignored".to_vec(), None),
        ];

        let summary = host.ingest_library_files(&mut ui, "sky130A".to_owned(), files)?;
        assert_eq!(summary.kind, LibraryKind::Pdk);
        assert_eq!(summary.symbol_count, 1);
        assert_eq!(summary.model_count, 1);
        assert_eq!(summary.skipped_count, 1);

        let search = ui
            .session
            .execute("lib.search", &json!({ "query": "nfet_01v8" }))
            .map_err(|e| e.to_string())?;
        assert_eq!(
            search["items"][0]["id"].as_str(),
            Some("sky130_fd_pr/nfet_01v8.sym")
        );

        let inspected = ui
            .session
            .execute(
                "lib.inspect",
                &json!({ "id": "sky130_fd_pr/nfet_01v8.sym" }),
            )
            .map_err(|e| e.to_string())?;
        assert_eq!(inspected["pin_count"].as_u64(), Some(1));

        assert!(host.remove_bundle(&mut ui, "sky130A"));
        assert_eq!(host.bundle_count(), 0);
        assert!(
            ui.session
                .execute(
                    "lib.inspect",
                    &json!({ "id": "sky130_fd_pr/nfet_01v8.sym" })
                )
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn bundle_registers_subcircuit_schematics_scripts_and_xschemrc() -> Result<(), String> {
        let mut ui = FerroSchemUi::new();
        let mut host = WebLibraryHost::new();

        let sub_sym = b"v {xschem version=3.4.8 file_version=1.2}\nK {type=subcircuit\nformat=\"@name @pinlist @symname\"\ntemplate=\"name=X1\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=A dir=in}\n";
        let sub_sch = b"v {xschem version=3.4.8 file_version=1.2}\nC {devices/ipin.sym} -20 0 0 0 {name=pA lab=A}\nC {devices/res.sym} 0 0 0 0 {name=R1 value=1k m=1}\nN -20 0 0 0 {lab=A}\n";
        let xschemrc = b"set SKYWATER_MODELS /pdk/sky130A/libs.tech/ngspice\n";
        let gen_tcl = b"puts \"v {xschem version=3.4.8 file_version=1.2}\\nK {type=resistor\\nformat=\\\"@name @pinlist @value\\\"\\ntemplate=\\\"name=R1 value=1k\\\"}\"\n";

        let summary = host.ingest_library_files(
            &mut ui,
            "sky130A".to_owned(),
            vec![
                WebPickedFile::from_bytes("sub/block.sym", sub_sym.to_vec(), None),
                WebPickedFile::from_bytes("sub/block.sch", sub_sch.to_vec(), None),
                WebPickedFile::from_bytes("xschemrc", xschemrc.to_vec(), None),
                WebPickedFile::from_bytes("generators/gen.tcl", gen_tcl.to_vec(), None),
            ],
        )?;
        assert_eq!(summary.symbol_count, 1);
        assert_eq!(summary.schematic_count, 1);
        assert_eq!(summary.script_count, 2);

        let top = "v {xschem version=3.4.8 file_version=1.2}\nC {sub/block.sym} 0 0 0 0 {name=X1}\nC {devices/code.sym} 40 0 0 0 {name=LIB value=\"tcleval(.lib $::SKYWATER_MODELS/sky130.lib.spice tt)\"}\n";
        ui.load_document_text("top.sch", top)?;
        let net = ui
            .session
            .execute("netlist.spice", &json!({}))
            .map_err(|e| e.to_string())?;
        let spice = net["spice"].as_str().ok_or("missing spice")?;
        assert!(spice.contains(".subckt block A"), "got:\n{spice}");
        assert!(
            spice.contains(".lib /pdk/sky130A/libs.tech/ngspice/sky130.lib.spice tt"),
            "got:\n{spice}"
        );
        let desc = ui
            .session
            .execute("hier.descend", &json!({ "instance": "X1" }))
            .map_err(|e| e.to_string())?;
        assert_eq!(desc["depth"], json!(1));
        Ok(())
    }
}
