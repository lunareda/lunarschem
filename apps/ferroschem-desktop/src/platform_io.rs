// SPDX-License-Identifier: GPL-3.0-or-later
//! Native desktop file I/O, symbol autoloading, and `rfd` dialog adapter for
//! [`ferroschem_ui_egui::PlatformRequest`] (ADR 0006).
//!
//! `rfd` lives strictly inside `apps/ferroschem-desktop` so `L0`–`L3` crates remain
//! 100% `wasm32`-clean and headlessly testable.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferroschem_assistant::acp::AcpEvent;
use ferroschem_sim::SimRequest;
use ferroschem_ui_egui::{
    AppView, FerroSchemUi, NativeLibraryProvider, NetlistExportFormat, PlatformRequest, WaveFormat,
    builtin_samples, file_name_from_path, infer_export_format,
};

use crate::assistant_host::DesktopAssistantHost;
use crate::env_probe::{DesktopEnvProbeHost, DesktopProbeConfig};
use crate::python_host::DesktopPythonHost;
use crate::sim_host::DesktopSimHost;
use ferroschem_files::write_file;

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
    /// Verilog or VHDL files for the Digital panel.
    fn pick_open_hdl_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    /// Where to save a Digital panel source that has no file yet.
    fn pick_save_hdl(&self, _suggested_name: &str) -> Option<PathBuf> {
        None
    }
    /// A `.gds` or `.mag` layout for the Layout panel.
    fn pick_open_layout(&self) -> Option<PathBuf> {
        None
    }
    /// A component model file (text or zip) to import.
    fn pick_open_model_file(&self) -> Option<PathBuf> {
        None
    }
    /// A folder to open as a workspace.
    fn pick_workspace_folder(&self) -> Option<PathBuf> {
        None
    }
    /// The program (or, for a folder tool, the folder) to use for `tool`.
    fn pick_tool_path(&self, _tool: ferroschem_toolpaths::Tool) -> Option<PathBuf> {
        None
    }
    /// Where to save a chat exported as Markdown.
    fn pick_save_markdown(&self, _suggested_name: &str) -> Option<PathBuf> {
        None
    }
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
            .set_title("Import Waveforms")
            .add_filter("Waveforms (.raw, .vcd, .fst)", &["raw", "vcd", "fst"])
            .add_filter("SPICE Raw Waveforms", &["raw"])
            .add_filter("Value Change Dump", &["vcd"])
            .add_filter("Fast Signal Trace", &["fst"])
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

    fn pick_open_hdl_files(&self) -> Vec<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open Verilog or VHDL")
            .add_filter("Verilog and VHDL", HDL_EXTENSIONS)
            .pick_files()
            .unwrap_or_default()
    }

    fn pick_save_hdl(&self, suggested_name: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Save Verilog or VHDL")
            .set_file_name(suggested_name)
            .add_filter("Verilog and VHDL", HDL_EXTENSIONS)
            .save_file()
    }

    fn pick_open_layout(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open Layout")
            .add_filter("Layouts", &["gds", "gds2", "gdsii", "mag"])
            .pick_file()
    }

    fn pick_open_model_file(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Import Model File")
            .add_filter("Model files", ferroschem_ui_egui::MODEL_FILE_EXTENSIONS)
            .add_filter("All files", &["*"])
            .pick_file()
    }

    fn pick_workspace_folder(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open Workspace Folder")
            .pick_folder()
    }

    fn pick_tool_path(&self, tool: ferroschem_toolpaths::Tool) -> Option<PathBuf> {
        let dialog = rfd::FileDialog::new().set_title(format!("Choose {}", tool.label()));
        match tool.kind() {
            ferroschem_toolpaths::ToolKind::Folder => dialog.pick_folder(),
            ferroschem_toolpaths::ToolKind::Program => dialog.pick_file(),
        }
    }

    fn pick_save_markdown(&self, suggested_name: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Export Chat")
            .set_file_name(suggested_name)
            .add_filter("Markdown", &["md"])
            .save_file()
    }
}

