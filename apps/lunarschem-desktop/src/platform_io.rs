// SPDX-License-Identifier: GPL-3.0-or-later
//! Native desktop file I/O, symbol autoloading, and `rfd` dialog adapter for
//! [`lunarschem_ui_egui::PlatformRequest`] (ADR 0006).
//!
//! `rfd` lives strictly inside `apps/lunarschem-desktop` so `L0`–`L3` crates remain
//! 100% `wasm32`-clean and headlessly testable.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lunarschem_assistant::acp::AcpEvent;
use lunarschem_engine::FileStamp;
use lunarschem_sim::SimRequest;
use lunarschem_ui_egui::workspace::WorkspaceFileKind;
use lunarschem_ui_egui::{
    AppView, LunarSchemUi, NativeLibraryProvider, NetlistExportFormat, PlatformRequest, RecentKind,
    WaveFormat, XschemExport, builtin_samples, file_name_from_path, infer_export_format,
};

use crate::assistant_host::DesktopAssistantHost;
use crate::env_probe::{DesktopEnvProbeHost, DesktopProbeConfig};
use crate::python_host::DesktopPythonHost;
use crate::sim_host::DesktopSimHost;
use lunarschem_files::write_file;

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
    /// Results to load into a schematic's tab or overlay.
    fn pick_open_raw(&self) -> Option<PathBuf>;
    /// Waveform files, each for a tab of its own.
    fn pick_open_waveforms(&self) -> Vec<PathBuf> {
        self.pick_open_raw().into_iter().collect()
    }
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
    /// `.gds` or `.mag` layouts, each for a tab of its own.
    fn pick_open_layouts(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    /// A component model file (text or zip) to import.
    fn pick_open_model_file(&self) -> Option<PathBuf> {
        None
    }
    /// A folder to open as a workspace.
    fn pick_workspace_folder(&self) -> Option<PathBuf> {
        None
    }
    /// The folder that gets an exported design's own folder.
    fn pick_export_folder(&self, _default_dir: Option<&Path>) -> Option<PathBuf> {
        None
    }
    /// The program (or, for a folder tool, the folder) to use for `tool`.
    fn pick_tool_path(&self, _tool: lunarschem_toolpaths::Tool) -> Option<PathBuf> {
        None
    }
    /// Where to save a chat exported as Markdown.
    fn pick_save_markdown(&self, _suggested_name: &str) -> Option<PathBuf> {
        None
    }
    /// Open schematic/symbol starting in `default_dir` when set.
    fn pick_open_file_in(&self, _default_dir: Option<&Path>) -> Option<PathBuf> {
        self.pick_open_file()
    }
    /// Save schematic/symbol starting in `default_dir` when set.
    fn pick_save_file_in(
        &self,
        suggested_name: &str,
        is_symbol: bool,
        _default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        self.pick_save_file(suggested_name, is_symbol)
    }
    /// Export netlist starting in `default_dir` when set.
    fn pick_export_netlist_in(
        &self,
        format: NetlistExportFormat,
        suggested_name: &str,
        _default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        self.pick_export_netlist(format, suggested_name)
    }
    /// Open layouts starting in `default_dir` when set.
    fn pick_open_layouts_in(&self, _default_dir: Option<&Path>) -> Vec<PathBuf> {
        self.pick_open_layouts()
    }
    /// A GDSII file to take a cell from, starting in `default_dir` when set.
    fn pick_cell_file_in(&self, _default_dir: Option<&Path>) -> Option<PathBuf> {
        None
    }
    /// Where to save a layout, starting in `default_dir` when set.
    fn pick_save_layout_in(
        &self,
        _suggested_name: &str,
        _default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        None
    }
    /// Open HDL files starting in `default_dir` when set.
    fn pick_open_hdl_files_in(&self, _default_dir: Option<&Path>) -> Vec<PathBuf> {
        self.pick_open_hdl_files()
    }
    /// The parked request whose dialog has answered, to be handled again first
    /// (see [`deferred_dialogs`]).
    fn take_answered(&self) -> Option<PlatformRequest> {
        None
    }
    /// Whether the request handled now opened a dialog that has not answered yet. Its "no answer" is
    /// then no Cancel: the request comes back with the answer.
    fn is_waiting(&self) -> bool {
        false
    }
    /// Called after each request: parks `request` if it started a dialog.
    fn park_if_started(&self, _request: &PlatformRequest) {}
    /// Called after the batch: an answer nobody used is dropped.
    fn end_batch(&self) {}
}

/// Starts a dialog and waits for its answer (on the worker thread running it).
///
/// macOS looks up the app's windows while a dialog starts, which only the main thread may do.
/// The start goes through the main queue, so it runs between events and never inside an event
/// handler.
trait PickAndWait {
    fn wait_for_file(self) -> Option<PathBuf>;
    fn wait_for_files(self) -> Vec<PathBuf>;
    fn wait_for_folder(self) -> Option<PathBuf>;
    /// `suggested` is the name to start with. See [`save_name`] for the ending.
    fn wait_for_save(self, suggested: &str, endings: Endings) -> Option<PathBuf>;
}

