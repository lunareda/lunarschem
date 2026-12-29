// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-document workspace tabs (`WorkspaceTab`) and platform-agnostic file I/O
//! intent queue (`PlatformRequest`) for [`LunarSchemUi`] (ADR 0006).
//!
//! Keeping file dialogs, filesystem reads/writes, assistant HTTP transport, and
//! secret storage behind [`PlatformRequest`] lets `L4 lunarschem-ui-egui` stay
//! 100% `wasm32`-clean and headlessly testable while host runners supply native or
//! browser implementations.

use std::mem;

use lunarschem_assistant::chats::ChatStoreRequest;
use lunarschem_assistant::{HttpRequest, SecretString};
use lunarschem_core::{Document, Symbol, SymbolResolver};
use lunarschem_engine::{EntryId, Session};
use lunarschem_hdl::HdlRequest;
use lunarschem_render::Camera2d;
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::saving::{SheetFile, register_sheet};
use crate::app::types::{
    AppView, CosimPlan, NetlistExportFormat, NetlistPreviewState, UiConnectivityCache, UiNetDetails,
};
use crate::app::xschem_export::XschemExport;
use crate::components::panel::PanelLayout;
use crate::home::samples::builtin_samples;
use crate::sim::panel::SimUiState;
use crate::waveform::state::WaveformUiState;
use crate::workspace::NewFileKind;

