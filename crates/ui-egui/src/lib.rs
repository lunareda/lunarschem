// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern CAD-style `egui` presentation shell (layer L4).
//!
//! Consumes `L1 ferroschem-render` (`Scene2d`, `Camera2d`, `LayerPalette`),
//! `L2 ferroschem-engine` (`Session::execute`), and `L3 ferroschem-assistant`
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

pub mod actions;
pub mod app;
pub mod assistant_panel;
mod behavioral_inspector;
pub mod browser;
pub mod canvas;
mod canvas_draw;
mod canvas_overlay;
pub mod canvas_paint;
pub mod canvas_probe;
mod canvas_snap;
mod clipboard_ui;
pub mod command_palette;
pub mod component_picker;
pub mod components;
mod erc_panel;
mod escape;
mod find_replace;
pub mod home;
mod home_pages;
mod home_prefs;
mod home_settings;
mod home_status;
mod home_thumbs;
pub mod icons;
pub mod inspector;
pub mod netlist_highlight;
pub mod netlist_preview;
mod panels_ui;
mod proposal_diff;
pub mod samples;
pub mod script_console;
mod script_console_ui;
mod script_highlight;
pub mod script_snippets;
pub mod shell;
mod shortcuts;
mod sim_corners;
pub mod sim_panel;
mod symbol_inspector;
pub mod tabs;
pub mod theme;
mod top_tabs;
pub mod types;
pub mod typography;
mod waveform_dialog;
mod waveform_drawer;
mod waveform_interact;
mod waveform_menus;
mod waveform_op_table;
pub mod waveform_paint;
mod waveform_spec;
pub mod waveform_state;
pub mod waveform_viewer;
mod web_sim_ui;

pub use app::{
    ActiveTool, AppView, DragAction, FerroSchemUi, HomeSection, NavigationConfig, NavigationPreset,
    PersistenceStatus, PlaceToolState, RecentDocEntry, RibbonTab, ShellLayoutSnapshot,
    WireDrawState, WireElbowMode,
};
pub use assistant_panel::AssistantUiState;
pub use canvas::HitTarget;
pub use canvas_probe::{ProbeDiffDrag, ProbeRequest, ProbeTarget};
pub use clipboard_ui::{PasteToolState, UiRubberbandMode};
pub use component_picker::{ComponentPickerState, PickerFilter};
pub use components::panel::{DockSide, PanelId, PanelLayout, PanelPlacement, PanelState};
pub use erc_panel::ErcPanelState;
#[cfg(not(target_arch = "wasm32"))]
pub use ferroschem_engine::NativeLibraryProvider;
pub use ferroschem_engine::parse_generator_ref;
pub use find_replace::FindReplaceState;
pub use home_thumbs::PrefsCategory;
pub use icons::IconId;
pub use samples::{BuiltinSample, SampleCategory, builtin_samples};
pub use script_console::{
    ScriptConsoleUiState, ScriptLang, ScriptLogEntry, ScriptSnippet, starter_snippets,
};
pub use sim_panel::{SimUiState, analysis_mode_label};
pub use tabs::{
    PendingTabClose, PlatformRequest, RestoredTabInput, TabSummary, WorkspaceTab,
    file_name_from_path, infer_export_format, suggested_netlist_name,
};
pub use theme::{UiTheme, UiThemeId};
pub use types::{
    CanvasPerfStats, HostEnvironmentStatus, HostRuntimeKind, NetlistExportFormat,
    NetlistPreviewState, OpBadge, PythonRunStatus, PythonRunnerUiState, PythonScriptDelivery,
    SimDelivery, SimRunStatus, SymbolDrawState, ToolProbeStatus, WaveformViewMode, WebBridgeHealth,
    WebSimBackendMode, WebSimConfig,
};
pub use typography::{
    CodeFontFamily, DEFAULT_CODE_FONT_SIZE, DEFAULT_UI_FONT_SIZE, MAX_CODE_FONT_SIZE,
    MAX_UI_FONT_SIZE, MIN_CODE_FONT_SIZE, MIN_UI_FONT_SIZE, TypographyConfig, UiFontFamily,
    UiMetrics, code_font_id, muted_caption, page_heading, panel_title, panel_title_accent,
    panel_title_style, section_heading, section_heading_style, small_mono_font_id, ui_bold_family,
};
pub use waveform_state::{
    BodeDisplayMode, WaveformPaneConfig, WaveformThemeChoice, WaveformTraceConfig, WaveformUiState,
};