impl PickAndWait for rfd::AsyncFileDialog {
    fn wait_for_file(self) -> Option<PathBuf> {
        path_of(start_and_wait(move || self.pick_file()))
    }

    fn wait_for_files(self) -> Vec<PathBuf> {
        start_and_wait(move || self.pick_files())
            .unwrap_or_default()
            .iter()
            .map(|h| h.path().to_path_buf())
            .collect()
    }

    fn wait_for_folder(self) -> Option<PathBuf> {
        path_of(start_and_wait(move || self.pick_folder()))
    }

    fn wait_for_save(self, suggested: &str, endings: Endings) -> Option<PathBuf> {
        let pick = |name: &str, folder: Option<&Path>| {
            let dialog = with_dir(self.clone().set_file_name(name), folder);
            path_of(start_and_wait(move || dialog.save_file()))
        };
        pick_with_ending(endings, suggested, pick, ask_to_replace)
    }
}

/// Whether the user lets the file at `path` be replaced.
fn ask_to_replace(path: &Path) -> bool {
    let mut name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if cfg!(target_os = "linux") {
        // The text is markup there.
        name = name.replace('&', "&amp;").replace('<', "&lt;");
    }
    let question = rfd::AsyncMessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Replace File")
        .set_description(format!("\"{name}\" is there already. Replace it?"))
        .set_buttons(rfd::MessageButtons::YesNo);
    start_and_wait(move || question.show()) == rfd::MessageDialogResult::Yes
}

fn path_of(picked: Option<rfd::FileHandle>) -> Option<PathBuf> {
    picked.map(|h| h.path().to_path_buf())
}

fn start_and_wait<F: std::future::Future + Send>(start: impl FnOnce() -> F + Send) -> F::Output {
    #[cfg(target_os = "macos")]
    let answer = dispatch2::run_on_main(move |_| start());
    #[cfg(not(target_os = "macos"))]
    let answer = start();
    pollster::block_on(answer)
}

fn waveform_dialog(title: &str) -> rfd::AsyncFileDialog {
    rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("Waveforms (.raw, .vcd, .fst)", &["raw", "vcd", "fst"])
        .add_filter("SPICE Raw Waveforms", &["raw"])
        .add_filter("Value Change Dump", &["vcd"])
        .add_filter("Fast Signal Trace", &["fst"])
}

fn with_dir(dialog: rfd::AsyncFileDialog, dir: Option<&Path>) -> rfd::AsyncFileDialog {
    match dir.filter(|d| d.is_dir()) {
        Some(d) => dialog.set_directory(d),
        None => dialog,
    }
}

/// Production desktop file-picker implementation backed by `rfd` (MIT).
///
/// Uses the asynchronous dialogs: on macOS they open as a sheet with a completion handler
/// instead of a modal panel that spins a nested event loop inside the event handler, which
/// aborted the app (issue #22). Each call blocks until the user answers, so it must run on a
/// worker thread; [`deferred_dialogs::DeferredDialogs`] does that.
pub(crate) struct NativeFileDialogs;

impl FileDialogProvider for NativeFileDialogs {
    fn pick_open_file(&self) -> Option<PathBuf> {
        self.pick_open_file_in(None)
    }

    fn pick_open_file_in(&self, default_dir: Option<&Path>) -> Option<PathBuf> {
        with_dir(
            rfd::AsyncFileDialog::new()
                .set_title("Open File")
                .add_filter(
                    "All LunarSchem files",
                    lunarschem_ui_egui::workspace::OPEN_EXTENSIONS,
                )
                .add_filter(
                    "Schematics & Symbols",
                    &["lsch", "lsym", "sch", "sym", "fsch", "fsym"],
                )
                .add_filter("LunarSchem Native", &["lsch", "lsym", "fsch", "fsym"])
                .add_filter("xschem ASCII", &["sch", "sym"]),
            default_dir,
        )
        .wait_for_file()
    }