/// Platform-agnostic file I/O intent emitted by [`LunarSchemUi`] and drained by the host runner
/// (`apps/lunarschem-desktop` via `rfd` + `std::fs`, or `apps/lunarschem-web` via browser APIs).
#[derive(Debug, Clone, PartialEq)]
pub enum PlatformRequest {
    /// Prompt the user to pick a `.sch`, `.sym`, `.lsch`, or `.lsym` file to open in a tab.
    OpenFileDialog,
    /// Prompt the user to pick a symbol / PDK folder (or bundle) to import into the library.
    ImportLibraryFolder,
    /// Re-open a document previously recorded in the Start/Home page `Recent` list.
    OpenRecent { id: String },
    /// Save `tab_id` directly to its known `path` with the serialized top sheet `text`,
    /// and each edited subcircuit sheet in `sheets` to its own file.
    ///
    /// The host answers this and [`Self::SaveFileAsDialog`] with
    /// [`LunarSchemUi::finish_save`] or [`LunarSchemUi::abandon_save`], and
    /// reports it written only once every file in it is. Before it writes over a file that
    /// another program changed, it answers with [`LunarSchemUi::ask_to_replace`] instead;
    /// `replace` is set once the user agreed.
    SaveFile {
        save_id: u64,
        tab_id: u64,
        path: String,
        format: String,
        text: String,
        sheets: Vec<SheetFile>,
        replace: bool,
    },
    /// Prompt the user for a destination path for `tab_id`; the host resolves the format from
    /// the chosen extension and calls [`LunarSchemUi::export_tab_text`] before writing. Each
    /// edited subcircuit sheet in `sheets` is saved to its own file, as for [`Self::SaveFile`].
    SaveFileAsDialog {
        save_id: u64,
        tab_id: u64,
        suggested_name: String,
        is_symbol: bool,
        sheets: Vec<SheetFile>,
    },
    /// Prompt the user for a destination path and write the generated netlist (`SPICE`, `Verilog`, or `VHDL`).
    ExportNetlistDialog {
        format: NetlistExportFormat,
        suggested_name: String,
        content: String,
    },
    /// Write a design in xschem's format to a new folder the user chooses, or hand it over as a zip.
    ExportXschem(XschemExport),
    /// Dispatch an outgoing BYOA assistant HTTP POST request on a background worker / browser `fetch`.
    AssistantHttp {
        request_id: u64,
        request: HttpRequest,
    },
    /// Run a program that the built-in assistant started, such as a simulation, on a worker. The host
    /// takes the run out of `run` and answers with [`LunarSchemUi::handle_assistant_run`].
    AssistantRun {
        request_id: u64,
        run: crate::assistant::runs::PreparedRun,
    },
    /// End the program started with [`Self::AssistantRun`]: the user stopped the assistant.
    AssistantRunStop,
    /// Load a stored assistant API key from the host's [`lunarschem_assistant::SecretStore`].
    AssistantSecretLoad { slot: String },
    /// Persist an assistant API key into the host's [`lunarschem_assistant::SecretStore`].
    AssistantSecretSave { slot: String, secret: SecretString },
    /// Remove an assistant API key from the host's [`lunarschem_assistant::SecretStore`].
    AssistantSecretDelete { slot: String },
    /// Look for local model runners (one `GET` each on `127.0.0.1`) and coding
    /// assistant programs, then answer with
    /// [`LunarSchemUi::handle_local_detection`](crate::LunarSchemUi::handle_local_detection).
    /// Nothing is started or installed.
    AssistantDetectLocal { request_id: u64 },
    /// Start a found coding assistant over the Agent Client Protocol, working
    /// in `working_dir` (the open schematic's folder, if any). Desktop only.
    /// What it sends back reaches
    /// [`LunarSchemUi::handle_agent_events`](crate::LunarSchemUi::handle_agent_events).
    AssistantAgentStart {
        assistant_id: String,
        working_dir: Option<String>,
    },
    /// Send a prompt to the running coding assistant.
    AssistantAgentPrompt { text: String },
    /// Ask the running coding assistant to use `model_id`, one of the models
    /// it offered. Before its session is open the host remembers the pick and
    /// applies it once the session opens. Desktop only.
    AssistantAgentSetModel { model_id: String },
    /// Stop the coding assistant's current answer.
    AssistantAgentCancel,
    /// Answer the coding assistant's permission question; `None` refuses.
    AssistantAgentPermission {
        request_key: String,
        option_id: Option<String>,
    },
    /// Answer the coding assistant's form question (`elicitation/create`).
    AssistantAgentFormAnswer {
        request_key: String,
        reply: lunarschem_assistant::acp::FormReply,
    },
    /// End the coding assistant session and stop its process.
    AssistantAgentStop,
    /// Save, list, read or delete saved AI chats. The host answers a list with
    /// [`LunarSchemUi::deliver_chat_list`], a read with
    /// [`LunarSchemUi::deliver_saved_chat`] and a failure with
    /// [`LunarSchemUi::chat_store_failed`].
    ChatStore(ChatStoreRequest),
    /// Save or download a saved chat exported as Markdown.
    ExportChatMarkdown {
        suggested_name: String,
        text: String,
    },
    /// Run a prepared SPICE deck asynchronously on the host's `ngspice` backend.
    RunSimulation {
        run_id: u64,
        tab_id: u64,
        deck: String,
        timeout_ms: u64,
        working_dir: Option<String>,
        spiceinit: Option<String>,
        spiceinit_wasm: Option<String>,
        /// Digital blocks to build first, when the deck has any.
        cosim: Option<Box<CosimPlan>>,
    },
    /// Cancel an in-flight asynchronous simulation run.
    /// With `keep`, everything the run had computed is wanted, by
    /// [`LunarSchemUi::deliver_stopped_results`].
    CancelSimulation { run_id: u64, keep: bool },
    /// Probe `GET <url>/health` on a local `lunarschem-cli sim-bridge` instance (Web only).
    TestSimBridge { url: String },
    /// Prompt the user to import an external waveform file: SPICE `.raw`, VCD or FST
    /// (`append = true` overlays onto existing plots).
    ///
    /// The host answers with [`LunarSchemUi::deliver_raw_import_to`],
    /// [`LunarSchemUi::deliver_raw_stream_to`] or [`LunarSchemUi::deliver_wave_path_to`],
    /// naming `tab_id`.
    ImportRawFile { tab_id: u64, append: bool },
    /// Save or download raw `.raw` waveform bytes.
    ExportRawFile {
        suggested_name: String,
        bytes: Vec<u8>,
    },
    /// Hand out a copy of a design, or of a design and its sheets as a zip. Only browsers are asked.
    DownloadCopy { name: String, bytes: Vec<u8> },
    /// Delete the design `id` from the browser's storage. The host answers with
    /// [`LunarSchemUi::stored_design_deleted`]. Only browsers are asked.
    DeleteStoredDesign { id: String },
    /// Save or download an exported SVG or PNG waveform plot image.
    ExportPlotImage {
        suggested_name: String,
        mime: String,
        bytes: Vec<u8>,
    },
    /// Prompt the user to pick a `.lua` or `.tcl` script to load into the Script Console
    /// and execute immediately via `script.eval` (Desktop + Web).
    OpenScriptFileDialog,
    /// Run a user-selected local `.py` script on Desktop against the live control channel.
    ///
    /// Explicit user action only — never exposed to AI/MCP commands and unsupported on Web.
    RunPythonScript {
        run_id: u64,
        path: Option<String>,
        timeout_ms: u64,
    },
    /// Cancel an in-flight Desktop `.py` script subprocess.
    CancelPythonScript { run_id: u64 },
    /// Ask the host to refresh live environment/toolchain telemetry (non-blocking).
    /// The host first applies [`crate::app::workspace_ui::WorkspaceUi::tool_overrides`].
    RefreshEnvironmentStatus,
    /// Prompt for a folder and open it as the window's workspace. The host answers with
    /// [`LunarSchemUi::workspace_opened`].
    OpenWorkspaceDialog,
    /// Open the folder `root` as the window's workspace (Recent workspaces).
    OpenWorkspace { root: String },
    /// Prompt for the program or folder to use for the tool named `tool` (a
    /// [`lunarschem_toolpaths::Tool`] key). The host answers with
    /// [`LunarSchemUi::set_tool_override`].
    BrowseToolPath { tool: String },
    /// Make `lunarschem-cli` run from any terminal (desktop only).
    LinkCommandLine,
    /// Write `key = value` (or remove `key` when `value` is `None`) into the open
    /// workspace's shared or local file, then reopen it.
    SaveWorkspaceSetting {
        root: String,
        key: String,
        value: Option<String>,
        local: bool,
    },
    /// Search inside the workspace's files for `query`; answered with
    /// [`LunarSchemUi::set_workspace_search`].
    SearchWorkspace { root: String, query: String },
    /// Remember which of the workspace's files were open, in its local file.
    SaveWorkspaceSession {
        root: String,
        state: lunarschem_script::SessionState,
    },
    /// Check (`lint`) or run Verilog or VHDL with the host's digital simulators, for the
    /// Digital panel. The host answers with [`LunarSchemUi::deliver_hdl_result`].
    RunHdl {
        run_id: u64,
        tab_id: u64,
        lint: bool,
        request: Box<HdlRequest>,
    },
    /// Stop a check or run started with [`Self::RunHdl`].
    CancelHdl { run_id: u64 },
    /// Make a layout from Verilog on a thread of its own. The host answers with
    /// [`LunarSchemUi::deliver_layout_flow`], and tells how far it is with
    /// [`LunarSchemUi::deliver_layout_flow_step`]. Desktop only.
    RunLayoutFlow {
        run_id: u64,
        request: Box<lunarschem_hdl::LayoutRequest>,
    },
    /// Stop a run started with [`Self::RunLayoutFlow`].
    CancelLayoutFlow { run_id: u64 },
    /// Download a model file the user allowed on its card into the app's
    /// quarantine folder. The app checks every redirect against
    /// `job.sources` and answers with [`LunarSchemUi::deliver_model_download`].
    ModelFetch {
        job: Box<lunarschem_engine::library::fetch::ModelDownloadJob>,
    },
    /// Run a prepared DRC, LVS or extraction on a worker. The host takes the run out of `check`,
    /// lets it use the layout programs, and answers with [`LunarSchemUi::deliver_layout_check`].
    RunLayoutCheck {
        run_id: u64,
        tab_id: u64,
        check: crate::layout_checks::actions::PreparedCheck,
    },
    /// Stop a check started with [`Self::RunLayoutCheck`].
    CancelLayoutCheck { run_id: u64 },
    /// Prompt for `.gds` or `.mag` layouts, each to open in a tab of its own. The host answers
    /// with [`LunarSchemUi::open_picked_layouts`] (desktop) or
    /// [`LunarSchemUi::open_picked_layout_bytes`] (web).
    OpenLayoutDialog,
    /// Prompt for a GDSII file whose cells go on the list of the Cell tool of layout tab `tab_id`.
    /// The host answers with [`LunarSchemUi::pick_cell_file`] (desktop) or
    /// [`LunarSchemUi::pick_cell_file_bytes`] (web).
    OpenCellFileDialog { tab_id: u64 },
    /// Read cells of a PDK library or a file for the Cell tool of layout tab `tab_id`, away from the
    /// window. The host answers with [`LunarSchemUi::deliver_cells`].
    ReadCells {
        tab_id: u64,
        read: crate::layout_checks::cells::CellRead,
    },
    /// Save layout tab `tab_id` to `path`, or to a file the user picks when there is none. The host
    /// takes the contents from [`LunarSchemUi::layout_to_write`] once it knows the file, and
    /// answers with [`LunarSchemUi::finish_layout_save`] or
    /// [`LunarSchemUi::abandon_layout_save`].
    SaveLayout {
        save_id: u64,
        tab_id: u64,
        path: Option<String>,
        suggested_name: String,
    },
    /// Prompt for waveform files (`.raw`, VCD or FST), each to open in a tab of its own. The host
    /// answers with [`LunarSchemUi::open_waveform_file`] (desktop) or
    /// [`LunarSchemUi::open_waveform_bytes`] (web).
    OpenWaveformsDialog,
    /// Prompt for a component model file (text or zip) to import. The host answers
    /// with [`LunarSchemUi::deliver_model_file`].
    OpenModelFileDialog,
    /// Keep these model files for the Downloaded library, replacing what was kept.
    /// The host gives them back at start-up with
    /// [`LunarSchemUi::restore_downloaded_models`].
    StoreDownloadedModels {
        models: Vec<crate::library::model_import::SavedModelImport>,
    },
    /// Prompt for Verilog or VHDL files to open in the Digital panel. The host answers
    /// with [`LunarSchemUi::deliver_hdl_files`].
    OpenHdlFilesDialog,
    /// Read the project's sources under `dir` that the `[digital]` patterns pick, with
    /// the headers in `include_dirs`. Desktop only; answered with
    /// [`LunarSchemUi::deliver_hdl_project`].
    LoadHdlProject {
        dir: String,
        sources: Vec<String>,
        include_dirs: Vec<String>,
    },
    /// Write a source to `path`, or ask where when it has none. In the browser it is a download.
    /// The host answers with [`LunarSchemUi::finish_source_save`],
    /// [`LunarSchemUi::finish_source_download`] or [`LunarSchemUi::abandon_source_save`].
    SaveSource {
        save_id: u64,
        tab_id: u64,
        path: Option<String>,
        suggested_name: String,
        text: String,
    },
    /// Write the symbol made for a Verilog or VHDL block to `disk_path`, or ask where (desktop)
    /// or download it (web) when it has none.
    SaveBlockSymbol {
        name: String,
        disk_path: Option<String>,
        text: String,
    },
    /// Prompt for an additional folder to attach to the window's multi-root explorer.
    AddWorkspaceFolderDialog,
    /// Open `root` (or prompt for a folder when `None`) in a separate app window.
    OpenWorkspaceInNewWindow { root: Option<String> },
    /// Pick a parent folder for the New Workspace dialog.
    PickNewWorkspaceParentDir,
    /// Create a new workspace folder with its settings and first files
    /// and open it.
    CreateNewWorkspace {
        parent_dir: Option<String>,
        /// Without a name, `parent_dir` itself becomes the workspace.
        starter: lunarschem_script::starter::Starter,
        init_git: bool,
    },
    /// Initialize an open plain folder as a workspace (`lunarschem.toml` / `.yaml`), converting
    /// an existing `xschemrc` when present.
    InitWorkspace { root: String, yaml: bool },
    /// Re-scan the file tree of `root` (or all open workspace folders when `None`).
    RefreshWorkspaceFiles { root: Option<String> },
    /// Create a new blank schematic or symbol inside `root` at `rel_path` and open it.
    CreateWorkspaceFile {
        root: String,
        rel_path: String,
        kind: NewFileKind,
    },
    /// Create a new folder inside `root` at `rel_path`.
    CreateWorkspaceDir { root: String, rel_path: String },
    /// Rename a file or folder inside `root`.
    RenameWorkspaceEntry {
        root: String,
        old_rel: String,
        new_rel: String,
    },
    /// Duplicate a file inside `root`.
    DuplicateWorkspaceFile {
        root: String,
        src_rel: String,
        dst_rel: String,
    },
    /// Delete a file or folder inside `root`.
    DeleteWorkspaceEntry {
        root: String,
        rel_path: String,
        is_dir: bool,
    },
    /// Open any workspace file according to its type (design, HDL, layout, script, config).
    OpenWorkspaceFile { root: String, rel_path: String },
    /// Remove generated `simulation/` and `netlist/` directories inside `root`.
    WorkspaceClean { root: String },
    /// Write `lunarschem.lock` inside `root` recording current tool and PDK versions.
    WorkspaceWriteLock { root: String },
    /// Reveal `path` in the OS file manager.
    RevealInFileManager { path: String },
    /// Open a terminal window at `dir`.
    OpenInTerminal { dir: String },
    /// Pick a folder for a workspace setting (`libraries.search_paths` or `pdk.root`) and save it.
    BrowseWorkspaceFolderSetting {
        root: String,
        key: String,
        local: bool,
    },
    /// Download and install an optional lazy-loaded PDK pack (such as `"sky130-core"`).
    InstallPdkPack { pack_id: String },
    /// Remove an installed managed PDK pack from local/browser storage.
    RemovePdkPack { pack_id: String },
    /// Forget an imported library kept by the host (web only; the desktop app reads folders).
    RemoveLibrary { name: String },
    /// Keep `history` (from `edit.history.export`) for the file at `path`, or forget
    /// what is kept for it when `None` (ADR 0035). Sent only to a host that called
    /// [`LunarSchemUi::set_history_store_available`].
    KeepHistory {
        path: String,
        history: Option<Value>,
    },
    /// Look up the history kept for the file at `path`, just opened in `tab_id`, and
    /// answer with [`LunarSchemUi::deliver_kept_history`] when there is one.
    LoadKeptHistory { tab_id: u64, path: String },
    /// Delete every kept history.
    ForgetKeptHistories,
}