/// Files the Digital panel opens.
const HDL_EXTENSIONS: &[&str] = &["v", "sv", "vh", "svh", "vhd", "vhdl"];

mod design_files;
pub(crate) mod hdl_files;
pub(crate) mod model_files;
pub(crate) mod workspace_files;
pub(crate) mod workspace_watch;
pub(crate) use design_files::{
    autoload_referenced_symbols, autoload_subcircuit_sheets, read_bounded_utf8,
};
use design_files::{design_search_dirs, read_bounded_bytes, write_sheet_files};
use ferroschem_files::AssetSearch;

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
    // A workspace found above the file: use its tool paths if trusted, or ask.
    ui.check_workspace_trust();

    let search_dirs = design_search_dirs(ui, path, lib_dirs);
    ui.session.set_include_dirs(
        search_dirs
            .dirs()
            .into_iter()
            .map(Path::to_path_buf)
            .collect(),
    );
    ui.session.sheet_sources.clear();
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
            } => match write_sheet_files(ui, Path::new(&path), &sheets)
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
                        write_sheet_files(ui, &path, &sheets)?;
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
            PlatformRequest::AssistantDetectLocal { request_id } => {
                if let Err(err) = assistant_host.detect_local(request_id) {
                    ui.handle_local_detection(request_id, Err(err));
                }
                Ok(())
            }
            PlatformRequest::AssistantAgentStart {
                assistant_id,
                working_dir,
            } => {
                if let Err(err) = assistant_host.start_agent(
                    &assistant_id,
                    working_dir.as_deref(),
                    control_discovery,
                ) {
                    ui.handle_agent_events(vec![AcpEvent::Stopped(err)]);
                }
                Ok(())
            }
            PlatformRequest::AssistantAgentPrompt { text } => {
                if let Err(err) = assistant_host.agent_prompt(&text) {
                    ui.handle_agent_events(vec![AcpEvent::Stopped(err)]);
                }
                Ok(())
            }
            PlatformRequest::AssistantAgentSetModel { model_id } => {
                if let Err(err) = assistant_host.agent_set_model(&model_id) {
                    ui.handle_agent_events(vec![AcpEvent::ModelSwitchFailed(err)]);
                }
                Ok(())
            }
            PlatformRequest::AssistantAgentCancel => {
                assistant_host.agent_cancel();
                Ok(())
            }
            PlatformRequest::AssistantAgentPermission {
                request_key,
                option_id,
            } => {
                assistant_host.agent_permission(&request_key, option_id.as_deref());
                Ok(())
            }
            PlatformRequest::AssistantAgentStop => {
                assistant_host.stop_agent();
                Ok(())
            }
            PlatformRequest::ChatStore(request) => {
                crate::hosts::chat_host::handle_chat_request(ui, request);
                Ok(())
            }
            PlatformRequest::ExportChatMarkdown {
                suggested_name,
                text,
            } => match dialogs.pick_save_markdown(&suggested_name) {
                Some(path) => write_output_file(&path, text.as_bytes()),
                None => Ok(()),
            },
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
                cosim,
                ..
            } => {
                sim_host.dispatch_mixed_run(
                    run_id,
                    tab_id,
                    SimRequest {
                        deck,
                        timeout_ms,
                        working_dir,
                        extra_files: Vec::new(),
                        cosim: Default::default(),
                        spiceinit,
                    },
                    cosim,
                );
                Ok(())
            }
            PlatformRequest::CancelSimulation { run_id } => {
                sim_host.cancel(run_id);
                Ok(())
            }
            PlatformRequest::RunHdl {
                run_id,
                tab_id,
                lint,
                request,
            } => {
                sim_host.hdl.dispatch(run_id, tab_id, lint, *request);
                Ok(())
            }
            PlatformRequest::ModelFetch { job } => {
                sim_host.models.dispatch(*job);
                Ok(())
            }
            PlatformRequest::CancelHdl { run_id } => {
                sim_host.hdl.cancel(run_id);
                Ok(())
            }
            PlatformRequest::RunLayoutCheck {
                run_id,
                tab_id,
                check,
            } => {
                if let Some(run) = check.take() {
                    sim_host.layout.dispatch(run_id, tab_id, run);
                }
                Ok(())
            }
            PlatformRequest::CancelLayoutCheck { run_id } => {
                sim_host.layout.cancel(run_id);
                Ok(())
            }
            PlatformRequest::OpenLayoutDialog => {
                if let Some(path) = dialogs.pick_open_layout() {
                    ui.open_layout_path(&path.to_string_lossy());
                }
                Ok(())
            }
            PlatformRequest::OpenModelFileDialog => match dialogs.pick_open_model_file() {
                Some(path) => model_files::open_picked(ui, &path),
                None => Ok(()),
            },
            PlatformRequest::StoreDownloadedModels { models } => {
                match prefs_path.and_then(model_files::store_dir) {
                    Some(dir) => model_files::store(&dir, &models),
                    None => Ok(()),
                }
            }
            PlatformRequest::OpenHdlFilesDialog => {
                hdl_files::open_picked(ui, &dialogs.pick_open_hdl_files())
            }
            PlatformRequest::LoadHdlProject {
                dir,
                sources,
                include_dirs,
            } => hdl_files::load_project(ui, Path::new(&dir), &sources, &include_dirs),
            PlatformRequest::SaveHdlFile {
                path,
                disk_path,
                text,
            } => hdl_files::save(ui, dialogs, &path, disk_path, &text),
            PlatformRequest::TestSimBridge { .. } => Ok(()),
            PlatformRequest::ImportRawFile { tab_id, append } => match dialogs.pick_open_raw() {
                // VCD and FST files are read whole by `wave.load`; `.raw` files are streamed.
                Some(path)
                    if matches!(
                        WaveFormat::from_file_name(&path.to_string_lossy()),
                        Some(WaveFormat::Vcd | WaveFormat::Fst)
                    ) =>
                {
                    ui.deliver_wave_path_to(tab_id, &path.to_string_lossy(), append);
                    Ok(())
                }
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
                    // The design's folder is the sheet's; the script's own folder is
                    // searched after the libraries.
                    let script_dir = path.parent().filter(|p| !p.as_os_str().is_empty());
                    let doc_dir = ui
                        .source_path
                        .as_deref()
                        .and_then(|p| Path::new(p).parent())
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(Path::to_path_buf);
                    let mut library = doc_dir
                        .as_deref()
                        .map(|dir| ui.session.resolve_project_lib_dirs(dir))
                        .unwrap_or_default();
                    library.extend(lib_dirs.iter().cloned());
                    library.extend(script_dir.map(Path::to_path_buf));
                    let search_dirs = AssetSearch::new(doc_dir.as_deref().or(script_dir), &library);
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
            PlatformRequest::OpenWorkspaceDialog => match dialogs.pick_workspace_folder() {
                Some(dir) => workspace_files::open_workspace(ui, &dir, lib_dirs),
                None => Ok(()),
            },
            PlatformRequest::OpenWorkspace { root } => {
                workspace_files::open_recent_workspace(ui, &root, lib_dirs)
            }
            PlatformRequest::SearchWorkspace { root, query } => {
                workspace_files::search_workspace(ui, &root, &query);
                Ok(())
            }
            PlatformRequest::SaveWorkspaceSession { root, state } => {
                workspace_files::save_session(&root, &state)
            }
            PlatformRequest::BrowseToolPath { tool } => {
                workspace_files::browse_tool_path(ui, &tool, |t| dialogs.pick_tool_path(t))
            }
            PlatformRequest::SaveWorkspaceSetting {
                root,
                key,
                value,
                local,
            } => workspace_files::save_setting(ui, &root, &key, value.as_deref(), local),
            PlatformRequest::RefreshEnvironmentStatus => {
                workspace_files::apply_tool_overrides(ui);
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
mod tests;