    fn pick_library_folder(&self) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Import Symbol / PDK Library Folder")
            .wait_for_folder()
    }

    fn pick_save_file(&self, suggested_name: &str, is_symbol: bool) -> Option<PathBuf> {
        self.pick_save_file_in(suggested_name, is_symbol, None)
    }

    fn pick_save_file_in(
        &self,
        suggested_name: &str,
        is_symbol: bool,
        default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        let dialog = with_dir(
            rfd::AsyncFileDialog::new().set_title("Save As"),
            default_dir,
        );
        if is_symbol {
            dialog
                .add_filter("LunarSchem Symbol (*.lsym)", &["lsym"])
                .add_filter("xschem Symbol (*.sym)", &["sym"])
                .wait_for_save(suggested_name, Endings::only(&["lsym", "sym", "fsym"]))
        } else {
            dialog
                .add_filter("LunarSchem Schematic (*.lsch)", &["lsch"])
                .add_filter("xschem Schematic (*.sch)", &["sch"])
                .wait_for_save(suggested_name, Endings::only(&["lsch", "sch", "fsch"]))
        }
    }

    fn pick_export_netlist(
        &self,
        format: NetlistExportFormat,
        suggested_name: &str,
    ) -> Option<PathBuf> {
        self.pick_export_netlist_in(format, suggested_name, None)
    }

    fn pick_export_netlist_in(
        &self,
        format: NetlistExportFormat,
        suggested_name: &str,
        default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        let (title, filter_label, exts): (&str, &str, &'static [&'static str]) = match format {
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
        with_dir(
            rfd::AsyncFileDialog::new()
                .set_title(title)
                .add_filter(filter_label, exts),
            default_dir,
        )
        .wait_for_save(suggested_name, Endings::or_other(exts))
    }

    fn pick_open_raw(&self) -> Option<PathBuf> {
        waveform_dialog("Import Waveforms").wait_for_file()
    }

    fn pick_open_waveforms(&self) -> Vec<PathBuf> {
        waveform_dialog("Open Waveform Files").wait_for_files()
    }

    fn pick_save_raw(&self, suggested_name: &str) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Export SPICE .raw Waveforms")
            .add_filter("SPICE Raw Waveforms", &["raw"])
            .wait_for_save(suggested_name, Endings::only(&["raw"]))
    }

    fn pick_save_plot(&self, suggested_name: &str, mime: &str) -> Option<PathBuf> {
        let exts: &'static [&'static str] = if mime == "image/svg+xml" {
            &["svg"]
        } else {
            &["png"]
        };
        rfd::AsyncFileDialog::new()
            .set_title("Export Waveform Plot")
            .add_filter("Waveform Image", exts)
            .wait_for_save(suggested_name, Endings::only(exts))
    }

    fn pick_open_script_file(&self) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Run Lua or Tcl Script")
            .add_filter("Lua / Tcl Scripts", &["lua", "tcl"])
            .wait_for_file()
    }

    fn pick_open_python_script(&self) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Run Python Script")
            .add_filter("Python Scripts", &["py"])
            .wait_for_file()
    }

    fn pick_open_hdl_files(&self) -> Vec<PathBuf> {
        self.pick_open_hdl_files_in(None)
    }

    fn pick_open_hdl_files_in(&self, default_dir: Option<&Path>) -> Vec<PathBuf> {
        with_dir(
            rfd::AsyncFileDialog::new()
                .set_title("Open Verilog or VHDL")
                .add_filter("Verilog and VHDL", HDL_EXTENSIONS),
            default_dir,
        )
        .wait_for_files()
    }

    fn pick_save_hdl(&self, suggested_name: &str) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Save Verilog or VHDL")
            .add_filter("Verilog and VHDL", HDL_EXTENSIONS)
            .wait_for_save(suggested_name, Endings::or_other(HDL_EXTENSIONS))
    }

    fn pick_open_layouts(&self) -> Vec<PathBuf> {
        self.pick_open_layouts_in(None)
    }

    fn pick_open_layouts_in(&self, default_dir: Option<&Path>) -> Vec<PathBuf> {
        with_dir(
            rfd::AsyncFileDialog::new()
                .set_title("Open Layouts")
                .add_filter(
                    "Layouts",
                    &["gds", "gds2", "gdsii", "gz", "mag", "def", "lef", "tlef"],
                ),
            default_dir,
        )
        .wait_for_files()
    }

    fn pick_cell_file_in(&self, default_dir: Option<&Path>) -> Option<PathBuf> {
        with_dir(
            rfd::AsyncFileDialog::new()
                .set_title("Place a Cell From")
                .add_filter("GDSII layouts", &["gds", "gds2", "gdsii", "gz"]),
            default_dir,
        )
        .wait_for_file()
    }

    fn pick_save_layout_in(
        &self,
        suggested_name: &str,
        default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        with_dir(
            rfd::AsyncFileDialog::new()
                .set_title("Save Layout")
                .add_filter("GDSII layout", &["gds"])
                .add_filter("Packed GDSII layout", &["gz"]),
            default_dir,
        )
        .wait_for_save(
            suggested_name,
            Endings::only(&["gds", "gds2", "gdsii", "gz"]),
        )
    }

    fn pick_open_model_file(&self) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Import Model File")
            .add_filter("Model files", lunarschem_ui_egui::MODEL_FILE_EXTENSIONS)
            .add_filter("All files", &["*"])
            .wait_for_file()
    }

    fn pick_workspace_folder(&self) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Open Workspace Folder")
            .wait_for_folder()
    }

    fn pick_export_folder(&self, default_dir: Option<&Path>) -> Option<PathBuf> {
        let mut dialog =
            rfd::AsyncFileDialog::new().set_title("Choose a folder for the xschem files");
        if let Some(dir) = default_dir {
            dialog = dialog.set_directory(dir);
        }
        dialog.wait_for_folder()
    }

    fn pick_tool_path(&self, tool: lunarschem_toolpaths::Tool) -> Option<PathBuf> {
        let dialog = rfd::AsyncFileDialog::new().set_title(format!("Choose {}", tool.label()));
        match tool.kind() {
            lunarschem_toolpaths::ToolKind::Folder => dialog.wait_for_folder(),
            lunarschem_toolpaths::ToolKind::Program => dialog.wait_for_file(),
        }
    }

    fn pick_save_markdown(&self, suggested_name: &str) -> Option<PathBuf> {
        rfd::AsyncFileDialog::new()
            .set_title("Export Chat")
            .add_filter("Markdown", &["md"])
            .wait_for_save(suggested_name, Endings::or_other(&["md"]))
    }
}