/// Complete per-document state parked for an inactive tab in [`LunarSchemUi`].
///
/// The active tab's fields live directly on [`LunarSchemUi`] (using an active-slot zipper
/// pattern) and swap in/out via [`std::mem::replace`] with zero cloning of `Session`.
pub struct WorkspaceTab {
    pub id: u64,
    pub session: Session,
    pub source_path: Option<String>,
    pub saved_entry: Option<EntryId>,
    pub camera: Camera2d,
    pub connectivity: Option<UiConnectivityCache>,
    pub selected_net: Option<String>,
    pub inspected_net: Option<UiNetDetails>,
    pub netlist_preview: NetlistPreviewState,
    pub erc_panel: crate::checks::erc::ErcPanelState,
    pub sim_ui: SimUiState,
    pub waveform_ui: WaveformUiState,
    pub cached_revision: Option<u64>,
    pub pending_fit: bool,
    pub refit_on_viewport_change: bool,
    pub fitted_canvas: Option<egui::Rect>,
}

impl WorkspaceTab {
    /// Human-visible tab title derived from `session.document_name`.
    #[must_use]
    pub fn title(&self) -> &str {
        self.session
            .document_name
            .as_deref()
            .unwrap_or_else(|| untitled_name(&self.session.document))
    }

    /// True when the document is not as it was last loaded or saved.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        differs_from_saved(&self.session, self.saved_entry)
    }
}

