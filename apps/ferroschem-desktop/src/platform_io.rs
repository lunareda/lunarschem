// SPDX-License-Identifier: GPL-3.0-or-later
//! Native desktop file I/O, symbol autoloading, and `rfd` dialog adapter for
//! [`ferroschem_ui_egui::PlatformRequest`] (ADR 0006).
//!
//! `rfd` lives strictly inside `apps/ferroschem-desktop` so `L0`–`L3` crates remain
//! 100% `wasm32`-clean and headlessly testable.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferroschem_sim::SimRequest;
use ferroschem_ui_egui::{
    AppView, FerroSchemUi, NativeLibraryProvider, NetlistExportFormat, PlatformRequest, SheetFile,
    builtin_samples, file_name_from_path, infer_export_format, parse_generator_ref,
};
use serde_json::Value;

use crate::assistant_host::DesktopAssistantHost;
use crate::atomic_write::write_file;
use crate::env_probe::{DesktopEnvProbeHost, DesktopProbeConfig};
use crate::python_host::DesktopPythonHost;
use crate::sim_host::DesktopSimHost;

const MAX_AUTOLOAD_FILES: usize = 4_096;
/// Upper bound (16 MiB) on single schematic/symbol files read from disk.
const MAX_DOC_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Upper bound (1 MiB) on `.lua`/`.tcl` script files loaded into the Script Console.
const MAX_SCRIPT_FILE_BYTES: usize = 1024 * 1024;

/// Trait abstracting native OS file pickers so [`process_platform_requests`] can be
/// unit-tested deterministically without spawning modal OS windows.
pub(crate) trait FileDialogProvider {
    fn pick_open_file(&self) -> Option<PathBuf>;
    fn pick_library_folder(&self) -> Option<PathBuf>;
    fn pick_save_file(&self, suggested_name: &str, is_symbol: bool) -> Option<PathBuf>;
    fn pick_export_netlist(
        &self,
        format: NetlistExportFormat,
        suggested_name: &str,
    ) -> Option<PathBuf>;
    fn pick_open_raw(&self) -> Option<PathBuf>;
    fn pick_save_raw(&self, suggested_name: &str) -> Option<PathBuf>;
    fn pick_save_plot(&self, suggested_name: &str, mime: &str) -> Option<PathBuf>;
    fn pick_open_script_file(&self) -> Option<PathBuf>;
    fn pick_open_python_script(&self) -> Option<PathBuf>;
}

/// Production desktop file-picker implementation backed by `rfd` (MIT).
pub(crate) struct NativeFileDialogs;

impl FileDialogProvider for NativeFileDialogs {
    fn pick_open_file(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open Schematic or Symbol")
            .add_filter("Schematics & Symbols", &["fsch", "fsym", "sch", "sym"])
            .add_filter("FerroSchem Native", &["fsch", "fsym"])
            .add_filter("xschem ASCII", &["sch", "sym"])
            .pick_file()
    }

    fn pick_library_folder(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Import Symbol / PDK Library Folder")
            .pick_folder()
    }

    fn pick_save_file(&self, suggested_name: &str, is_symbol: bool) -> Option<PathBuf> {
        let dialog = rfd::FileDialog::new()
            .set_title("Save As")
            .set_file_name(suggested_name);
        let dialog = if is_symbol {
            dialog
                .add_filter("FerroSchem Symbol (*.fsym)", &["fsym"])
                .add_filter("xschem Symbol (*.sym)", &["sym"])
        } else {
            dialog
                .add_filter("FerroSchem Schematic (*.fsch)", &["fsch"])
                .add_filter("xschem Schematic (*.sch)", &["sch"])
        };
        dialog.save_file()
    }

    fn pick_export_netlist(
        &self,
        format: NetlistExportFormat,
        suggested_name: &str,
    ) -> Option<PathBuf> {
        let (title, filter_label, exts): (&str, &str, &[&str]) = match format {
            NetlistExportFormat::Spice => (
                "Export SPICE Netlist",
                "SPICE Netlist",
                &["cir", "spice", "sp", "net"],
            ),
            NetlistExportFormat::Verilog => {
                ("Export Verilog Netlist", "Verilog Netlist", &["v", "sv"])
            }
            NetlistExportFormat::Vhdl => ("Export VHDL Netlist", "VHDL Netlist", &["vhdl", "vhd"]),
        };
        rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(suggested_name)
            .add_filter(filter_label, exts)
            .save_file()
    }

    fn pick_open_raw(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Import SPICE .raw Waveforms")
            .add_filter("SPICE Raw Waveforms", &["raw"])
            .pick_file()
    }