/// Files the Digital panel opens.
const HDL_EXTENSIONS: &[&str] = &["v", "sv", "vh", "svh", "vhd", "vhdl", "py"];

pub(crate) mod deferred_dialogs;
mod design_files;
pub(crate) mod hdl_files;
pub(crate) mod history_store;
pub(crate) mod model_files;
pub(crate) mod recovery;
mod save_name;
pub(crate) mod workspace_files;
pub(crate) mod workspace_watch;
use design_files::{DesignSave, design_search_dirs, read_bounded_bytes, save_design};
pub(crate) use design_files::{
    PartsLoaded, autoload_referenced_symbols, autoload_subcircuit_sheets, read_bounded_utf8,
};
use lunarschem_files::AssetSearch;
use save_name::{Endings, pick_with_ending};

/// Choose the starting folder for file Open/Save dialogs from the active file or workspace.
pub(crate) fn workspace_default_dir(ui: &LunarSchemUi, for_save: bool) -> Option<PathBuf> {
    if let Some(src) = ui.source_path.as_deref()
        && let Some(parent) = Path::new(src).parent()
        && parent.is_dir()
    {
        return Some(parent.to_path_buf());
    }
    let root = ui.workspace_ui.root.as_deref().map(Path::new)?;
    if !root.is_dir() {
        return None;
    }
    if for_save {
        let designs = root.join("designs");
        if designs.is_dir() {
            return Some(designs);
        }
        if let Some(ws) = ui.session.workspace() {
            for rel in &ws.merged.libraries.search_paths {
                let candidate = root.join(rel);
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
    }
    Some(root.to_path_buf())
}

/// The tab holding the file at `path`, however either path is spelled.
fn find_open_file(ui: &LunarSchemUi, path: &Path) -> Option<usize> {
    let target = lunarschem_files::real_path(path).ok();
    ui.find_open_path(&path.to_string_lossy()).or_else(|| {
        let target = target?;
        ui.tab_summaries()
            .into_iter()
            .find(|tab| {
                tab.source_path
                    .as_deref()
                    .is_some_and(|p| lunarschem_files::real_path(p).is_ok_and(|c| c == target))
            })
            .map(|tab| tab.index)
    })
}

/// Open `path` into either the active tab (`open_in_new_tab == false`) or a new tab
/// (`open_in_new_tab == true`), recording `source_path` and autoloading sibling symbols.
pub(crate) fn load_file_into_ui(
    ui: &mut LunarSchemUi,
    path: &Path,
    lib_dirs: &[PathBuf],
    open_in_new_tab: bool,
) -> Result<(), String> {
    // An open file is not read again: that would drop its unsaved edits.
    if open_in_new_tab && let Some(index) = find_open_file(ui, path) {
        ui.reveal_tab(index);
        return Ok(());
    }
    // Looked at first: a change while it is read is then noticed when it is saved.
    let on_disk = FileStamp::of(path);
    let text = read_bounded_utf8(path)?;
    load_design_text(ui, path, &text, on_disk, lib_dirs, open_in_new_tab)?;
    // Its kept history is asked for against this exact text (ADR 0035).
    ui.note_file_opened(&text);
    Ok(())
}

/// Open `text` as the design at `path`: in a new tab or the active one, with the
/// symbols, subcircuits and project settings found around `path`. `on_disk` is what
/// the file was when the work on `text` began.
pub(crate) fn load_design_text(
    ui: &mut LunarSchemUi,
    path: &Path,
    text: &str,
    on_disk: Option<FileStamp>,
    lib_dirs: &[PathBuf],
    open_in_new_tab: bool,
) -> Result<(), String> {
    let doc_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("design.sch");
    let source_path = path.to_string_lossy().into_owned();

    if open_in_new_tab {
        let _ = ui.open_document(doc_name, text, Some(source_path.clone()))?;
    } else {
        ui.load_document_text(doc_name, text)?;
        ui.set_active_source_path(Some(source_path.clone()));
    }
    ui.session.sheet_sources.clear();
    ui.session.known_files.clear();
    ui.note_file(ui.active_tab_id(), &source_path, on_disk);
    load_around(ui, path, lib_dirs)
}

/// Open `text`, unsaved work on the design at `path`, as a design of its own called `title`: the file
/// is open already, with other changes.
fn load_design_copy(
    ui: &mut LunarSchemUi,
    path: &Path,
    title: &str,
    text: &str,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    let _ = ui.open_document(title, text, None)?;
    load_around(ui, path, lib_dirs)
}

/// Load what the design in front refers to from around `path`.
fn load_around(ui: &mut LunarSchemUi, path: &Path, lib_dirs: &[PathBuf]) -> Result<(), String> {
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
    let mut loaded = BTreeSet::new();
    autoload_referenced_symbols(ui, &search_dirs, &mut loaded)?;
    autoload_subcircuit_sheets(ui, &search_dirs, &mut loaded)?;
    ui.cache_active_recent_preview();
    ui.view = AppView::Workspace;
    ui.fit_to_view();
    Ok(())
}

fn save_layout(
    ui: &mut LunarSchemUi,
    tab_id: u64,
    save_id: u64,
    path: &Path,
) -> Result<(), String> {
    let bytes = ui.layout_to_write(tab_id, save_id, &path.to_string_lossy())?;
    write_output_file(path, &bytes)?;
    // As the layout reader names the file, so that opening it again finds this tab.
    let full = lunarschem_files::real_path(path).unwrap_or_else(|_| path.to_path_buf());
    ui.finish_layout_save(tab_id, save_id, &full.to_string_lossy());
    workspace_files::refresh_if_inside_workspace(ui, path);
    Ok(())
}

/// Replace the file at `path`, leaving the old one if that fails.
fn write_output_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_file(path, bytes).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

/// Write `export` into a folder of its own in `parent`, never over files that are there.
fn write_xschem_export(
    ui: &mut LunarSchemUi,
    parent: &Path,
    export: &XschemExport,
) -> Result<(), String> {
    let base = export.folder();
    let mut dir = parent.join(&base);
    let mut n = 2;
    loop {
        match std::fs::create_dir(&dir) {
            Ok(()) => break,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => {
                dir = parent.join(format!("{base}_{n}"));
                n += 1;
            }
            Err(e) => return Err(format!("failed to create {}: {e}", dir.display())),
        }
    }
    for (name, text) in &export.files {
        write_output_file(&dir.join(name), text.as_bytes())?;
    }
    ui.finish_xschem_export(export, &dir.display().to_string());
    Ok(())
}

/// Drain and fulfill all queued [`PlatformRequest`] intents from `ui`.
///
/// Returns `Some(error_message)` if any I/O operation failed.
#[cfg(test)]
pub(crate) fn process_platform_requests(
    ui: &mut LunarSchemUi,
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
    ui: &mut LunarSchemUi,
    lib_dirs: &mut Vec<PathBuf>,
    dialogs: &dyn FileDialogProvider,
    assistant_host: &mut DesktopAssistantHost,
    sim_host: &DesktopSimHost,
    python_host: &DesktopPythonHost,
    env_probe: Option<&DesktopEnvProbeHost>,
    prefs_path: Option<&Path>,
    control_discovery: Option<&Path>,
) -> Option<String> {
    let mut requests: Vec<PlatformRequest> = dialogs.take_answered().into_iter().collect();
    requests.extend(ui.drain_platform_requests());
    let mut last_err: Option<String> = None;

    for req in requests {
        let parked = req.clone();
        let outcome = match req {
            PlatformRequest::OpenFileDialog => {
                let dir = workspace_default_dir(ui, false);
                match dialogs.pick_open_file_in(dir.as_deref()) {
                    Some(path) => open_any_file(ui, &path, lib_dirs),
                    None => Ok(()),
                }
            }
            PlatformRequest::ImportLibraryFolder => match dialogs.pick_library_folder() {
                Some(dir) => {
                    if !lib_dirs.contains(&dir) {
                        lib_dirs.push(dir);
                    }
                    let mut dirs = lib_dirs.clone();
                    dirs.extend(crate::hosts::pdk_pack_host::detect_installed_packs(
                        ui, prefs_path,
                    ));
                    let provider = Arc::new(NativeLibraryProvider::discover(&dirs));
                    ui.set_library_provider(Some(provider));
                    ui.component_picker.invalidate_cache();
                    Ok(())
                }
                None => Ok(()),
            },
            PlatformRequest::OpenRecent { id } => {
                let candidate = Path::new(&id);
                let kind = RecentKind::of(&id);
                if candidate.is_file() && !kind.is_document() {
                    open_any_file(ui, candidate, lib_dirs)
                } else if candidate.is_file() {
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
                replace,
                ..
            } => save_design(
                ui,
                &DesignSave {
                    tab_id,
                    save_id,
                    path: Path::new(&path),
                    picked: false,
                    replace,
                },
                &text,
                &sheets,
            ),
            PlatformRequest::SaveFileAsDialog {
                save_id,
                tab_id,
                suggested_name,
                is_symbol,
                sheets,
            } => {
                let dir = workspace_default_dir(ui, true);
                match dialogs.pick_save_file_in(&suggested_name, is_symbol, dir.as_deref()) {
                    Some(path) => {
                        let format = infer_export_format(&path.to_string_lossy());
                        match ui.export_tab_text(tab_id, format) {
                            Ok(text) => save_design(
                                ui,
                                &DesignSave {
                                    tab_id,
                                    save_id,
                                    path: &path,
                                    picked: true,
                                    replace: false,
                                },
                                &text,
                                &sheets,
                            ),
                            Err(err) => {
                                ui.abandon_save(tab_id, save_id);
                                Err(err)
                            }
                        }
                    }
                    None => {
                        if !dialogs.is_waiting() {
                            ui.abandon_save(tab_id, save_id);
                        }
                        Ok(())
                    }
                }
            }
            PlatformRequest::ExportNetlistDialog {
                format,
                suggested_name,
                content,
            } => {
                let dir = workspace_default_dir(ui, true);
                match dialogs.pick_export_netlist_in(format, &suggested_name, dir.as_deref()) {
                    Some(path) => write_output_file(&path, content.as_bytes()),
                    None => Ok(()),
                }
            }
            // Only browsers offer these.
            PlatformRequest::DownloadCopy { .. } | PlatformRequest::DeleteStoredDesign { .. } => {
                Ok(())
            }
            PlatformRequest::ExportXschem(export) => {
                match dialogs.pick_export_folder(workspace_default_dir(ui, true).as_deref()) {
                    Some(parent) => write_xschem_export(ui, &parent, &export),
                    None => Ok(()),
                }
            }
            PlatformRequest::AssistantHttp {
                request_id,
                request,
            } => {
                if let Err(err) = assistant_host.dispatch_http(request_id, request) {
                    ui.handle_assistant_http_response(request_id, Err(err));
                }
                Ok(())
            }
            PlatformRequest::AssistantRun { request_id, run } => {
                if let Some(run) = run.take() {
                    assistant_host.start_run(request_id, run);
                }
                Ok(())
            }
            PlatformRequest::AssistantRunStop => {
                assistant_host.stop_runs();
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
            PlatformRequest::AssistantAgentFormAnswer { request_key, reply } => {
                assistant_host.agent_form_answer(&request_key, &reply);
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
                    Err(err) => ui.set_assistant_secret_failed(&slot, err),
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
            PlatformRequest::RunLayoutFlow { run_id, request } => {
                sim_host.layout_flow.dispatch(run_id, *request);
                Ok(())
            }
            PlatformRequest::CancelLayoutFlow { run_id } => {
                sim_host.layout_flow.cancel(run_id);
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
                let dir = workspace_default_dir(ui, false);
                let paths: Vec<String> = dialogs
                    .pick_open_layouts_in(dir.as_deref())
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect();
                if !paths.is_empty() {
                    ui.open_picked_layouts(&paths);
                }
                Ok(())
            }
            PlatformRequest::OpenCellFileDialog { tab_id } => {
                let dir = workspace_default_dir(ui, false);
                if let Some(path) = dialogs.pick_cell_file_in(dir.as_deref()) {
                    ui.pick_cell_file(tab_id, &path.to_string_lossy());
                }
                Ok(())
            }
            PlatformRequest::ReadCells { tab_id, read } => {
                sim_host.layout.read_cells(tab_id, read);
                Ok(())
            }
            PlatformRequest::SaveLayout {
                save_id,
                tab_id,
                path,
                suggested_name,
            } => {
                let path = path.map(PathBuf::from).or_else(|| {
                    let dir = workspace_default_dir(ui, true);
                    dialogs.pick_save_layout_in(&suggested_name, dir.as_deref())
                });
                let written = path.map(|path| save_layout(ui, tab_id, save_id, &path));
                if !matches!(written, Some(Ok(()))) && !dialogs.is_waiting() {
                    ui.abandon_layout_save(tab_id, save_id);
                }
                written.unwrap_or(Ok(()))
            }
            PlatformRequest::OpenWaveformsDialog => {
                open_files(ui, &dialogs.pick_open_waveforms(), lib_dirs);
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
                let dir = workspace_default_dir(ui, false);
                hdl_files::open_picked(ui, &dialogs.pick_open_hdl_files_in(dir.as_deref()))
            }
            PlatformRequest::LoadHdlProject {
                dir,
                sources,
                include_dirs,
            } => hdl_files::load_project(ui, Path::new(&dir), &sources, &include_dirs),
            PlatformRequest::SaveSource {
                save_id,
                tab_id,
                path,
                suggested_name,
                text,
            } => {
                let path = path
                    .map(PathBuf::from)
                    .or_else(|| dialogs.pick_save_hdl(&suggested_name));
                let written =
                    path.map(|path| hdl_files::save_source(ui, tab_id, save_id, &path, &text));
                if !matches!(written, Some(Ok(()))) && !dialogs.is_waiting() {
                    ui.abandon_source_save(tab_id, save_id);
                }
                written.unwrap_or(Ok(()))
            }
            PlatformRequest::SaveBlockSymbol {
                name,
                disk_path,
                text,
            } => {
                // A file that is there already is only written over when the user picks it.
                let path = disk_path
                    .map(PathBuf::from)
                    .filter(|path| !path.exists())
                    .or_else(|| {
                        let dir = workspace_default_dir(ui, true);
                        dialogs.pick_save_file_in(&name, true, dir.as_deref())
                    });
                path.map_or(Ok(()), |path| write_output_file(&path, text.as_bytes()))
            }
            PlatformRequest::TestSimBridge { .. } => Ok(()),
            PlatformRequest::ImportRawFile { tab_id, append } => match dialogs.pick_open_raw() {
                Some(path) => load_wave_file(ui, tab_id, &path, append),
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
            PlatformRequest::LinkCommandLine => {
                sim_host.command_line.link();
                Ok(())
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
            PlatformRequest::AddWorkspaceFolderDialog => match dialogs.pick_workspace_folder() {
                Some(dir) => workspace_files::add_workspace_folder(ui, &dir),
                None => Ok(()),
            },
            PlatformRequest::OpenWorkspaceInNewWindow { root } => {
                let target = match root {
                    Some(r) => Some(PathBuf::from(r)),
                    None => dialogs.pick_workspace_folder(),
                };
                match target {
                    Some(dir) => workspace_files::ops::open_workspace_in_new_window(&dir),
                    None => Ok(()),
                }
            }
            PlatformRequest::PickNewWorkspaceParentDir => {
                if let Some(dir) = dialogs.pick_workspace_folder() {
                    ui.set_new_workspace_parent_dir(dir.to_string_lossy().into_owned());
                }
                Ok(())
            }
            PlatformRequest::CreateNewWorkspace {
                parent_dir,
                starter,
                init_git,
            } => {
                let parent = match parent_dir.filter(|s| !s.trim().is_empty()) {
                    Some(p) => Some(PathBuf::from(p)),
                    None => dialogs.pick_workspace_folder(),
                };
                match parent {
                    Some(dir) => {
                        let created = workspace_files::ops::create_new_workspace(
                            ui, &dir, starter, init_git, lib_dirs,
                        );
                        ui.finish_new_workspace(created)
                    }
                    None => Ok(()),
                }
            }
            PlatformRequest::InitWorkspace { root, yaml } => {
                workspace_files::ops::init_workspace(ui, &root, yaml)
            }
            PlatformRequest::RefreshWorkspaceFiles { root } => {
                workspace_files::refresh_workspace_files(ui, root.as_deref());
                Ok(())
            }
            PlatformRequest::CreateWorkspaceFile {
                root,
                rel_path,
                kind,
            } => workspace_files::ops::create_workspace_file(ui, &root, &rel_path, kind, lib_dirs),
            PlatformRequest::CreateWorkspaceDir { root, rel_path } => {
                workspace_files::ops::create_workspace_dir(ui, &root, &rel_path)
            }
            PlatformRequest::RenameWorkspaceEntry {
                root,
                old_rel,
                new_rel,
            } => workspace_files::ops::rename_workspace_entry(ui, &root, &old_rel, &new_rel),
            PlatformRequest::DuplicateWorkspaceFile {
                root,
                src_rel,
                dst_rel,
            } => workspace_files::ops::duplicate_workspace_file(ui, &root, &src_rel, &dst_rel),
            PlatformRequest::DeleteWorkspaceEntry {
                root,
                rel_path,
                is_dir,
            } => workspace_files::ops::delete_workspace_entry(ui, &root, &rel_path, is_dir),
            PlatformRequest::OpenWorkspaceFile { root, rel_path } => {
                workspace_files::ops::open_workspace_file(ui, &root, &rel_path, lib_dirs)
            }
            PlatformRequest::WorkspaceClean { root } => {
                workspace_files::ops::clean_workspace(ui, &root)
            }
            PlatformRequest::WorkspaceWriteLock { root } => {
                workspace_files::ops::write_lock_file(ui, &root)
            }
            PlatformRequest::RevealInFileManager { path } => {
                workspace_files::ops::reveal_in_file_manager(Path::new(&path))
            }
            PlatformRequest::OpenInTerminal { dir } => {
                workspace_files::ops::open_in_terminal(Path::new(&dir))
            }
            PlatformRequest::BrowseWorkspaceFolderSetting { root, key, local } => {
                match dialogs.pick_library_folder() {
                    Some(dir) => workspace_files::ops::browse_workspace_folder_setting(
                        ui, &root, &key, local, &dir,
                    ),
                    None => Ok(()),
                }
            }
            PlatformRequest::InstallPdkPack { pack_id } => {
                sim_host
                    .pdk_packs
                    .install(pack_id, prefs_path.map(Path::to_path_buf));
                Ok(())
            }
            PlatformRequest::RemovePdkPack { pack_id } => {
                sim_host
                    .pdk_packs
                    .remove(&pack_id, ui, prefs_path, lib_dirs);
                Ok(())
            }
            // Only the browser keeps imported libraries itself.
            PlatformRequest::RemoveLibrary { .. } => Ok(()),
            PlatformRequest::KeepHistory { path, history } => {
                match prefs_path.and_then(history_store::store_dir) {
                    Some(dir) => history_store::keep(&dir, &path, history.as_ref()),
                    None => Ok(()),
                }
            }
            PlatformRequest::LoadKeptHistory { tab_id, path } => {
                if let Some(dir) = prefs_path.and_then(history_store::store_dir) {
                    history_store::deliver(ui, &dir, tab_id, &path);
                }
                Ok(())
            }
            PlatformRequest::ForgetKeptHistories => {
                match prefs_path.and_then(history_store::store_dir) {
                    Some(dir) => history_store::forget_all(&dir).map(|count| {
                        ui.note_kept_histories_forgotten(count);
                    }),
                    None => Ok(()),
                }
            }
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
        dialogs.park_if_started(&parked);
        if let Err(err) = outcome {
            last_err = Some(err);
        }
    }
    dialogs.end_batch();

    last_err
}

#[cfg(test)]
mod tests;

/// Open `path` by what it is: a layout or a waveform file in a tab of its own, Verilog and VHDL in
/// Digital Sources, a model in the import dialog, a script in the console, anything else as a
/// design.
pub(crate) fn open_any_file(
    ui: &mut LunarSchemUi,
    path: &Path,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    let shown = path.to_string_lossy();
    match WorkspaceFileKind::classify(&shown) {
        WorkspaceFileKind::Layout => {
            ui.open_layout_path(&shown);
            Ok(())
        }
        WorkspaceFileKind::Waveform => {
            let name = file_name_from_path(&shown);
            ui.open_waveform_file(name, Some(&shown), |ui, tab| {
                load_wave_file(ui, tab, path, false)
            })
        }
        WorkspaceFileKind::Hdl => hdl_files::open_picked(ui, &[path.to_path_buf()]),
        WorkspaceFileKind::Model => model_files::open_picked(ui, path),
        WorkspaceFileKind::Script => workspace_files::ops::open_script(ui, path),
        _ => load_file_into_ui(ui, path, lib_dirs, true),
    }
}

/// Open several files, designs first, so that a layout finds the schematic it belongs to. One that
/// fails does not keep the others from opening.
pub(crate) fn open_files(ui: &mut LunarSchemUi, paths: &[PathBuf], lib_dirs: &[PathBuf]) {
    let kind = |path: &PathBuf| WorkspaceFileKind::classify(&path.to_string_lossy());
    let (designs, others): (Vec<&PathBuf>, Vec<&PathBuf>) =
        paths.iter().partition(|path| kind(path).is_design());
    let mut failed = Vec::new();
    for path in designs.into_iter().chain(others) {
        if let Err(e) = open_any_file(ui, path, lib_dirs) {
            failed.push(e);
        }
    }
    for error in failed {
        ui.report_error(error);
    }
}

/// Load a waveform file into tab `tab_id` and list it under the Start page's recent files.
/// VCD and FST files are read whole by `wave.load`; `.raw` files are streamed.
fn load_wave_file(
    ui: &mut LunarSchemUi,
    tab_id: u64,
    path: &Path,
    append: bool,
) -> Result<(), String> {
    let shown = path.to_string_lossy();
    let name = file_name_from_path(&shown).to_owned();
    if matches!(
        WaveFormat::from_file_name(&shown),
        Some(WaveFormat::Vcd | WaveFormat::Fst)
    ) {
        ui.deliver_wave_path_to(tab_id, &shown, append);
    } else {
        let file =
            File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
        let reader = BufReader::with_capacity(64 * 1024, file);
        ui.deliver_raw_stream_to(tab_id, &name, reader, append, None);
    }
    ui.record_recent(shown.as_ref(), name);
    Ok(())
}