/// The name shown for a document that has none yet.
fn untitled_name(document: &Document) -> &'static str {
    if matches!(document, Document::Symbol(_)) {
        "Untitled.lsym"
    } else {
        "Untitled.lsch"
    }
}

/// Name of the file `session` saves to: its top sheet's, also while a
/// subcircuit is shown.
fn file_title(session: &Session) -> String {
    session
        .top_document_name()
        .unwrap_or_else(|| untitled_name(session.top_document()))
        .to_owned()
}

/// Read-only summary of one open workspace tab for Top App Bar rendering and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSummary {
    pub index: usize,
    pub id: u64,
    /// Name of the sheet shown.
    pub title: String,
    /// Name of the tab's file, its top sheet, also while a subcircuit is shown.
    pub file_title: String,
    pub source_path: Option<String>,
    pub dirty: bool,
    pub active: bool,
    pub revision: u64,
}

/// Input payload describing one persisted tab to restore into [`LunarSchemUi`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredTabInput {
    pub title: String,
    pub source_path: Option<String>,
    pub text: String,
    pub dirty: bool,
    /// Subcircuit sheets with edits in no file, as [`LunarSchemUi::unsaved_sheets`]
    /// listed them when the tab was stored. They are loaded back as changed.
    pub unsaved_sheets: Vec<SheetFile>,
    /// The design's other sheets, as their files hold them.
    pub sheets: Vec<SheetFile>,
    /// The tab's history, exported against `text` with
    /// [`LunarSchemUi::tab_history_for_text`]; refused if it does not match.
    pub history: Option<Value>,
}

/// Pending confirmation prompt when closing a tab with unsaved edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingTabClose {
    pub index: usize,
    pub tab_id: u64,
    pub title: String,
}

fn differs_from_saved(session: &Session, saved: Option<EntryId>) -> bool {
    !saved.is_some_and(|id| session.matches_history_entry(id))
}

/// Slot inside [`LunarSchemUi`]'s tab vector: exactly one slot is [`TabSlot::Active`],
/// whose live fields sit directly on [`LunarSchemUi`].
pub(crate) enum TabSlot {
    Active { id: u64 },
    Inactive(Box<WorkspaceTab>),
}

/// Infer the `doc.export` format string (`"xschem"` or `"native"`) from a filename or path.
#[must_use]
pub fn infer_export_format(path_or_name: &str) -> &'static str {
    let lower = path_or_name.to_ascii_lowercase();
    if lower.ends_with(".sch") || lower.ends_with(".sym") {
        "xschem"
    } else {
        "native"
    }
}

/// `name` with the native ending of today: a FerroSchem `amp.fsch` is suggested as `amp.lsch`.
#[must_use]
pub fn current_native_name(name: &str) -> String {
    for (old, new) in [(".fsch", ".lsch"), (".fsym", ".lsym")] {
        if let Some(stem) = name.strip_suffix(old) {
            return format!("{stem}{new}");
        }
    }
    name.to_owned()
}

/// Suggest a netlist export filename (`<stem>.cir`, `<stem>.v`, or `<stem>.vhdl`) from the
/// active document name.
#[must_use]
pub fn suggested_netlist_name(doc_name: Option<&str>, format: NetlistExportFormat) -> String {
    let raw = doc_name.unwrap_or("design");
    let file_part = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = file_part
        .rsplit_once('.')
        .map_or(file_part, |(s, _)| if s.is_empty() { file_part } else { s });
    format!("{stem}.{}", format.extension())
}

