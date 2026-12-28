// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern CAD-style `egui` presentation shell (layer L4).
//!
//! Consumes `L1 lunarschem-render` (`Scene2d`, `Camera2d`, `LayerPalette`),
//! `L2 lunarschem-engine` (`Session::execute`), and `L3 lunarschem-assistant`
//! (`AssistantSession`) without owning native/web window loops, enabling fast
//! headless `egui::Context::run` verification alongside desktop and `wasm32`
//! `eframe` runners.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod app;
pub mod assistant;
pub mod canvas;
mod checks;
pub mod components;
pub mod digital;
pub mod history;
pub mod home;
pub mod inspector;
pub mod layout_checks;
pub mod library;
pub mod netlist;
pub mod script;
pub mod shell;
pub mod sim;
pub mod style;
pub mod waveform;
pub mod workspace;

pub use app::browser_saves::FileHost;
pub use app::file_tabs::{FileTab, MAX_FILE_TABS};
pub use app::host_keys;
pub use app::kept_history::{RecoveryAnswer, RecoveryOffer};
pub use app::pinned::{MAX_PINNED_PANELS, PinnedPanel};
pub use app::saving::SheetFile;
pub use app::startup::{StartupLayout, StartupMode, StartupView, ToolbarFold};
pub use app::tabs::{
    PendingTabClose, PlatformRequest, RestoredTabInput, TabSummary, WorkspaceTab,
    current_native_name, file_name_from_path, infer_export_format, suggested_netlist_name,
};
pub use app::types::{
    CanvasPerfStats, CommandLineLink, CosimPlan, HostEnvironmentStatus, HostRuntimeKind,
    NetlistExportFormat, NetlistPreviewState, OpBadge, PythonRunStatus, PythonRunnerUiState,
    PythonScriptDelivery, SimDelivery, SimRunStatus, SymbolDrawState, ToolProbeStatus,
    WaveformViewMode, WebBridgeHealth, WebSimBackendMode, WebSimConfig,
};
pub use app::workspace_session::{MAX_SEARCH_HITS, SearchHit, WorkspaceSearch, search_texts};
pub use app::workspace_ui::{
    MAX_RECENT_WORKSPACES, QuickOpenState, SettingDraft, ToolPathRow, TrustPrompt,
    WorkspaceDialogState, WorkspaceFolderEntry, WorkspacePrefs, WorkspaceUi,
};
pub use app::xschem_export::XschemExport;
pub use app::{
    ActiveTool, AppView, DragAction, HomeSection, LunarSchemUi, NavigationConfig, NavigationPreset,
    PersistenceStatus, PlaceToolState, RecentDocEntry, RecentKind, ShellLayoutSnapshot, ToolMenu,
    ToolbarMenuState, WireDrawState, WireElbowMode,
};
pub use assistant::downloads::MODEL_DOWNLOAD_NEEDS_DESKTOP;
pub use assistant::panel::AssistantUiState;
pub use assistant::runs::PreparedRun;
pub use canvas::HitTarget;
pub use canvas::clipboard::{PasteToolState, UiRubberbandMode};
pub use canvas::probe::{ProbeDiffDrag, ProbeRequest, ProbeTarget};
pub use checks::erc::ErcPanelState;
pub use checks::find_replace::FindReplaceState;
pub use components::panel::{
    DockSide, FloatingId, PanelId, PanelLayout, PanelPlacement, PanelState, SavedLayout,
    WindowGeometry,
};
pub use components::toast::{MAX_TOASTS, Severity, ToastStack};
pub use digital::actions::OpenedHdlFile;
pub use digital::sources::{UnsavedSource, recovered_name};
pub use digital::state::{DigitalFile, DigitalRunStatus, DigitalSimChoice, DigitalUiState};
pub use history::{HistoryFilter, HistoryUiState};
pub use home::samples::{
    BuiltinSample, SampleCategory, SampleDomain, SampleLevel, builtin_samples,
};
pub use home::thumbs::PrefsCategory;
pub use layout_checks::actions::{CHECKS_NEED_BRIDGE, NO_LAYOUT_YET, PreparedCheck};
pub use layout_checks::cells::{CELLS_NEED_BRIDGE, CellRead};
pub use layout_checks::editing::UnsavedLayout;
pub use layout_checks::state::{CheckPage, CheckStatus, LayoutChecksState, LayoutTool, Verdict};
pub use library::component_picker::{ComponentPickerState, PickerFilter};
pub use library::model_import::{
    MAX_MODEL_PICK_BYTES, MODEL_FILE_EXTENSIONS, ModelImportState, SavedModelImport,
};
pub use lunarlayout_egui::CellAnswer;
#[cfg(not(target_arch = "wasm32"))]
pub use lunarschem_engine::NativeLibraryProvider;
pub use lunarschem_engine::WaveFormat;
pub use lunarschem_engine::parse_generator_ref;
pub use lunarschem_engine::{RemoteRun, VerifyDone, VerifyRun};
pub use lunarschem_engine::{build_cosim_deck, finish_cosim_deck};
pub use script::console::{
    ScriptConsoleUiState, ScriptLang, ScriptLogEntry, ScriptSnippet, starter_snippets,
};
pub use shell::native_menu::{NativeCommand, NativeItem, NativeMenu};
pub use shell::path_question::PathQuestion;
pub use shell::run_target::RunTarget;
pub use sim::panel::{LiveResults, SimUiState, analysis_mode_label};
pub use style::icons::IconId;
pub use style::layout::{InputMode, SizeClass};
pub use style::theme::{UiTheme, UiThemeId};
pub use style::typography::{
    CodeFontFamily, DEFAULT_CODE_FONT_SIZE, DEFAULT_UI_FONT_SIZE, MAX_CODE_FONT_SIZE,
    MAX_UI_FONT_SIZE, MIN_CODE_FONT_SIZE, MIN_UI_FONT_SIZE, TYPOGRAPHY_VERSION, TypographyConfig,
    UiFontFamily, UiMetrics, code_font_id, migrate_typography, muted_caption, page_heading,
    panel_title, panel_title_accent, panel_title_style, section_heading, section_heading_style,
    small_mono_font_id, ui_bold_family,
};
pub use waveform::state::saved_view::WaveformView;
pub use waveform::state::{
    BodeDisplayMode, WaveformPaneConfig, WaveformThemeChoice, WaveformTraceConfig, WaveformUiState,
};