    fn pick_save_raw(&self, suggested_name: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Export SPICE .raw Waveforms")
            .set_file_name(suggested_name)
            .add_filter("SPICE Raw Waveforms", &["raw"])
            .save_file()
    }

    fn pick_save_plot(&self, suggested_name: &str, mime: &str) -> Option<PathBuf> {
        let ext = if mime == "image/svg+xml" {
            "svg"
        } else {
            "png"
        };
        rfd::FileDialog::new()
            .set_title("Export Waveform Plot")
            .set_file_name(suggested_name)
            .add_filter("Waveform Image", &[ext])
            .save_file()
    }

    fn pick_open_script_file(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Run Lua or Tcl Script")
            .add_filter("Lua / Tcl Scripts", &["lua", "tcl"])
            .pick_file()
    }

    fn pick_open_python_script(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Run Python Script")
            .add_filter("Python Scripts", &["py"])
            .pick_file()
    }
}

fn read_bounded_bytes(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "file {} exceeds {} MiB limit",
            path.display(),
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(buf)
}

/// Read a UTF-8 file with a strict byte ceiling (`MAX_DOC_FILE_BYTES`) to prevent OOM on
/// unexpectedly huge inputs.
pub(crate) fn read_bounded_utf8(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(MAX_DOC_FILE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if (buf.len() as u64) > MAX_DOC_FILE_BYTES {
        return Err(format!(
            "file {} exceeds {} MiB limit",
            path.display(),
            MAX_DOC_FILE_BYTES / (1024 * 1024)
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("file {} is not valid UTF-8: {e}", path.display()))
}

fn sym_extension_variants(path: &str) -> Vec<String> {
    if let Some(stem) = path.strip_suffix(".sym") {
        vec![format!("{stem}.fsym")]
    } else if let Some(stem) = path.strip_suffix(".fsym") {
        vec![format!("{stem}.sym")]
    } else {
        vec![format!("{path}.sym"), format!("{path}.fsym")]
    }
}

fn find_asset_file(search_dirs: &[PathBuf], reference: &str) -> Option<PathBuf> {
    let norm = reference.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    if clean.is_empty()
        || Path::new(clean)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let base = clean.rsplit('/').next().unwrap_or(clean);
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }

    let rel_variants = sym_extension_variants(clean);
    let base_variants = sym_extension_variants(base);

    // Pass 1: exact relative path (plus extension variants) across all search directories.
    for dir in search_dirs {
        let direct = dir.join(clean);
        if direct.is_file() {
            return Some(direct);
        }
        for variant in &rel_variants {
            let candidate = dir.join(variant);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Pass 2: basename fallback across all search directories.
    for dir in search_dirs {
        let flat = dir.join(base);
        if flat.is_file() {
            return Some(flat);
        }
        for variant in &base_variants {
            let candidate = dir.join(variant);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Load any referenced external symbol files found alongside the schematic or in `search_dirs`.
pub(crate) fn autoload_referenced_symbols(
    ui: &mut FerroSchemUi,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = ui
        .session
        .execute("doc.referenced_symbols", &Value::Null)
        .map_err(|e| e.to_string())?;
    let Some(refs) = refs_val.as_array() else {
        return Ok(());
    };

    for item in refs {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        let Some(sym_ref) = item.as_str() else {
            continue;
        };
        if let Some((script_path, _)) = parse_generator_ref(sym_ref) {
            if !loaded_files.insert(format!("gen:{script_path}")) {
                continue;
            }
            let Some(path) = find_asset_file(search_dirs, &script_path) else {
                continue;
            };
            let Ok(text) = read_bounded_utf8(&path) else {
                continue;
            };
            ui.session
                .execute(
                    "lib.register_generator",
                    &serde_json::json!({ "name": script_path, "text": text }),
                )
                .map_err(|e| format!("failed to register generator `{}`: {e}", path.display()))?;
            continue;
        }
        if !loaded_files.insert(format!("sym:{sym_ref}")) {
            continue;
        }
        let Some(path) = find_asset_file(search_dirs, sym_ref) else {
            continue;
        };
        let Ok(text) = read_bounded_utf8(&path) else {
            continue;
        };
        ui.register_symbol_text(sym_ref, &text)
            .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
    }
    Ok(())
}

/// Most rounds of loading sheets that the sheets loaded before refer to.
const MAX_HIERARCHY_PASSES: usize = 16;

/// Load the subcircuit sheets the hierarchy refers to, and their symbols, from
/// files in `search_dirs`, as xschem finds a child sheet next to its parent.
/// Each round loads what the sheets of the round before refer to.
pub(crate) fn autoload_subcircuit_sheets(
    ui: &mut FerroSchemUi,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    for _ in 0..MAX_HIERARCHY_PASSES {
        let refs = ui
            .session
            .execute("doc.subcircuit_refs", &Value::Null)
            .map_err(|e| e.to_string())?;
        let mut loaded_any = false;
        let names = |key: &str| -> Vec<Value> {
            refs.get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        for candidates in names("schematics") {
            if loaded_files.len() >= MAX_AUTOLOAD_FILES {
                return Ok(());
            }
            let Some(candidates) = candidates.as_array() else {
                continue;
            };
            // The first name found is the sheet; the rest are other spellings.
            let found = candidates
                .iter()
                .filter_map(Value::as_str)
                .find_map(|name| {
                    if loaded_files.contains(&format!("sch:{name}")) {
                        return None;
                    }
                    find_asset_file(search_dirs, name).map(|path| (name.to_owned(), path))
                });
            let Some((name, path)) = found else {
                continue;
            };
            loaded_files.insert(format!("sch:{name}"));
            let Ok(text) = read_bounded_utf8(&path) else {
                continue;
            };
            ui.register_schematic_text(&name, &text)
                .map_err(|e| format!("failed to register sheet `{}`: {e}", path.display()))?;
            loaded_any = true;
        }
        for symbol in names("symbols") {
            let Some(sym_ref) = symbol.as_str() else {
                continue;
            };
            if loaded_files.len() >= MAX_AUTOLOAD_FILES {
                return Ok(());
            }
            if !loaded_files.insert(format!("sym:{sym_ref}")) {
                continue;
            }
            let Some(path) = find_asset_file(search_dirs, sym_ref) else {
                continue;
            };
            let Ok(text) = read_bounded_utf8(&path) else {
                continue;
            };
            ui.register_symbol_text(sym_ref, &text)
                .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
            loaded_any = true;
        }
        if !loaded_any {
            break;
        }
    }
    Ok(())
}

/// Folders searched for the files a design at `path` refers to: its own
/// folder, the project's library folders, then `lib_dirs`.
fn design_search_dirs(ui: &FerroSchemUi, path: &Path, lib_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let start_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut search_dirs = vec![start_dir.to_path_buf()];
    search_dirs.extend(ui.session.resolve_project_lib_dirs(start_dir));
    search_dirs.extend(lib_dirs.iter().cloned());
    search_dirs
}

/// The file a subcircuit sheet called `name` is saved to: the file found for
/// that name as when loading, or else a new file of that name in the folder
/// of `top_path`, the design being saved.
fn sheet_file_path(
    ui: &FerroSchemUi,
    top_path: &Path,
    lib_dirs: &[PathBuf],
    name: &str,
) -> Result<PathBuf, String> {
    let search_dirs = design_search_dirs(ui, top_path, lib_dirs);
    if let Some(found) = find_asset_file(&search_dirs, name) {
        return Ok(found);
    }
    let norm = name.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    let relative = Path::new(clean);
    let plain = !clean.is_empty()
        && relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    match search_dirs.first() {
        Some(dir) if plain => Ok(dir.join(relative)),
        _ => Err(format!(
            "cannot tell where to save the subcircuit sheet `{name}`"
        )),
    }
}

/// Write every subcircuit sheet of a design saved at `top_path` to its own
/// file. Stops at the first file that cannot be written.
fn write_sheet_files(
    ui: &FerroSchemUi,
    top_path: &Path,
    lib_dirs: &[PathBuf],
    sheets: &[SheetFile],
) -> Result<(), String> {
    for sheet in sheets {
        let path = sheet_file_path(ui, top_path, lib_dirs, &sheet.name)?;
        if path == top_path {
            return Err(format!(
                "the subcircuit sheet `{}` would be saved over the design itself",
                sheet.name
            ));
        }
        write_output_file(&path, sheet.text.as_bytes())?;
    }
    Ok(())
}

/// The tab holding the file at `path`, however either path is spelled.
fn find_open_file(ui: &FerroSchemUi, path: &Path) -> Option<usize> {
    let target = fs::canonicalize(path).ok();
    ui.find_open_path(&path.to_string_lossy()).or_else(|| {
        let target = target?;
        ui.tab_summaries()
            .into_iter()
            .find(|tab| {
                tab.source_path
                    .as_deref()
                    .is_some_and(|p| fs::canonicalize(p).is_ok_and(|c| c == target))
            })
            .map(|tab| tab.index)
    })
}

/// Open `path` into either the active tab (`open_in_new_tab == false`) or a new tab
/// (`open_in_new_tab == true`), recording `source_path` and autoloading sibling symbols.
pub(crate) fn load_file_into_ui(
    ui: &mut FerroSchemUi,
    path: &Path,
    lib_dirs: &[PathBuf],
    open_in_new_tab: bool,
) -> Result<(), String> {
    // An open file is not read again: that would drop its unsaved edits.
    if open_in_new_tab && let Some(index) = find_open_file(ui, path) {
        ui.reveal_tab(index);
        return Ok(());
    }
    let text = read_bounded_utf8(path)?;
    let doc_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("design.sch");
    let source_path = path.to_string_lossy().into_owned();

    if open_in_new_tab {
        let _ = ui.open_document(doc_name, &text, Some(source_path))?;
    } else {
        ui.load_document_text(doc_name, &text)?;
        ui.set_active_source_path(Some(source_path));
    }

    let start_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if let Err(err) = ui
        .session
        .discover_and_load_project_files(start_dir, None, None, false)
    {
        ui.report_error(format!("project config warning: {err}"));
    }

    let search_dirs = design_search_dirs(ui, path, lib_dirs);
    let mut loaded = BTreeSet::new();
    autoload_referenced_symbols(ui, &search_dirs, &mut loaded)?;
    autoload_subcircuit_sheets(ui, &search_dirs, &mut loaded)?;
    ui.cache_active_recent_preview();
    ui.view = AppView::Workspace;
    ui.fit_to_view();
    Ok(())
}

/// Replace the file at `path`, leaving the old one if that fails.
fn write_output_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_file(path, bytes).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

/// Drain and fulfill all queued [`PlatformRequest`] intents from `ui`.
///
/// Returns `Some(error_message)` if any I/O operation failed.
#[cfg(test)]
pub(crate) fn process_platform_requests(
    ui: &mut FerroSchemUi,
    lib_dirs: &mut Vec<PathBuf>,
    dialogs: &dyn FileDialogProvider,
    assistant_host: &mut DesktopAssistantHost,
    sim_host: &DesktopSimHost,
    python_host: &DesktopPythonHost,
    control_discovery: Option<&Path>,
) -> Option<String> {
    process_platform_requests_with_env(
        ui,
        lib_dirs,
        dialogs,
        assistant_host,
        sim_host,
        python_host,
        None,
        None,
        control_discovery,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn process_platform_requests_with_env(
    ui: &mut FerroSchemUi,
    lib_dirs: &mut Vec<PathBuf>,
    dialogs: &dyn FileDialogProvider,
    assistant_host: &mut DesktopAssistantHost,
    sim_host: &DesktopSimHost,
    python_host: &DesktopPythonHost,
    env_probe: Option<&DesktopEnvProbeHost>,
    prefs_path: Option<&Path>,
    control_discovery: Option<&Path>,
) -> Option<String> {
    let requests = ui.drain_platform_requests();
    let mut last_err: Option<String> = None;

    for req in requests {
        let outcome = match req {
            PlatformRequest::OpenFileDialog => match dialogs.pick_open_file() {
                Some(path) => load_file_into_ui(ui, &path, lib_dirs, true),
                None => Ok(()),
            },
            PlatformRequest::ImportLibraryFolder => match dialogs.pick_library_folder() {
                Some(dir) => {
                    if !lib_dirs.contains(&dir) {
                        lib_dirs.push(dir);
                    }
                    let provider = Arc::new(NativeLibraryProvider::discover(lib_dirs));
                    ui.set_library_provider(Some(provider));
                    ui.component_picker.invalidate_cache();
                    Ok(())
                }
                None => Ok(()),
            },
            PlatformRequest::OpenRecent { id } => {
                let candidate = Path::new(&id);
                if candidate.is_file() {
                    load_file_into_ui(ui, candidate, lib_dirs, true)
                } else if let Some(index) = ui.find_open_recent(&id) {
                    ui.reveal_tab(index);
                    Ok(())
                } else if let Some(sample) = builtin_samples()
                    .iter()
                    .find(|s| s.id == id || s.doc_name == id)
                {
                    ui.open_sample(sample);
                    ui.fit_to_view();
                    Ok(())
                } else {
                    Err(format!("recent file `{id}` could not be found"))
                }
            }
            PlatformRequest::SaveFile {
                save_id,
                tab_id,
                path,
                text,
                sheets,
                ..
            } => match write_sheet_files(ui, Path::new(&path), lib_dirs, &sheets)
                .and_then(|()| write_output_file(Path::new(&path), text.as_bytes()))
            {
                Ok(()) => {
                    ui.finish_save(tab_id, save_id, None);
                    Ok(())
                }
                Err(err) => {
                    ui.abandon_save(tab_id, save_id);
                    Err(err)
                }
            },
            PlatformRequest::SaveFileAsDialog {
                save_id,
                tab_id,
                suggested_name,
                is_symbol,
                sheets,
            } => match dialogs.pick_save_file(&suggested_name, is_symbol) {
                Some(path) => {
                    let path_str = path.to_string_lossy().into_owned();
                    let format = infer_export_format(&path_str);
                    let written = ui.export_tab_text(tab_id, format).and_then(|text| {
                        write_sheet_files(ui, &path, lib_dirs, &sheets)?;
                        write_output_file(&path, text.as_bytes())
                    });
                    match written {
                        Ok(()) => {
                            ui.finish_save(tab_id, save_id, Some(path_str));
                            Ok(())
                        }
                        Err(err) => {
                            ui.abandon_save(tab_id, save_id);
                            Err(err)
                        }
                    }
                }
                None => {
                    ui.abandon_save(tab_id, save_id);
                    Ok(())
                }
            },
            PlatformRequest::ExportNetlistDialog {
                format,
                suggested_name,
                content,
            } => match dialogs.pick_export_netlist(format, &suggested_name) {
                Some(path) => write_output_file(&path, content.as_bytes()),
                None => Ok(()),
            },
            PlatformRequest::AssistantHttp {
                request_id,
                request,
            } => {
                if let Err(err) = assistant_host.dispatch_http(request_id, request) {
                    ui.handle_assistant_http_response(request_id, Err(err));
                }
                Ok(())
            }
            PlatformRequest::AssistantSecretLoad { slot } => {
                match assistant_host.load_secret(&slot) {
                    Ok(secret) => ui.set_assistant_secret_loaded(&slot, secret),
                    Err(err) => {
                        ui.set_assistant_secret_loaded(&slot, None);
                        ui.assistant.last_error = Some(err);
                    }
                }
                Ok(())
            }
            PlatformRequest::AssistantSecretSave { slot, secret } => {
                if let Err(err) = assistant_host.save_secret(&slot, &secret) {
                    ui.assistant.last_error = Some(err);
                }
                Ok(())
            }
            PlatformRequest::AssistantSecretDelete { slot } => {
                if let Err(err) = assistant_host.delete_secret(&slot) {
                    ui.assistant.last_error = Some(err);
                }
                Ok(())
            }
            PlatformRequest::RunSimulation {
                run_id,
                tab_id,
                deck,
                timeout_ms,
                working_dir,
                spiceinit,
                ..
            } => {
                sim_host.dispatch_run(
                    run_id,
                    tab_id,
                    SimRequest {
                        deck,
                        timeout_ms,
                        working_dir,
                        extra_files: Vec::new(),
                        spiceinit,
                    },
                );
                Ok(())
            }
            PlatformRequest::CancelSimulation { run_id } => {
                sim_host.cancel(run_id);
                Ok(())
            }
            PlatformRequest::TestSimBridge { .. } => Ok(()),
            PlatformRequest::ImportRawFile { tab_id, append } => match dialogs.pick_open_raw() {
                Some(path) => match File::open(&path) {
                    Ok(file) => {
                        let name = file_name_from_path(&path.to_string_lossy()).to_owned();
                        let reader = BufReader::with_capacity(64 * 1024, file);
                        ui.deliver_raw_stream_to(tab_id, &name, reader, append, None);
                        Ok(())
                    }
                    Err(e) => Err(format!("failed to open {}: {e}", path.display())),
                },
                None => Ok(()),
            },
            PlatformRequest::ExportRawFile {
                suggested_name,
                bytes,
            } => match dialogs.pick_save_raw(&suggested_name) {
                Some(path) => write_output_file(&path, &bytes),
                None => Ok(()),
            },
            PlatformRequest::ExportPlotImage {
                suggested_name,
                mime,
                bytes,
            } => match dialogs.pick_save_plot(&suggested_name, &mime) {
                Some(path) => write_output_file(&path, &bytes),
                None => Ok(()),
            },
            PlatformRequest::OpenScriptFileDialog => match dialogs.pick_open_script_file() {
                Some(path) => read_bounded_bytes(&path, MAX_SCRIPT_FILE_BYTES).and_then(|bytes| {
                    let code = String::from_utf8(bytes).map_err(|e| {
                        format!("script {} is not valid UTF-8: {e}", path.display())
                    })?;
                    let name = file_name_from_path(&path.to_string_lossy()).to_owned();
                    ui.deliver_script_file_and_run(&name, &code);
                    let mut search_dirs = Vec::new();
                    if let Some(parent) = path.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        search_dirs.push(parent.to_path_buf());
                    }
                    if let Some(doc_parent) = ui
                        .source_path
                        .as_deref()
                        .and_then(|p| Path::new(p).parent())
                        .filter(|p| !p.as_os_str().is_empty())
                    {
                        search_dirs.push(doc_parent.to_path_buf());
                        search_dirs.extend(ui.session.resolve_project_lib_dirs(doc_parent));
                    }
                    search_dirs.extend(lib_dirs.iter().cloned());
                    let mut loaded = BTreeSet::new();
                    autoload_referenced_symbols(ui, &search_dirs, &mut loaded)?;
                    Ok(())
                }),
                None => Ok(()),
            },
            PlatformRequest::RunPythonScript {
                run_id,
                path,
                timeout_ms,
            } => {
                let chosen = match path {
                    Some(p) => Some(PathBuf::from(p)),
                    None => dialogs.pick_open_python_script(),
                };
                if let Some(script_path) = chosen {
                    let name = file_name_from_path(&script_path.to_string_lossy()).to_owned();
                    ui.update_python_run_script_name(run_id, &name);
                    python_host.dispatch_run(
                        run_id,
                        script_path,
                        control_discovery.map(Path::to_path_buf),
                        timeout_ms,
                    );
                } else {
                    ui.cancel_python_script_selection(run_id);
                }
                Ok(())
            }
            PlatformRequest::CancelPythonScript { run_id } => {
                python_host.cancel(run_id);
                Ok(())
            }
            PlatformRequest::RefreshEnvironmentStatus => {
                if let Some(probe) = env_probe {
                    probe.trigger_probe(DesktopProbeConfig::from_paths(
                        control_discovery,
                        prefs_path,
                        "Refreshed",
                    ));
                } else {
                    ui.env_status.probing = false;
                }
                Ok(())
            }
        };
        if let Err(err) = outcome {
            last_err = Some(err);
        }
    }

    last_err
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};

    use serde_json::json;

    use super::*;

    struct MockDialogs {
        open: Option<PathBuf>,
        folder: Option<PathBuf>,
        save_as: Option<PathBuf>,
        export_spice: Option<PathBuf>,
        script: Option<PathBuf>,
    }

    impl FileDialogProvider for MockDialogs {
        fn pick_open_file(&self) -> Option<PathBuf> {
            self.open.clone()
        }

        fn pick_library_folder(&self) -> Option<PathBuf> {
            self.folder.clone()
        }

        fn pick_save_file(&self, _suggested_name: &str, _is_symbol: bool) -> Option<PathBuf> {
            self.save_as.clone()
        }

        fn pick_export_netlist(
            &self,
            _format: NetlistExportFormat,
            _suggested_name: &str,
        ) -> Option<PathBuf> {
            self.export_spice.clone()
        }

        fn pick_open_raw(&self) -> Option<PathBuf> {
            None
        }

        fn pick_save_raw(&self, _suggested_name: &str) -> Option<PathBuf> {
            None
        }

        fn pick_save_plot(&self, _suggested_name: &str, _mime: &str) -> Option<PathBuf> {
            None
        }

        fn pick_open_script_file(&self) -> Option<PathBuf> {
            self.script.clone()
        }

        fn pick_open_python_script(&self) -> Option<PathBuf> {
            None
        }
    }

    #[test]
    fn fulfills_open_save_as_direct_save_and_export_spice_without_os_dialogs() -> Result<(), String>
    {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("ferroschem_platform_io_{nanos}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let sym_path = dir.join("res.sym");
        fs::write(
            &sym_path,
            "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=resistor\nformat=\"@name @pinlist @value\"\ntemplate=\"name=R1 value=1k\"}\nV {}\nS {}\nE {}\nL 4 0 -10 0 10 {}\nB 5 -2.5 -12.5 2.5 -7.5 {name=P dir=inout}\nB 5 -2.5 7.5 2.5 12.5 {name=M dir=inout}\n",
        )
        .map_err(|e| e.to_string())?;

        let open_path = dir.join("input.sch");
        fs::write(
            &open_path,
            "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nN 0 -10 40 -10 {lab=VIN}\nN 0 10 40 10 {lab=GND}\nC {res.sym} 0 0 0 0 {name=R1 value=2k}\n",
        )
        .map_err(|e| e.to_string())?;

        let lib_folder = dir.join("extra_pdk");
        fs::create_dir_all(&lib_folder).map_err(|e| e.to_string())?;
        fs::write(
            lib_folder.join("custom_ind.fsym"),
            "(ferroschem_sym (version 1) (prop \"type\" \"inductor\") (prop \"description\" \"Imported folder inductor\") (pin \"P\" (dir inout) (at 0 -10)))\n",
        )
        .map_err(|e| e.to_string())?;

        let save_as_path = dir.join("saved_copy.fsch");
        let spice_path = dir.join("saved_copy.cir");
        let script_path = dir.join("gen_wire.lua");
        fs::write(
            &script_path,
            "ferroschem.add_wire({0, 0}, {40, 0}, { lab = \"LUA_NET\" })\nreturn \"ok\"\n",
        )
        .map_err(|e| e.to_string())?;
        let dialogs = MockDialogs {
            open: Some(open_path.clone()),
            folder: Some(lib_folder.clone()),
            save_as: Some(save_as_path.clone()),
            export_spice: Some(spice_path.clone()),
            script: Some(script_path),
        };

        let mut lib_dirs: Vec<PathBuf> = Vec::new();
        let mut ui = FerroSchemUi::new();
        let mut assistant_host = DesktopAssistantHost::with_secret_store(
            Box::new(ferroschem_assistant::MemorySecretStore::new()),
            || {},
        );
        let sim_host = DesktopSimHost::new(|| {});
        let python_host = DesktopPythonHost::new(|| {});
        assert_eq!(ui.tab_count(), 1);

        // 1. Open via PlatformRequest -> opens in a new tab & autoloads sibling `res.sym`.
        ui.request_open_file();
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert_eq!(ui.tab_count(), 2);
        assert_eq!(ui.session.document_name.as_deref(), Some("input.sch"));
        assert_eq!(
            ui.source_path.as_deref(),
            Some(open_path.to_string_lossy().as_ref())
        );
        assert!(!ui.is_active_dirty());

        // 2. Edit -> dirty becomes true; Save As `.fsch` writes native S-expression & clears dirty.
        ui.session
            .execute(
                "sch.wire.add",
                &json!({ "a": [40, -10], "b": [80, -10], "route": "direct" }),
            )
            .map_err(|e| e.to_string())?;
        assert!(ui.is_active_dirty());

        ui.request_save_as();
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert!(!ui.is_active_dirty());
        assert_eq!(ui.session.document_name.as_deref(), Some("saved_copy.fsch"));
        let saved_native = fs::read_to_string(&save_as_path).map_err(|e| e.to_string())?;
        assert!(saved_native.contains("ferroschem_sch"));

        // 3. Another edit + direct Save -> updates `saved_copy.fsch` directly.
        ui.session
            .execute(
                "sch.wire.add",
                &json!({ "a": [80, -10], "b": [100, -10], "route": "direct" }),
            )
            .map_err(|e| e.to_string())?;
        assert!(ui.is_active_dirty());
        ui.request_save();
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert!(!ui.is_active_dirty());

        // 4. Export SPICE -> writes netlist containing R1.
        ui.request_export_netlist(NetlistExportFormat::Spice);
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        let spice_text = fs::read_to_string(&spice_path).map_err(|e| e.to_string())?;
        assert!(spice_text.contains("R1"), "unexpected SPICE:\n{spice_text}");

        // 5. OpenRecent of an open file switches to it: no second tab, and unsaved
        // edits are kept however the path is spelled. A closed file is read again.
        ui.session
            .execute(
                "sch.wire.add",
                &json!({ "a": [100, -10], "b": [120, -10], "route": "direct" }),
            )
            .map_err(|e| e.to_string())?;
        let edited_tab = ui.active_tab_id();
        let tabs_before_recent = ui.tab_count();
        let other_spelling = dir.join(".").join("saved_copy.fsch");
        for spelling in [&save_as_path, &other_spelling] {
            assert!(ui.switch_tab(0));
            ui.request_open_recent(spelling.to_string_lossy().into_owned());
            assert_eq!(
                process_platform_requests(
                    &mut ui,
                    &mut lib_dirs,
                    &dialogs,
                    &mut assistant_host,
                    &sim_host,
                    &python_host,
                    None,
                ),
                None
            );
            assert_eq!(ui.tab_count(), tabs_before_recent);
            assert_eq!(ui.active_tab_id(), edited_tab);
            assert!(ui.is_active_dirty());
        }

        assert!(ui.close_tab(ui.active_tab_index()));
        ui.request_open_recent(save_as_path.to_string_lossy().into_owned());
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert_eq!(ui.tab_count(), tabs_before_recent);
        assert_eq!(ui.session.document_name.as_deref(), Some("saved_copy.fsch"));
        assert!(!ui.is_active_dirty());

        ui.request_open_recent("/nonexistent/missing_recent.fsch");
        assert!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            )
            .is_some_and(|err| err.contains("missing_recent.fsch"))
        );

        // 6. ImportLibraryFolder discovers new symbol folder into NativeLibraryProvider.
        ui.request_import_library_folder();
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert_eq!(lib_dirs, vec![lib_folder]);
        let found = ui
            .session
            .execute("lib.search", &json!({ "query": "custom_ind" }))
            .map_err(|e| e.to_string())?;
        assert_eq!(found["items"][0]["id"].as_str(), Some("custom_ind.fsym"));

        // 7. OpenScriptFileDialog loads a `.lua` file into the console and executes it.
        let wires_before = ui
            .session
            .document
            .as_schematic()
            .map_or(0, |s| s.wires.len());
        ui.request_open_script_file();
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert!(ui.panels.script_console.open);
        assert_eq!(
            ui.session
                .document
                .as_schematic()
                .map_or(0, |s| s.wires.len()),
            wires_before + 1
        );

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn save_then_close_closes_only_after_the_file_is_written() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("ferroschem_save_close_{nanos}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let saved = dir.join("kept.fsch");

        let mut ui = FerroSchemUi::new();
        let mut assistant_host = DesktopAssistantHost::with_secret_store(
            Box::new(ferroschem_assistant::MemorySecretStore::new()),
            || {},
        );
        let sim_host = DesktopSimHost::new(|| {});
        let python_host = DesktopPythonHost::new(|| {});
        // Cancelled dialog, then a write into a missing folder, then success.
        for (save_as, tabs, fails) in [
            (None, 2, false),
            (Some(dir.join("missing").join("a.fsch")), 2, true),
            (Some(saved.clone()), 1, false),
        ] {
            if ui.tab_count() == 1 {
                ui.open_new_tab();
                ui.session
                    .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
                    .map_err(|e| e.to_string())?;
            }
            let ctx = egui::Context::default();
            assert!(!ui.request_close_tab(1));
            // Enter answers the question with Save.
            for events in [Vec::new(), vec![enter()]] {
                let input = egui::RawInput {
                    events,
                    ..egui::RawInput::default()
                };
                let _ = ctx.run(input, |ctx| ui.ui(ctx));
            }
            let dialogs = MockDialogs {
                open: None,
                folder: None,
                save_as,
                export_spice: None,
                script: None,
            };
            let error = process_platform_requests(
                &mut ui,
                &mut Vec::new(),
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            );
            assert_eq!(error.is_some(), fails, "{error:?}");
            assert_eq!(ui.tab_count(), tabs);
        }
        assert!(saved.is_file());
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn a_sibling_child_sheet_is_loaded_and_saved_to_its_own_file() -> Result<(), String> {
        // Saving inside a child used to write the child sheet over the parent's file.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("ferroschem_child_sheet_{nanos}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let top_text =
            "v {xschem version=3.4.8 file_version=1.2}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
        let top = dir.join("top.sch");
        let child = dir.join("subcell.sch");
        fs::write(&top, top_text).map_err(|e| e.to_string())?;
        fs::write(
            &child,
            "v {xschem version=3.4.8 file_version=1.2}\nN 0 0 40 0 {lab=SUB}\n",
        )
        .map_err(|e| e.to_string())?;

        let mut ui = FerroSchemUi::new();
        load_file_into_ui(&mut ui, &top, &[], true)?;
        ui.descend_hierarchy("x1")?;
        ui.session
            .execute("sch.wire.add", &json!({ "a": [0, 60], "b": [40, 60] }))
            .map_err(|e| e.to_string())?;
        assert!(ui.is_active_dirty());

        ui.request_save();
        let dialogs = MockDialogs {
            open: None,
            folder: None,
            save_as: None,
            export_spice: None,
            script: None,
        };
        let error = process_platform_requests(
            &mut ui,
            &mut Vec::new(),
            &dialogs,
            &mut DesktopAssistantHost::with_secret_store(
                Box::new(ferroschem_assistant::MemorySecretStore::new()),
                || {},
            ),
            &DesktopSimHost::new(|| {}),
            &DesktopPythonHost::new(|| {}),
            None,
        );
        assert_eq!(error, None);
        let top_after = fs::read_to_string(&top).map_err(|e| e.to_string())?;
        let child_after = fs::read_to_string(&child).map_err(|e| e.to_string())?;
        assert!(
            top_after.contains("subcell.sym"),
            "top keeps the top sheet: {top_after}"
        );
        assert!(
            !top_after.contains("lab=SUB"),
            "and not the child: {top_after}"
        );
        assert!(
            child_after.contains("N 0 60 40 60"),
            "child edit in its file: {child_after}"
        );
        assert!(!ui.is_active_dirty());
        ui.ascend_hierarchy()?;
        assert!(!ui.is_active_dirty(), "every sheet is in its file");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    fn enter() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }
}