/// Extract the terminal filename component from a slash- or backslash-delimited path string.
#[must_use]
pub fn file_name_from_path(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

fn normalize_symbol_key(raw: &str) -> String {
    raw.trim().replace('\\', "/")
}

impl LunarSchemUi {
    /// Stable identifier of the currently active workspace tab.
    #[must_use]
    pub const fn active_tab_id(&self) -> u64 {
        self.active_tab_id
    }

    /// Number of open document tabs (always at least `1`).
    #[must_use]
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Zero-based index of the currently active tab in [`Self::tab_summaries`].
    #[must_use]
    pub const fn active_tab_index(&self) -> usize {
        self.active_tab
    }

    /// True when the active tab has unsaved edits relative to `saved_entry`.
    #[must_use]
    pub fn is_active_dirty(&self) -> bool {
        differs_from_saved(&self.session, self.saved_entry)
    }

    /// Snapshot metadata for every open tab in display order.
    #[must_use]
    pub fn tab_summaries(&self) -> Vec<TabSummary> {
        let mut out = Vec::with_capacity(self.tabs.len());
        for (index, slot) in self.tabs.iter().enumerate() {
            match slot {
                TabSlot::Active { id } => {
                    let title = self
                        .session
                        .document_name
                        .as_deref()
                        .unwrap_or_else(|| untitled_name(&self.session.document))
                        .to_owned();
                    out.push(TabSummary {
                        index,
                        id: *id,
                        title,
                        file_title: file_title(&self.session),
                        source_path: self.source_path.clone(),
                        dirty: self.is_active_dirty(),
                        active: true,
                        revision: self.session.revision(),
                    });
                }
                TabSlot::Inactive(tab) => {
                    out.push(TabSummary {
                        index,
                        id: tab.id,
                        title: tab.title().to_owned(),
                        file_title: file_title(&tab.session),
                        source_path: tab.source_path.clone(),
                        dirty: tab.is_dirty(),
                        active: false,
                        revision: tab.session.revision(),
                    });
                }
            }
        }
        out
    }

    /// Associate a backing file path (and reset dirty tracking) on the active tab.
    pub fn set_active_source_path(&mut self, path: Option<String>) {
        if let Some(ref p) = path {
            let name = file_name_from_path(p).to_owned();
            self.record_recent(p.clone(), name);
        }
        self.source_path = path;
        self.saved_entry = self.session.history().current_id();
    }

    /// A session for a new tab, with the libraries, PDK paths and simulator of the window.
    fn tab_session(&self) -> Session {
        let mut session = Session::new();
        session.set_library_provider(self.library_provider.clone());
        session.set_sim_backend(self.sim_backend.map(|make| make()));
        session.set_hdl_backends(self.hdl_backends.clone());
        if !self.pdk_vars_override.is_empty() {
            session.sync_pdk_vars(&self.pdk_vars_override, true);
        }
        session
    }

    /// Open a fresh blank schematic in a new tab and make it active.
    pub fn open_new_tab(&mut self) -> u64 {
        let mut session = self.tab_session();
        self.seed_edited_symbols(&mut session);
        let _ = session.execute(
            "doc.load",
            &json!({ "name": "Untitled.lsch", "text": "(lunarschem_sch (version 1))\n" }),
        );
        self.activate_fresh_session(session, None)
    }

    /// Open a fresh blank symbol in a new tab and switch to the workspace Edit ribbon.
    pub fn open_new_symbol_tab(&mut self) -> u64 {
        let mut session = self.tab_session();
        self.seed_edited_symbols(&mut session);
        let _ = session.execute(
            "doc.new",
            &json!({ "kind": "symbol", "name": "Untitled.lsym" }),
        );
        let id = self.activate_fresh_session(session, None);
        self.view = AppView::Workspace;
        id
    }

    /// Generate a symbol from the active schematic (`"classic"` or `"power_tb"`) and open it
    /// in a new editable symbol tab while registering it for live cross-tab schematic preview.
    pub fn make_symbol_from_active_schematic(&mut self, pin_layout: &str) -> Result<u64, String> {
        let result = self
            .session
            .execute(
                "sym.generate_from_schematic",
                &json!({
                    "pin_layout": pin_layout,
                    "preserve_existing_props": true,
                    "register": true,
                }),
            )
            .map_err(|e| {
                self.report_error(e.to_string());
                e.to_string()
            })?;
        let symbol_name = result
            .get("symbol_name")
            .and_then(Value::as_str)
            .ok_or_else(|| "sym.generate_from_schematic returned no `symbol_name`".to_owned())?;
        let text = result
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "sym.generate_from_schematic returned no `text`".to_owned())?;
        let id = self.open_document_in_new_tab(symbol_name, text, None)?;
        self.sync_active_symbol_to_other_tabs();
        self.view = AppView::Workspace;
        Ok(id)
    }

    /// Focus an already-open symbol tab matching `symbol_ref`, or resolve and open it in a new tab.
    pub fn open_symbol_for_editing(&mut self, symbol_ref: &str) -> Result<u64, String> {
        let norm_ref = normalize_symbol_key(symbol_ref);
        if norm_ref.is_empty() {
            let err = "symbol reference cannot be empty".to_owned();
            self.report_error(err.clone());
            return Err(err);
        }
        let target_base = file_name_from_path(&norm_ref);

        if let Some(existing_id) = self.find_open_symbol_tab_id(&norm_ref, target_base)
            && let Some(idx) = self.find_tab_index_by_id(existing_id)
        {
            if self.active_tab_id != existing_id {
                let _ = self.switch_tab(idx);
            }
            self.view = AppView::Workspace;
            return Ok(existing_id);
        }

        let resolved = self
            .edited_symbols
            .get(&norm_ref)
            .cloned()
            .or_else(|| self.edited_symbols.get(target_base).cloned())
            .or_else(|| {
                let _ = self.session.ensure_symbol_loaded(&norm_ref);
                self.session.resolver().resolve_symbol(&norm_ref).cloned()
            })
            .ok_or_else(|| {
                let msg = format!("symbol `{norm_ref}` not found in active libraries");
                self.report_error(msg.clone());
                msg
            })?;

        self.open_symbol_value(&norm_ref, resolved)
    }

    /// Open the symbol referenced by the currently selected schematic instance in an editor tab.
    pub fn open_selected_instance_symbol(&mut self) -> Result<u64, String> {
        let (sym_ref, embedded) = {
            let Some(sch) = self.session.document.as_schematic() else {
                let msg = "active document is not a schematic".to_owned();
                self.report_error(msg.clone());
                return Err(msg);
            };
            let Some(&idx) = self.session.selection.instances.first() else {
                let msg = "select an instance to edit its symbol".to_owned();
                self.report_error(msg.clone());
                return Err(msg);
            };
            let Some(inst) = sch.instances.get(idx) else {
                let msg = "selected instance out of bounds".to_owned();
                self.report_error(msg.clone());
                return Err(msg);
            };
            (inst.symbol.clone(), inst.embedded_symbol.clone())
        };
        match self.open_symbol_for_editing(&sym_ref) {
            Ok(id) => Ok(id),
            Err(err) => {
                if let Some(sym) = embedded {
                    self.clear_error();
                    self.open_symbol_value(&normalize_symbol_key(&sym_ref), sym)
                } else {
                    Err(err)
                }
            }
        }
    }

    /// Parse and open a schematic/symbol document in a brand-new tab (validate-before-mutate).
    ///
    /// Returns the new tab's stable `tab_id` on success; on parse error existing tabs remain
    /// untouched.
    pub fn open_document_in_new_tab(
        &mut self,
        name: &str,
        text: &str,
        source_path: Option<String>,
    ) -> Result<u64, String> {
        let mut session = self.tab_session();
        self.seed_edited_symbols(&mut session);
        session
            .execute("doc.load", &json!({ "name": name, "text": text }))
            .map_err(|e| e.to_string())?;
        let recent_id = source_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(name)
            .to_owned();
        let id = self.activate_fresh_session(session, source_path);
        self.record_recent(recent_id, name);
        Ok(id)
    }

    /// Replace all open workspace tabs from persisted snapshots (used by offline startup restore).
    ///
    /// Each tab is parsed independently so a corrupt entry is skipped without losing other valid
    /// tabs. Built-in sample symbols are seeded first and `companion_symbols` overlay them so
    /// user-supplied `.sym`/`.lsym` definitions always take precedence.
    ///
    /// Returns the number of tabs restored (`0` leaves existing tabs untouched).
    pub fn replace_workspace_tabs(
        &mut self,
        tabs: Vec<RestoredTabInput>,
        active_index: usize,
        companion_symbols: &[(String, String)],
    ) -> usize {
        let mut built: Vec<WorkspaceTab> = Vec::new();
        for item in tabs {
            let mut session = self.tab_session();
            // Seed built-in sample symbols so restored built-in schematics keep full graphics.
            for sample in builtin_samples() {
                for &(sym_name, sym_text) in sample.symbols {
                    let _ = session.execute(
                        "lib.register_symbol",
                        &json!({ "name": sym_name, "text": sym_text }),
                    );
                }
            }
            for (sym_name, sym_text) in companion_symbols {
                let _ = session.execute(
                    "lib.register_symbol",
                    &json!({ "name": sym_name, "text": sym_text }),
                );
            }
            self.seed_edited_symbols(&mut session);
            Self::apply_window_workspace_to(self.workspace_ui.loaded.as_ref(), &mut session);
            if session
                .execute(
                    "doc.load",
                    &json!({ "name": item.title, "text": item.text }),
                )
                .is_err()
            {
                continue;
            }
            // After `doc.load`, which forgets the sheets of the document before.
            for sheet in &item.sheets {
                register_sheet(&mut session, sheet, false);
            }
            for sheet in &item.unsaved_sheets {
                register_sheet(&mut session, sheet, true);
            }
            if self.keep_history
                && let Some(history) = &item.history
            {
                let fingerprint = lunarschem_engine::text_fingerprint(&item.text);
                let _ = session.execute(
                    "edit.history.import",
                    &json!({ "history": history, "fingerprint": fingerprint }),
                );
            }
            let id = self.next_tab_id;
            self.next_tab_id = self.next_tab_id.saturating_add(1);
            let saved_entry = if item.dirty {
                None
            } else {
                session.history().current_id()
            };
            built.push(WorkspaceTab {
                id,
                session,
                source_path: item.source_path,
                saved_entry,
                camera: Camera2d::default(),
                connectivity: None,
                selected_net: None,
                inspected_net: None,
                netlist_preview: NetlistPreviewState::default(),
                erc_panel: crate::checks::erc::ErcPanelState::default(),
                sim_ui: SimUiState::default(),
                waveform_ui: WaveformUiState::default(),
                cached_revision: None,
                pending_fit: true,
                refit_on_viewport_change: true,
                fitted_canvas: None,
            });
        }

        let count = built.len();
        if count == 0 {
            return 0;
        }
        let target_active = active_index.min(count - 1);
        let mut new_slots: Vec<TabSlot> = Vec::with_capacity(count);
        let mut active_tab_val: Option<WorkspaceTab> = None;

        for (idx, tab) in built.into_iter().enumerate() {
            if idx == target_active {
                new_slots.push(TabSlot::Active { id: tab.id });
                active_tab_val = Some(tab);
            } else {
                new_slots.push(TabSlot::Inactive(Box::new(tab)));
            }
        }

        if let Some(active) = active_tab_val {
            self.change_panels(PanelLayout::show_documents);
            let _ = self.swap_active_tab(active);
            self.waveform_ui.apply_sidebar_default(self.waveform_mode());
            self.close_all_pinned();
            self.close_all_file_tabs();
            self.tabs = new_slots;
            self.canvas_windows.clear();
            self.active_tab = target_active;
            self.pending_tab_close = None;
            self.pending_replace = None;
            self.pending_saves.clear();
            self.reset_transient_state();
            self.inspector_draft_key = None;
            self.sync_from_revision();
        }
        count
    }

    /// Drop a blank tab that the tab just appended takes the place of.
    pub(crate) fn discard_replaced_tab(&mut self, index: usize) {
        if index < self.active_tab && self.active_tab == self.tabs.len().saturating_sub(1) {
            if let Some(blank) = self.tab_id_at(index) {
                self.forget_canvas_window(blank);
                self.move_pinned(blank, self.active_tab_id);
            }
            self.tabs.swap_remove(index);
            self.active_tab = index;
        }
    }

    /// Switch the active tab to `index` (zero-clone swap via [`std::mem::replace`]).
    pub fn switch_tab(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active_tab {
            return false;
        }
        // A document with a window of its own is shown there instead.
        if let Some(id) = self
            .tab_id_at(index)
            .filter(|&id| self.in_canvas_window(id))
        {
            self.focus_canvas_window(id);
            return false;
        }
        self.change_panels(PanelLayout::show_documents);
        if !self.swap_tabs(index) {
            return false;
        }
        self.waveform_ui.apply_sidebar_default(self.waveform_mode());
        self.reset_transient_state();
        self.inspector_draft_key = None;
        self.fit_settle = None;
        // The incoming document may be unchanged yet never netlisted, or netlisted
        // before an edit to a shared symbol.
        self.cached_revision = None;
        self.sync_from_revision();
        true
    }

    /// Make the parked tab at `index` the live one, with none of the other
    /// effects of switching to it.
    pub(crate) fn swap_tabs(&mut self, index: usize) -> bool {
        let old_index = self.active_tab;
        let Some(target_slot) = self.tabs.get_mut(index) else {
            return false;
        };
        let target_id = match target_slot {
            TabSlot::Inactive(tab) => tab.id,
            TabSlot::Active { .. } => return false,
        };
        let previous_target = mem::replace(target_slot, TabSlot::Active { id: target_id });
        let TabSlot::Inactive(incoming) = previous_target else {
            return false;
        };
        let parked = self.swap_active_tab(*incoming);
        if let Some(old_slot) = self.tabs.get_mut(old_index) {
            *old_slot = TabSlot::Inactive(Box::new(parked));
        }
        self.active_tab = index;
        true
    }

    /// Request closing the tab at `index`, prompting for confirmation if it has unsaved edits.
    ///
    /// Returns `true` when the tab was closed immediately, or `false` when confirmation is pending
    /// or `index` is out of range.
    pub fn request_close_tab(&mut self, index: usize) -> bool {
        let summaries = self.tab_summaries();
        let Some(summary) = summaries.get(index) else {
            return false;
        };
        if !summary.dirty {
            return self.close_tab(index);
        }
        // Only the question is answered while it is asked.
        self.command_palette_open = false;
        self.command_palette_query.clear();
        self.close_component_picker();
        self.pending_tab_close = Some(PendingTabClose {
            index,
            tab_id: summary.id,
            title: summary.title.clone(),
        });
        false
    }

    /// Confirm discarding unsaved edits for [`LunarSchemUi::pending_tab_close`].
    pub fn confirm_discard_pending_tab_close(&mut self) -> bool {
        let Some(pending) = self.pending_tab_close.take() else {
            return false;
        };
        if self.file_tab(pending.tab_id).is_some() {
            self.close_file_tab(pending.tab_id);
            return true;
        }
        // Never close by position: that could be another document.
        self.find_tab_index_by_id(pending.tab_id)
            .is_some_and(|index| self.close_tab(index))
    }

    /// Cancel [`LunarSchemUi::pending_tab_close`] without closing any tab.
    pub fn cancel_pending_tab_close(&mut self) {
        // Refusing to close also withdraws an earlier Save that was to close it.
        if let Some(pending) = self.pending_tab_close.take()
            && let Some(save) = self.pending_saves.get_mut(&pending.tab_id)
        {
            save.close = false;
        }
    }

    /// Close the tab at `index`. Closing the last remaining tab resets it to a clean blank
    /// schematic so the workspace always maintains a valid active tab.
    pub fn close_tab(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        if let Some(tab_id) = self.tab_id_at(index) {
            self.tab_closing(tab_id);
            self.forget_canvas_window(tab_id);
            self.pending_saves.remove(&tab_id);
            self.close_pinned_of(tab_id);
            self.toasts.clear_scope(tab_id);
        }
        if self.tabs.len() == 1 {
            self.pending_tab_close = None;
            self.new_schematic();
            self.source_path = None;
            self.saved_entry = self.session.history().current_id();
            // A new id, so that work still pending for the closed document is dropped.
            self.active_tab_id = self.next_tab_id;
            self.next_tab_id = self.next_tab_id.saturating_add(1);
            self.tabs = vec![TabSlot::Active {
                id: self.active_tab_id,
            }];
            self.sync_window_cover();
            return true;
        }
        if let Some(pending) = &self.pending_tab_close
            && self.tab_id_at(index) == Some(pending.tab_id)
        {
            self.pending_tab_close = None;
        }
        if index == self.active_tab {
            let neighbor = self.main_window_neighbor(index).unwrap_or_else(|| {
                // Every other document has a window: one comes back.
                let neighbor = if index + 1 < self.tabs.len() {
                    index + 1
                } else {
                    index.saturating_sub(1)
                };
                if let Some(id) = self.tab_id_at(neighbor) {
                    self.forget_canvas_window(id);
                }
                neighbor
            });
            let _ = self.switch_tab(neighbor);
        }
        if let TabSlot::Inactive(mut tab) = self.tabs.remove(index) {
            self.platform_requests.extend(tab.sim_ui.take_running());
        }
        if index < self.active_tab {
            self.active_tab = self.active_tab.saturating_sub(1);
        }
        true
    }

    /// Export the text of `tab_id`'s file, its top sheet, via
    /// `Session::execute("doc.export", ...)` in `format` (`"native"` or `"xschem"`).
    pub fn export_tab_text(&mut self, tab_id: u64, format: &str) -> Result<String, String> {
        // The tab's file holds the top sheet, also while a subcircuit is shown.
        let params = json!({ "format": format, "sheet": "top" });
        let val = if self.active_tab_id == tab_id {
            self.session
                .execute("doc.export", &params)
                .map_err(|e| e.to_string())?
        } else {
            let mut found = None;
            for slot in &mut self.tabs {
                if let TabSlot::Inactive(tab) = slot
                    && tab.id == tab_id
                {
                    found = Some(
                        tab.session
                            .execute("doc.export", &params)
                            .map_err(|e| e.to_string())?,
                    );
                    break;
                }
            }
            found.ok_or_else(|| format!("tab {tab_id} no longer exists"))?
        };

        val.get("text")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "doc.export returned no `text` field".to_owned())
    }

    /// Drain all queued [`PlatformRequest`] intents for the host app to fulfill.
    pub fn drain_platform_requests(&mut self) -> Vec<PlatformRequest> {
        mem::take(&mut self.platform_requests)
    }

    /// Inspect queued [`PlatformRequest`] intents without draining them.
    #[must_use]
    pub fn pending_platform_requests(&self) -> &[PlatformRequest] {
        &self.platform_requests
    }

    /// Enqueue [`PlatformRequest::OpenFileDialog`].
    pub fn request_open_file(&mut self) {
        self.platform_requests.push(PlatformRequest::OpenFileDialog);
    }

    /// Enqueue [`PlatformRequest::OpenRecent`] for a clickable entry in the Start/Home `Recent` list.
    pub fn request_open_recent(&mut self, id: impl Into<String>) {
        self.platform_requests
            .push(PlatformRequest::OpenRecent { id: id.into() });
    }

    /// Generate a netlist via `Session::execute(format.command_id(), ...)` and enqueue
    /// [`PlatformRequest::ExportNetlistDialog`].
    pub fn request_export_netlist(&mut self, format: NetlistExportFormat) {
        let params = match format {
            NetlistExportFormat::Spice => json!({ "lvs_ignore": self.netlist_preview.spice_lvs }),
            NetlistExportFormat::Verilog => {
                json!({ "verilog_2001": self.netlist_preview.verilog_2001 })
            }
            NetlistExportFormat::Vhdl => json!({}),
        };
        match self.session.execute(format.command_id(), &params) {
            Ok(val) => {
                if let Some(content) = val.get(format.json_text_key()).and_then(Value::as_str) {
                    let suggested_name =
                        suggested_netlist_name(self.session.document_name.as_deref(), format);
                    self.platform_requests
                        .push(PlatformRequest::ExportNetlistDialog {
                            format,
                            suggested_name,
                            content: content.to_owned(),
                        });
                } else {
                    self.report_error(format!(
                        "{} returned no `{}` payload",
                        format.command_id(),
                        format.json_text_key()
                    ));
                }
            }
            Err(err) => {
                self.report_error(err.to_string());
            }
        }
    }

    /// Enqueue [`PlatformRequest::ImportLibraryFolder`] so the host opens a folder/PDK picker.
    pub fn request_import_library_folder(&mut self) {
        self.platform_requests
            .push(PlatformRequest::ImportLibraryFolder);
    }

    pub(crate) fn sync_active_symbol_to_other_tabs(&mut self) {
        let Document::Symbol(sym) = &self.session.document else {
            return;
        };
        let Some(raw_name) = self.session.document_name.as_deref() else {
            return;
        };
        let key = normalize_symbol_key(raw_name);
        if key.is_empty() {
            return;
        }
        let sym_clone = sym.clone();
        self.edited_symbols.insert(key.clone(), sym_clone.clone());
        self.session
            .library
            .insert_symbol(key.clone(), sym_clone.clone());
        let base = file_name_from_path(&key);
        if !base.is_empty() && base != key {
            self.edited_symbols
                .insert(base.to_owned(), sym_clone.clone());
            self.session
                .library
                .insert_symbol(base.to_owned(), sym_clone.clone());
        }
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                tab.session
                    .library
                    .insert_symbol(key.clone(), sym_clone.clone());
                if !base.is_empty() && base != key {
                    tab.session
                        .library
                        .insert_symbol(base.to_owned(), sym_clone.clone());
                }
                tab.cached_revision = None;
            }
        }
    }

    fn seed_edited_symbols(&self, session: &mut Session) {
        for (name, sym) in &self.edited_symbols {
            session.library.insert_symbol(name.clone(), sym.clone());
        }
        self.seed_downloaded_models(session);
    }

    fn open_symbol_value(&mut self, sym_ref: &str, sym: Symbol) -> Result<u64, String> {
        let export_fmt = if sym_ref.trim().to_ascii_lowercase().ends_with(".sym") {
            "xschem"
        } else {
            "native"
        };
        let mut temp = Session::new();
        temp.document = Document::Symbol(sym);
        let exported = temp
            .execute("doc.export", &json!({ "format": export_fmt }))
            .map_err(|e| {
                self.report_error(e.to_string());
                e.to_string()
            })?;
        let text = exported
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "doc.export returned no `text` field".to_owned())?;
        let id = self.open_document_in_new_tab(sym_ref, text, None)?;
        self.sync_active_symbol_to_other_tabs();
        self.view = AppView::Workspace;
        Ok(id)
    }

    fn find_open_symbol_tab_id(&self, norm_ref: &str, target_base: &str) -> Option<u64> {
        let matches_symbol = |doc: &Document, doc_name: Option<&str>| -> bool {
            if !matches!(doc, Document::Symbol(_)) {
                return false;
            }
            let Some(name) = doc_name else {
                return false;
            };
            let candidate = normalize_symbol_key(name);
            let candidate_base = file_name_from_path(&candidate);
            candidate == norm_ref || (!target_base.is_empty() && candidate_base == target_base)
        };
        for slot in &self.tabs {
            match slot {
                TabSlot::Active { id } => {
                    if matches_symbol(
                        &self.session.document,
                        self.session.document_name.as_deref(),
                    ) {
                        return Some(*id);
                    }
                }
                TabSlot::Inactive(tab) => {
                    if matches_symbol(&tab.session.document, tab.session.document_name.as_deref()) {
                        return Some(tab.id);
                    }
                }
            }
        }
        None
    }

    pub(crate) fn tab_id_at(&self, index: usize) -> Option<u64> {
        self.tabs.get(index).map(|slot| match slot {
            TabSlot::Active { id } => *id,
            TabSlot::Inactive(tab) => tab.id,
        })
    }

    pub(crate) fn find_tab_index_by_id(&self, tab_id: u64) -> Option<usize> {
        self.tabs.iter().position(|slot| match slot {
            TabSlot::Active { id } => *id == tab_id,
            TabSlot::Inactive(tab) => tab.id == tab_id,
        })
    }

    fn activate_fresh_session(&mut self, mut session: Session, source_path: Option<String>) -> u64 {
        if self.library_provider.is_some() {
            session.set_library_provider(self.library_provider.clone());
        }
        self.seed_edited_symbols(&mut session);
        Self::apply_window_workspace_to(self.workspace_ui.loaded.as_ref(), &mut session);
        let new_id = self.next_tab_id;
        self.next_tab_id = self.next_tab_id.saturating_add(1);
        let saved_entry = session.history().current_id();
        let incoming = WorkspaceTab {
            id: new_id,
            session,
            source_path,
            saved_entry,
            camera: Camera2d::default(),
            connectivity: None,
            selected_net: None,
            inspected_net: None,
            netlist_preview: NetlistPreviewState::default(),
            erc_panel: crate::checks::erc::ErcPanelState::default(),
            sim_ui: SimUiState::default(),
            waveform_ui: WaveformUiState::default(),
            cached_revision: None,
            pending_fit: true,
            refit_on_viewport_change: true,
            fitted_canvas: None,
        };

        let old_index = self.active_tab;
        self.change_panels(PanelLayout::show_documents);
        let parked = self.swap_active_tab(incoming);
        self.waveform_ui.apply_sidebar_default(self.waveform_mode());
        if let Some(old_slot) = self.tabs.get_mut(old_index) {
            *old_slot = TabSlot::Inactive(Box::new(parked));
        }
        self.tabs.push(TabSlot::Active { id: new_id });
        self.active_tab = self.tabs.len().saturating_sub(1);
        self.view = AppView::Workspace;
        self.reset_transient_state();
        self.inspector_draft_key = None;
        self.sync_from_revision();
        new_id
    }

    /// Swap `incoming` into the active fields of `self` and return the previously active tab.
    fn swap_active_tab(&mut self, incoming: WorkspaceTab) -> WorkspaceTab {
        let parked = WorkspaceTab {
            id: mem::replace(&mut self.active_tab_id, incoming.id),
            session: mem::replace(&mut self.session, incoming.session),
            source_path: mem::replace(&mut self.source_path, incoming.source_path),
            saved_entry: mem::replace(&mut self.saved_entry, incoming.saved_entry),
            camera: mem::replace(&mut self.camera, incoming.camera),
            connectivity: mem::replace(&mut self.connectivity, incoming.connectivity),
            selected_net: mem::replace(&mut self.selected_net, incoming.selected_net),
            inspected_net: mem::replace(&mut self.inspected_net, incoming.inspected_net),
            netlist_preview: mem::replace(&mut self.netlist_preview, incoming.netlist_preview),
            erc_panel: mem::replace(&mut self.erc_panel, incoming.erc_panel),
            sim_ui: mem::replace(&mut self.sim_ui, incoming.sim_ui),
            waveform_ui: mem::replace(&mut self.waveform_ui, incoming.waveform_ui),
            cached_revision: mem::replace(&mut self.cached_revision, incoming.cached_revision),
            pending_fit: mem::replace(&mut self.pending_fit, incoming.pending_fit),
            refit_on_viewport_change: mem::replace(
                &mut self.refit_on_viewport_change,
                incoming.refit_on_viewport_change,
            ),
            fitted_canvas: mem::replace(&mut self.fitted_canvas, incoming.fitted_canvas),
        };
        self.sync_window_cover();
        parked
    }
}

#[cfg(test)]
mod tabs_tests;
