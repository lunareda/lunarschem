// SPDX-License-Identifier: GPL-3.0-or-later
//! Top-level [`LunarSchemUi`] controller synchronizing interactive canvas tools,
//! `L2` `SelectionSet`, bounded `History`, and `Session::revision()`.

pub mod actions;
pub mod appearance;
mod auto_fit;
pub(crate) mod beside;
pub mod browser_saves;
pub(crate) mod canvas_windows;
pub mod docs;
pub(crate) mod document_panels;
pub(crate) mod escape;
pub mod file_tabs;
mod frame;
pub mod host_keys;
mod host_status;
pub mod kept_history;
mod layout;
pub(crate) mod notices;
mod open;
pub mod pinned;
pub mod quitting;
mod recents;
pub use recents::RecentKind;
pub mod saving;
pub(crate) mod shortcuts;
pub mod startup;
pub mod tab_close;
pub mod tabs;
pub mod types;
pub(crate) mod updates;
pub mod workspace_session;
pub mod workspace_ui;
pub mod xschem_export;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::Rect;
use lunarschem_core::{Document, LayerRole, Point, Symbol};
use lunarschem_engine::{EntryId, LibraryProvider, SelectionSet, Session};
use lunarschem_render::{Camera2d, IndexedScene, PalettePreset};
use serde_json::{Value, json};

use crate::app::canvas_windows::CanvasWindow;
use crate::app::escape::TextFocus;
use crate::app::pinned::{Loan, PinnedPanel};
use crate::app::saving::{PendingReplace, PendingSave};
use crate::app::tabs::{PendingTabClose, PlatformRequest, TabSlot};
pub use crate::app::types::{
    ActiveTool, AppView, CanvasPerfStats, DragAction, DragLabelState, DragMoveState, HomeSection,
    HostEnvironmentStatus, HostRuntimeKind, NavigationConfig, NavigationPreset,
    NetlistExportFormat, NetlistPreviewState, PersistenceStatus, PlaceToolState, PythonRunStatus,
    PythonRunnerUiState, PythonScriptDelivery, RecentDocEntry, ShellLayoutSnapshot,
    SymbolDrawState, ToolMenu, ToolProbeStatus, ToolbarMenuState, UiConnectivityCache,
    UiNetDetails, UiNetSummary, UiPinNet, UiPinRef, UiPortSummary, WaveformViewMode,
    WebBridgeHealth, WebSimBackendMode, WebSimConfig, WireDrawState, WireElbowMode,
};
use crate::assistant::panel::AssistantUiState;
use crate::canvas::HitTarget;
use crate::canvas::clipboard::{PasteToolState, UiRubberbandMode};
use crate::canvas::probe::ProbeDiffDrag;
use crate::checks::erc::ErcPanelState;
use crate::checks::find_replace::FindReplaceState;
use crate::components::panel::{FloatingId, PanelId, PanelLayout, WindowGeometry};
use crate::components::toast::ToastStack;
use crate::digital::state::DigitalUiState;
use crate::home::samples::{BuiltinSample, builtin_samples};
use crate::home::thumbs::HomeUiState;
use crate::inspector::symbol::{SymbolInspectorDrafts, sync_symbol_inspector_drafts};
use crate::library::component_picker::ComponentPickerState;
use crate::script::console::ScriptConsoleUiState;
use crate::shell::auto_collapse::SideDocks;
use crate::sim::panel::SimUiState;
use crate::style::theme::UiThemeId;
use crate::style::typography::TypographyConfig;
use crate::waveform::state::WaveformUiState;
use quitting::Quitting;

pub(crate) type SceneCacheKey = (u64, PalettePreset, bool, bool, bool, u16);

/// Complete framework-hosted `egui` viewer & editor state shared by desktop (`eframe`),
/// web (`wasm32`), and Tier 2 headless `egui::Context` tests.
pub struct LunarSchemUi {
    pub session: Session,
    pub source_path: Option<String>,
    /// History entry the file holds; `None` when no entry does.
    pub saved_entry: Option<EntryId>,
    /// Keep undo history after a document closes (ADR 0035); on by default.
    pub keep_history: bool,
    /// File fingerprints, the host's history store and the recovery question.
    pub(crate) keeping: kept_history::KeptHistoryState,
    pub view: AppView,
    pub home_section: HomeSection,
    /// Open toolbar menu, for this window.
    pub toolbar_menu: ToolbarMenuState,
    /// Quick bar tools and toolbar state, kept with the saved layout.
    pub toolbar_prefs: crate::shell::toolbar_prefs::ToolbarPrefs,
    pub active_tool: ActiveTool,
    pub wire_draw: WireDrawState,
    pub place_tool: PlaceToolState,
    pub paste_tool: Option<PasteToolState>,
    pub clipboard_snippet: Option<String>,
    pub rubberband_mode: UiRubberbandMode,
    pub move_rubberband_override: Option<UiRubberbandMode>,
    pub symbol_draw: SymbolDrawState,
    pub drag_move: Option<DragMoveState>,
    pub selected_label: Option<(usize, usize)>,
    pub drag_label: Option<DragLabelState>,
    pub probe_diff_drag: Option<ProbeDiffDrag>,
    pub theme_id: UiThemeId,
    /// The canvas palette in use: the override, or the theme's own.
    pub palette_preset: PalettePreset,
    /// A palette picked in place of the theme's own; `None` follows the theme.
    pub palette_override: Option<PalettePreset>,
    pub typography: TypographyConfig,
    pub camera: Camera2d,
    pub show_grid: bool,
    pub show_pins: bool,
    pub show_hidden_text: bool,
    /// Draw the parameter texts of placed symbols (View > Parameter Labels, issue #12).
    pub show_param_labels: bool,
    /// Draw helper blocks such as PDK corner selectors as compact badges (View > Compact
    /// Helper Blocks, issue #15). Every tab's session follows it (`sync_compact_helpers`).
    pub compact_helpers: bool,
    pub grid_spacing: f64,
    pub navigation: NavigationConfig,
    pub hidden_layers: Vec<LayerRole>,
    pub layer_drag_target: Option<bool>,
    pub show_ai_features: bool,
    pub assistant: AssistantUiState,
    pub hovered_world: Option<Point>,
    pub hovered_hit: HitTarget,
    pub marquee_anchor: Option<Point>,
    pub find_replace: FindReplaceState,
    pub erc_panel: ErcPanelState,
    pub(crate) text_focus: Option<TextFocus>,
    /// A menu was open when the last frame ended.
    pub(crate) menu_open: bool,
    /// A pointer button was down in the last frame.
    pub(crate) pointer_held: bool,
    pub command_palette_open: bool,
    pub command_palette_focus_pending: bool,
    /// Row picked with the arrow keys in the command palette.
    pub command_palette_selected: Option<usize>,
    pub command_palette_query: String,
    /// The floating Preferences panel over the workspace is open.
    pub preferences_open: bool,
    /// Floating keyboard shortcuts reference overlay (`?`) is open.
    pub shortcuts_overlay_open: bool,
    /// Filter query inside the keyboard shortcuts overlay.
    pub shortcuts_overlay_query: String,
    /// Focus the primary editable property in Inspector on the next frame (`Enter` on canvas).
    pub(crate) focus_inspector_primary_prop: bool,
    /// Cancel `egui`'s built-in `Tab` focus advance when `Tab` acted on the canvas.
    pub(crate) suppress_tab_focus: bool,
    /// Commands run from the palette this session, newest first.
    pub command_palette_recent: Vec<String>,
    /// The host draws the menus in the system menu bar.
    pub(crate) native_menu_bar: bool,
    /// Where the host saves a design.
    pub file_host: browser_saves::FileHost,
    /// The app's update state, shared with every tab's session (ADR 0036).
    pub(crate) updates: lunarschem_engine::app_update::AppUpdates,
    pub(crate) update_notice: updates::UpdateNoticeState,
    /// Commands chosen in the system menu bar, run on the next frame.
    pub(crate) native_commands: Vec<String>,
    pub component_picker: ComponentPickerState,
    pub inspector_prop_drafts: BTreeMap<String, String>,
    pub inspector_new_key: String,
    pub inspector_new_value: String,
    pub(crate) source_editor_draft: Option<crate::inspector::source::SourceEditorDraft>,
    /// Dedicated Source Setup popup dialog state (`vsource`/`isource`).
    pub source_dialog: Option<crate::sim::analysis::SourceDialogState>,
    /// Dedicated Simulation Command / SPICE Directive popup dialog state.
    /// The question for the name of a new subcircuit, while it is open.
    pub subcircuit_dialog: Option<crate::shell::subcircuit_dialog::SubcircuitDialog>,
    /// The question for a path, on a system without a file dialog.
    pub(crate) path_prompt: Option<crate::shell::path_question::PathPrompt>,
    pub directive_dialog: Option<crate::sim::analysis::DirectiveDialogState>,
    /// Dedicated generic Edit Component popup dialog state.
    pub component_dialog: Option<crate::inspector::component_dialog::ComponentDialogState>,
    /// Double-clicking a component, source, or directive opens a dedicated popup dialog instead of only Inspector.
    pub double_click_popup_editor: bool,
    /// Where links to the documentation go.
    pub docs: docs::DocsLinks,
    pub connectivity: Option<UiConnectivityCache>,
    pub selected_net: Option<String>,
    pub inspected_net: Option<UiNetDetails>,
    /// Open / collapsed / position of every workspace panel.
    pub panels: PanelLayout,
    /// Copies of panels that stay with one document each.
    pub(crate) pinned: Vec<PinnedPanel>,
    /// Layouts and waveform files open in tabs of their own.
    pub(crate) file_tabs: Vec<file_tabs::FileTab>,
    pub(crate) next_pinned_key: u64,
    /// Set while a pinned panel is being drawn.
    pub(crate) loan: Option<Loan>,
    /// Documents shown in OS windows of their own.
    pub(crate) canvas_windows: Vec<CanvasWindow>,
    /// The tab whose schematic window is being drawn.
    pub(crate) canvas_window: Option<u64>,
    /// The schematic window that had keyboard focus when last drawn.
    pub(crate) focused_canvas_window: Option<u64>,
    /// The axis dialog that takes Enter this frame.
    pub(crate) front_dialog: Option<FloatingId>,
    /// The OS windows of panels now open, with what each was created with.
    pub(crate) open_windows: BTreeMap<FloatingId, WindowGeometry>,
    /// Where each document's own panel window was last seen.
    pub(crate) document_geometry: BTreeMap<(u64, PanelId), WindowGeometry>,
    /// The panel window that had keyboard focus when last drawn.
    pub(crate) focused_window: Option<FloatingId>,
    /// Panel windows that were minimized when last drawn.
    pub(crate) minimized_windows: BTreeSet<FloatingId>,
    /// Panel windows that drew an open menu or popup in their last frame.
    pub(crate) popup_windows: BTreeSet<FloatingId>,
    /// What collapsing side cards for the docks has to undo.
    pub(crate) side_docks: SideDocks,
    pub netlist_preview: NetlistPreviewState,
    pub auto_fit_on_sim: bool,
    /// Switch the schematic to the Probe tool when a run with waveforms finishes, if the
    /// Select tool is in use (issue #21).
    pub probe_after_sim: bool,
    /// Show the hint with first actions over an empty document.
    pub empty_canvas_hint: bool,
    /// Show the bottom timeline History scrubber bar on Desktop/Tablet.
    pub show_history_bar: bool,
    /// Dock the pill's items in a bar across the bottom of the window.
    pub status_bar: bool,
    /// UI state for the dockable/sheet `History` timeline panel.
    pub history_ui: crate::history::HistoryUiState,
    /// Which layout the app opens with.
    pub startup_layout: crate::app::startup::StartupLayout,
    pub sim_ui: SimUiState,
    /// Which circuit Run simulates, by the path of the schematic. Those of a workspace go into its local
    /// file.
    pub(crate) run_choices: BTreeMap<String, lunarschem_script::RunChoice>,
    /// The sheet of the choice beside Run on a phone.
    pub(crate) run_sheet_open: bool,
    /// Shared by every tab.
    pub(crate) next_sim_run_id: u64,
    /// Runs of a sweep the host takes side by side.
    pub(crate) parallel_runs: usize,
    pub web_sim: Option<WebSimConfig>,
    pub python_runner: PythonRunnerUiState,
    pub script_console: ScriptConsoleUiState,
    /// The Digital panel: Verilog and VHDL sources and their runs.
    pub digital: DigitalUiState,
    /// The tab shown beside the one in front.
    pub(crate) beside: Option<beside::Beside>,
    /// The Layout Checks panel: DRC, LVS and extraction runs and their results.
    pub layout_checks: crate::layout_checks::state::LayoutChecksState,
    /// Which layout goes with which document.
    pub(crate) open_layouts: crate::layout_checks::open_layouts::OpenLayouts,
    /// The programs layout checks use, when the host can start them.
    pub(crate) layout_tool_host: crate::layout_checks::actions::LayoutToolHost,
    /// Cells of PDK libraries and other files, for the layout editor.
    pub(crate) layout_cells: crate::layout_checks::cells::LayoutCells,
    pub waveform_ui: WaveformUiState,
    /// True when the last pointer press landed inside the waveform panel.
    pub(crate) waveform_focused: bool,
    /// Saved waveform views per design path (phase 8), kept in the app's settings.
    pub waveform_views:
        std::collections::BTreeMap<String, crate::waveform::state::saved_view::WaveformView>,
    pub recent_docs: Vec<RecentDocEntry>,
    /// The host's clock in Unix seconds, for when a recent file was opened.
    /// The default returns 0 (unknown); hosts set their own.
    pub clock: fn() -> u64,
    /// The Home menu is folded to an icon rail (kept in the saved layout).
    pub home_menu_collapsed: bool,
    pub persistence_status: Option<PersistenceStatus>,
    pub env_status: HostEnvironmentStatus,
    /// Whether a terminal finds `lunarschem-cli`; `None` where the app has nothing to do for it.
    pub command_line: Option<types::CommandLineLink>,
    /// The window's workspace, tool paths from Preferences, and trusted workspaces.
    pub workspace_ui: workspace_ui::WorkspaceUi,
    pub(crate) home_ui: HomeUiState,
    /// Every message shown to the user.
    pub toasts: ToastStack,
    pub last_layout: ShellLayoutSnapshot,
    pub last_canvas_stats: CanvasPerfStats,
    pub(crate) cached_revision: Option<u64>,
    pub(crate) scene_cache: Option<(SceneCacheKey, Arc<IndexedScene>)>,
    pub(crate) inspector_draft_key: Option<(u64, u64, SelectionSet)>,
    pub(crate) symbol_inspector_drafts: SymbolInspectorDrafts,
    pub(crate) edited_symbols: BTreeMap<String, Symbol>,
    /// The Import Model File dialog.
    pub(crate) model_import: crate::library::model_import::ModelImportState,
    /// Model files kept in the Downloaded library, replayed into every document.
    pub(crate) downloaded_models: Vec<crate::library::model_import::SavedModelImport>,
    pub(crate) pending_fit: bool,
    pub(crate) fit_settle: Option<auto_fit::FitSettle>,
    pub(crate) refit_on_viewport_change: bool,
    /// The canvas the schematic was last fitted to.
    pub(crate) fitted_canvas: Option<Rect>,
    pub(crate) last_narrow_viewport: bool,
    /// Fingers or a mouse, from the last input (see `style::layout`).
    pub input_mode: crate::style::layout::InputMode,
    /// The canvas menu a long press opened, if it is still open.
    pub canvas_menu: Option<crate::canvas::CanvasMenuRequest>,
    /// What the menu was opened on. Its entries name parts by their place there.
    pub(crate) canvas_menu_of: Option<(u64, u64, u64)>,
    /// True after floating Inspector was opened/expanded as a popup so Esc collapses it.
    pub(crate) inspector_dismiss_on_escape: bool,
    /// The Tools sheet is open on a phone.
    pub phone_tools_open: bool,
    /// What is typed in the Tools sheet's search.
    pub phone_tools_query: String,
    /// The side panel shown as a sheet on a phone last frame.
    pub phone_side_sheet: Option<crate::components::panel::PanelId>,
    /// How much of the bottom of the screen a phone's on-screen keyboard
    /// covers, in points. The web app sets it every frame; 0 elsewhere.
    pub keyboard_inset: f32,
    pub(crate) active_tab_id: u64,
    pub(crate) tabs: Vec<TabSlot>,
    pub(crate) active_tab: usize,
    pub(crate) next_tab_id: u64,
    pub pending_tab_close: Option<PendingTabClose>,
    /// Saving waits for the answer: another program changed the file.
    pub(crate) pending_replace: Option<PendingReplace>,
    /// The app is to quit once unsaved work is dealt with.
    pub(crate) quitting: Option<Quitting>,
    /// Tabs with unsaved changes still to be asked about by a Close Others/All.
    pub(crate) tab_close_queue: Vec<u64>,
    /// Saves the host has not answered yet, by tab id.
    pub(crate) pending_saves: BTreeMap<u64, PendingSave>,
    pub(crate) next_save_id: u64,
    /// Enter was pressed for the blocking dialog this frame.
    pub(crate) dialog_enter: bool,
    pub(crate) platform_requests: Vec<PlatformRequest>,
    pub(crate) library_provider: Option<Arc<dyn LibraryProvider>>,
    /// Makes the simulator `sim.run` uses in each tab; `None` where runs are only asynchronous.
    pub(crate) sim_backend: Option<fn() -> Box<dyn lunarschem_sim::SimBackend>>,
    pub(crate) hdl_backends: Vec<Arc<dyn lunarschem_hdl::HdlBackend>>,
    pub(crate) pdk_vars_override: BTreeMap<String, String>,
    /// Live install status of opt-in lazy-loaded PDK packs (keyed by pack id).
    pub pdk_pack_states: BTreeMap<String, lunarschem_engine::PdkPackStatus>,
    /// Sample id waiting for user confirmation to install its required PDK pack.
    pub pending_pdk_sample: Option<&'static str>,
}

impl Default for LunarSchemUi {
    fn default() -> Self {
        Self::new()
    }
}

impl LunarSchemUi {
    /// Construct a viewer initialized with the first curated built-in sample in Workspace view
    /// (used by headless canvas, editing, and simulation tests). Host apps launch with
    /// [`Self::new_on_home`] or [`Self::new_blank`].
    #[must_use]
    pub fn new() -> Self {
        let mut ui = Self::empty();
        if let Some(first) = builtin_samples().first() {
            ui.load_sample(first);
        }
        ui
    }

    /// Construct a viewer initialized with a clean blank `Untitled.lsch` tab in Workspace view.
    #[must_use]
    pub fn new_blank() -> Self {
        let mut ui = Self::empty();
        ui.new_schematic();
        ui.saved_entry = ui.session.history().current_id();
        ui.view = AppView::Workspace;
        ui
    }

    /// Construct a viewer starting on the Start/Home gallery page with a clean blank tab.
    #[must_use]
    pub fn new_on_home() -> Self {
        let mut ui = Self::new_blank();
        ui.view = AppView::Home;
        ui
    }

    fn empty() -> Self {
        let session = Session::new();
        let saved_entry = session.history().current_id();
        Self {
            session,
            source_path: None,
            saved_entry,
            keep_history: true,
            keeping: kept_history::KeptHistoryState::default(),
            view: AppView::Workspace,
            home_section: HomeSection::Start,
            toolbar_menu: ToolbarMenuState::default(),
            toolbar_prefs: crate::shell::toolbar_prefs::ToolbarPrefs::default(),
            active_tool: ActiveTool::Select,
            wire_draw: WireDrawState::default(),
            place_tool: PlaceToolState::default(),
            paste_tool: None,
            clipboard_snippet: None,
            rubberband_mode: UiRubberbandMode::Off,
            move_rubberband_override: None,
            symbol_draw: SymbolDrawState::default(),
            drag_move: None,
            selected_label: None,
            drag_label: None,
            probe_diff_drag: None,
            theme_id: UiThemeId::default(),
            palette_preset: UiThemeId::default().canvas_palette(),
            palette_override: None,
            typography: TypographyConfig::default(),
            camera: Camera2d::default(),
            show_grid: true,
            show_pins: true,
            show_hidden_text: false,
            show_param_labels: true,
            compact_helpers: false,
            grid_spacing: 10.0,
            navigation: NavigationConfig::default(),
            hidden_layers: Vec::new(),
            layer_drag_target: None,
            show_ai_features: false,
            assistant: AssistantUiState::default(),
            hovered_world: None,
            hovered_hit: HitTarget::None,
            marquee_anchor: None,
            find_replace: FindReplaceState::default(),
            erc_panel: ErcPanelState::default(),
            text_focus: None,
            menu_open: false,
            pointer_held: false,
            command_palette_open: false,
            command_palette_focus_pending: false,
            command_palette_selected: None,
            command_palette_recent: Vec::new(),
            native_menu_bar: false,
            file_host: browser_saves::FileHost::Disk,
            updates: lunarschem_engine::app_update::AppUpdates::default(),
            update_notice: updates::UpdateNoticeState::default(),
            native_commands: Vec::new(),
            preferences_open: false,
            shortcuts_overlay_open: false,
            shortcuts_overlay_query: String::new(),
            focus_inspector_primary_prop: false,
            inspector_dismiss_on_escape: false,
            suppress_tab_focus: false,
            command_palette_query: String::new(),
            component_picker: ComponentPickerState::default(),
            inspector_prop_drafts: BTreeMap::new(),
            inspector_new_key: String::new(),
            inspector_new_value: String::new(),
            source_editor_draft: None,
            source_dialog: None,
            subcircuit_dialog: None,
            path_prompt: None,
            directive_dialog: None,
            component_dialog: None,
            double_click_popup_editor: true,
            docs: docs::DocsLinks::default(),
            connectivity: None,
            selected_net: None,
            inspected_net: None,
            panels: PanelLayout::default(),
            pinned: Vec::new(),
            file_tabs: Vec::new(),
            next_pinned_key: 1,
            loan: None,
            canvas_windows: Vec::new(),
            canvas_window: None,
            focused_canvas_window: None,
            front_dialog: None,
            open_windows: BTreeMap::new(),
            document_geometry: BTreeMap::new(),
            minimized_windows: BTreeSet::new(),
            popup_windows: BTreeSet::new(),
            focused_window: None,
            side_docks: SideDocks::default(),
            netlist_preview: NetlistPreviewState::default(),
            auto_fit_on_sim: true,
            probe_after_sim: true,
            empty_canvas_hint: true,
            show_history_bar: true,
            status_bar: false,
            history_ui: crate::history::HistoryUiState::default(),
            startup_layout: crate::app::startup::StartupLayout::default(),
            sim_ui: SimUiState::default(),
            next_sim_run_id: 1,
            parallel_runs: 1,
            run_choices: BTreeMap::new(),
            run_sheet_open: false,
            web_sim: None,
            python_runner: PythonRunnerUiState::default(),
            script_console: ScriptConsoleUiState::default(),
            digital: DigitalUiState::default(),
            beside: None,
            layout_checks: crate::layout_checks::state::LayoutChecksState::default(),
            open_layouts: crate::layout_checks::open_layouts::OpenLayouts::new(1),
            layout_tool_host: crate::layout_checks::actions::LayoutToolHost(None),
            layout_cells: crate::layout_checks::cells::LayoutCells::default(),
            waveform_ui: WaveformUiState::default(),
            waveform_focused: false,
            waveform_views: std::collections::BTreeMap::new(),
            recent_docs: Vec::new(),
            clock: || 0,
            home_menu_collapsed: false,
            persistence_status: None,
            env_status: HostEnvironmentStatus::desktop_initial(),
            command_line: None,
            workspace_ui: workspace_ui::WorkspaceUi::default(),
            home_ui: HomeUiState::default(),
            toasts: ToastStack::default(),
            last_layout: ShellLayoutSnapshot::default(),
            last_canvas_stats: CanvasPerfStats::default(),
            cached_revision: None,
            scene_cache: None,
            inspector_draft_key: None,
            symbol_inspector_drafts: SymbolInspectorDrafts::default(),
            edited_symbols: BTreeMap::new(),
            model_import: crate::library::model_import::ModelImportState::default(),
            downloaded_models: Vec::new(),
            pending_fit: true,
            fit_settle: None,
            refit_on_viewport_change: true,
            fitted_canvas: None,
            last_narrow_viewport: false,
            input_mode: crate::style::layout::InputMode::Pointer,
            canvas_menu: None,
            canvas_menu_of: None,
            phone_tools_open: false,
            phone_tools_query: String::new(),
            phone_side_sheet: None,
            keyboard_inset: 0.0,
            active_tab_id: 1,
            tabs: vec![TabSlot::Active { id: 1 }],
            active_tab: 0,
            next_tab_id: 2,
            pending_tab_close: None,
            pending_replace: None,
            quitting: None,
            tab_close_queue: Vec::new(),
            pending_saves: BTreeMap::new(),
            next_save_id: 1,
            dialog_enter: false,
            platform_requests: Vec::new(),
            library_provider: None,
            sim_backend: None,
            hdl_backends: Vec::new(),
            pdk_vars_override: BTreeMap::new(),
            pdk_pack_states: BTreeMap::new(),
            pending_pdk_sample: None,
        }
    }

    /// Return whether optional PDK pack `pack_id` is currently installed (either managed
    /// or satisfied by a local library whose name contains its `pdk_name`).
    #[must_use]
    pub fn is_pdk_pack_installed(&self, pack_id: &str) -> bool {
        if matches!(
            self.pdk_pack_states.get(pack_id),
            Some(lunarschem_engine::PdkPackStatus::Installed { .. })
        ) {
            return true;
        }
        let Some(spec) = lunarschem_engine::find_pdk_pack(pack_id) else {
            return false;
        };
        let needle = spec.pdk_name.to_ascii_lowercase();
        let needle_fd = "sky130_fd_pr";
        self.library_provider.as_ref().is_some_and(|provider| {
            provider.libraries().iter().any(|l| {
                let name = l.name.to_ascii_lowercase();
                name.contains(&needle) || (pack_id == "sky130-core" && name.contains(needle_fd))
            })
        })
    }

    /// Update the live status of optional PDK pack `pack_id`. When it becomes `Installed`,
    /// invalidate cached thumbnails and auto-open any sample queued via `pending_pdk_sample`.
    pub fn set_pdk_pack_status(&mut self, pack_id: &str, status: lunarschem_engine::PdkPackStatus) {
        let now_installed = matches!(status, lunarschem_engine::PdkPackStatus::Installed { .. });
        self.pdk_pack_states.insert(pack_id.to_owned(), status);
        if now_installed {
            self.home_ui.clear_thumb_cache();
            self.component_picker.invalidate_cache();
            if let Some(sample_id) = self.pending_pdk_sample.take()
                && let Some(sample) = builtin_samples().iter().find(|s| s.id == sample_id)
            {
                self.open_sample(sample);
            }
        }
    }

    /// Enqueue installation of an optional PDK pack on the host (Desktop download or Web fetch).
    pub fn request_install_pdk_pack(&mut self, pack_id: impl Into<String>) {
        let id = pack_id.into();
        let status = lunarschem_engine::PdkPackStatus::Downloading {
            received: 0,
            total: 0,
        };
        self.pdk_pack_states.insert(id.clone(), status);
        self.platform_requests
            .push(PlatformRequest::InstallPdkPack { pack_id: id });
    }

    /// Enqueue removal of a managed PDK pack from local/browser storage.
    pub fn request_remove_pdk_pack(&mut self, pack_id: impl Into<String>) {
        let id = pack_id.into();
        self.platform_requests
            .push(PlatformRequest::RemovePdkPack { pack_id: id });
    }

    /// Forget a library the browser keeps.
    pub fn request_remove_library(&mut self, name: impl Into<String>) {
        self.platform_requests
            .push(PlatformRequest::RemoveLibrary { name: name.into() });
    }

    /// Give every open and future tab a simulator for `sim.run`, so that an agent can run one
    /// in any of them.
    pub fn set_sim_backend(&mut self, make: fn() -> Box<dyn lunarschem_sim::SimBackend>) {
        self.sim_backend = Some(make);
        self.session.set_sim_backend(Some(make()));
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                tab.session.set_sim_backend(Some(make()));
            }
        }
    }

    /// Give every open and future tab the digital simulators, for the runs an agent asks for.
    pub fn set_hdl_backends(&mut self, backends: Vec<Arc<dyn lunarschem_hdl::HdlBackend>>) {
        self.session.set_hdl_backends(backends.clone());
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                tab.session.set_hdl_backends(backends.clone());
            }
        }
        self.hdl_backends = backends;
    }

    /// Attach or clear an external library provider (PDKs / user dirs) across all open and future tabs.
    pub fn set_library_provider(&mut self, provider: Option<Arc<dyn LibraryProvider>>) {
        self.library_provider = provider.clone();
        self.session.set_library_provider(provider.clone());
        if !self.pdk_vars_override.is_empty() {
            self.session.sync_pdk_vars(&self.pdk_vars_override, true);
        }
        self.scene_cache = None;
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                tab.session.set_library_provider(provider.clone());
                if !self.pdk_vars_override.is_empty() {
                    tab.session.sync_pdk_vars(&self.pdk_vars_override, true);
                }
            }
        }
        self.component_picker.invalidate_cache();
        self.cached_revision = None;
        self.sync_from_revision();
    }

    /// Synchronize host-discovered PDK variables (for example from `sim-bridge` `/health`)
    /// across all open and future workspace tabs.
    pub fn sync_pdk_vars(&mut self, vars: &BTreeMap<String, String>, override_existing: bool) {
        if vars.is_empty() {
            return;
        }
        for (k, v) in vars {
            if override_existing || !self.pdk_vars_override.contains_key(k) {
                self.pdk_vars_override.insert(k.clone(), v.clone());
            }
        }
        self.session.sync_pdk_vars(vars, override_existing);
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                tab.session.sync_pdk_vars(vars, override_existing);
            }
        }
        self.cached_revision = None;
        self.sync_from_revision();
    }

    /// Load a built-in [`BuiltinSample`] (registering its symbols and fitting the view).
    pub fn load_sample(&mut self, sample: &BuiltinSample) {
        for &(sym_name, sym_text) in sample.symbols {
            let _ = self.register_symbol_text(sym_name, sym_text);
        }
        let _ = self.load_document_text(sample.doc_name, sample.text);
        self.cache_active_recent_preview();
    }

    /// Create a fresh empty schematic document via `doc.load`.
    pub fn new_schematic(&mut self) {
        let _ = self.load_document_text("Untitled.lsch", "(lunarschem_sch (version 1))\n");
    }

    /// Arm [`ActiveTool::Place`] with a built-in/library symbol and record it as recent.
    pub fn arm_quick_place(&mut self, symbol: &str) {
        if self.session.document.as_schematic().is_none() || symbol.trim().is_empty() {
            return;
        }
        self.set_tool(ActiveTool::Place);
        if self.active_tool == ActiveTool::Place {
            symbol.clone_into(&mut self.place_tool.symbol);
            self.place_tool.prop_overrides.clear();
            self.component_picker.record_recent(symbol);
        }
    }

    /// Nudge the active selection by `(dx, dy)` using `edit.move`.
    pub fn nudge_selection(&mut self, dx: f64, dy: f64) {
        if self.session.selection.is_empty() {
            return;
        }
        self.commit_move_transform(dx, dy, lunarschem_core::Rotation::Deg0, false);
    }

    /// Register a symbol definition into `session.library` via `Session::execute`.
    pub fn register_symbol_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute(
                "lib.register_symbol",
                &json!({ "name": name, "text": text }),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Register a subcircuit schematic into `session.library` via `Session::execute`.
    pub fn register_schematic_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute(
                "lib.register_schematic",
                &json!({ "name": name, "text": text }),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Load a schematic or symbol document via `doc.load`, sync connectivity, and fit.
    pub fn load_document_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.session
            .execute("doc.load", &json!({ "name": name, "text": text }))
            .map_err(|e| e.to_string())?;
        self.reset_transient_state();
        self.source_path = None;
        self.saved_entry = self.session.history().current_id();
        // A save still running belongs to the replaced document.
        self.pending_saves.remove(&self.active_tab_id);
        self.selected_net = None;
        self.inspected_net = None;
        self.netlist_preview.text = None;
        self.erc_panel.report = None;
        self.erc_panel.report_doc_revision = None;
        self.erc_panel.report_entry_id = None;
        // A newly loaded document is shown, not hidden behind a panel tab.
        self.change_panels(PanelLayout::show_documents);
        self.cached_revision = None;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        if name != "Untitled.lsch" && name != "Untitled.lsym" {
            self.record_recent(name, name);
        }
        Ok(())
    }

    /// Descend into a hierarchical subcircuit instance by name.
    ///
    /// A block made from a Verilog or VHDL module opens its source in the Digital tab.
    pub fn descend_hierarchy(&mut self, instance_name: &str) -> Result<(), String> {
        if self.open_hdl_block_source(instance_name) {
            return Ok(());
        }
        self.session
            .execute("hier.descend", &json!({ "instance": instance_name }))
            .map_err(|e| e.to_string())?;
        self.reset_transient_state();
        self.selected_net = None;
        self.inspected_net = None;
        self.netlist_preview.text = None;
        self.erc_panel.report = None;
        self.erc_panel.report_doc_revision = None;
        self.erc_panel.report_entry_id = None;
        // The sheet changed even if the revision did not: re-query everything.
        self.cached_revision = None;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        Ok(())
    }

    /// Ascend back to the parent schematic sheet.
    pub fn ascend_hierarchy(&mut self) -> Result<(), String> {
        self.session
            .execute("hier.ascend", &json!({}))
            .map_err(|e| e.to_string())?;
        self.reset_transient_state();
        self.selected_net = None;
        self.inspected_net = None;
        self.netlist_preview.text = None;
        self.erc_panel.report = None;
        self.erc_panel.report_doc_revision = None;
        self.erc_panel.report_entry_id = None;
        // The sheet changed even if the revision did not: re-query everything.
        self.cached_revision = None;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        Ok(())
    }

    /// Apply the values typed in the Inspector for `selected`. A field applies its text when it loses the focus,
    /// but a click on another part takes the field away before that.
    fn apply_inspector_drafts(&mut self, selected: &SelectionSet) {
        let Some(sch) = self.session.document.as_schematic() else {
            return;
        };
        let instance = selected.instances.first().and_then(|&at| {
            let props = &sch.instances.get(at)?.props;
            Some(("instance", at, props))
        });
        let wire = || {
            let at = *selected.wires.first()?;
            Some(("wire", at, &sch.wires.get(at)?.props))
        };
        let Some((kind, index, props)) = instance.or_else(wire).filter(|_| selected.len() == 1)
        else {
            return;
        };
        let typed: Vec<(String, String)> = props
            .iter()
            .filter_map(|(key, value)| {
                let draft = self.inspector_prop_drafts.get(key)?;
                (draft != value).then(|| (key.to_owned(), draft.clone()))
            })
            .collect();
        for (key, value) in typed {
            let target = json!({ "kind": kind, "index": index });
            let _ = self.set_property(target, &key, &value);
        }
    }

    /// Keep `inspector_prop_drafts` synchronized with the active single selection & revision.
    pub fn sync_inspector_drafts(&mut self) {
        let key = |session: &Session| {
            (
                session.document_generation(),
                session.revision(),
                session.selection.clone(),
            )
        };
        let now = key(&self.session);
        match self.inspector_draft_key.take() {
            Some(drafted) if drafted == now => {
                self.inspector_draft_key = Some(drafted);
                return;
            }
            // Only the selection changed: a value typed for the part selected before is still its own.
            Some((generation, revision, before)) if (generation, revision) == (now.0, now.1) => {
                self.apply_inspector_drafts(&before);
            }
            _ => {}
        }
        self.inspector_draft_key = Some(key(&self.session));
        self.inspector_prop_drafts.clear();
        sync_symbol_inspector_drafts(self);

        let sel = &self.session.selection;
        let graphics = match &self.session.document {
            Document::Schematic(sch) => &sch.graphics,
            Document::Symbol(sym) => &sym.graphics,
        };

        let props = if sel.is_empty() {
            match &self.session.document {
                Document::Symbol(sym) => Some(&sym.props),
                Document::Schematic(_) => None,
            }
        } else if sel.len() == 1 {
            if let Some(&idx) = sel.lines.first() {
                graphics.lines.get(idx).map(|l| &l.props)
            } else if let Some(&idx) = sel.rects.first() {
                graphics.rects.get(idx).map(|r| &r.props)
            } else if let Some(&idx) = sel.arcs.first() {
                graphics.arcs.get(idx).map(|a| &a.props)
            } else if let Some(&idx) = sel.polygons.first() {
                graphics.polygons.get(idx).map(|p| &p.props)
            } else if let Some(&idx) = sel.texts.first() {
                graphics.texts.get(idx).map(|t| &t.props)
            } else {
                match (&self.session.document, sel) {
                    (Document::Schematic(sch), sel) => {
                        if let Some(&idx) = sel.instances.first() {
                            sch.instances.get(idx).map(|i| &i.props)
                        } else if let Some(&idx) = sel.wires.first() {
                            sch.wires.get(idx).map(|w| &w.props)
                        } else {
                            None
                        }
                    }
                    (Document::Symbol(sym), sel) => sel
                        .pins
                        .first()
                        .and_then(|&idx| sym.pins.get(idx).map(|p| &p.props)),
                }
            }
        } else {
            None
        };
        if let Some(p) = props {
            for (k, v) in p.iter() {
                self.inspector_prop_drafts
                    .insert(k.to_owned(), v.to_owned());
            }
        }
    }

    /// Re-query connectivity and open SPICE preview whenever `Session::revision()` changes.
    pub fn sync_from_revision(&mut self) {
        self.sync_document_generation();
        let rev = self.session.revision();
        if self.cached_revision == Some(rev) {
            return;
        }
        self.cached_revision = Some(rev);
        self.invalidate_pinned_netlists();
        self.grid_spacing = self.session.grid_spacing;
        self.sync_active_symbol_to_other_tabs();
        self.refresh_connectivity();
        if let Some(net_name) = self.selected_net.clone() {
            self.select_net(Some(net_name));
        }
        if self.panel_open_here(PanelId::Netlist) {
            self.refresh_netlist_preview();
        }
    }

    /// Query `Session::execute("net.list", ...)` to refresh cached schematic connectivity.
    pub fn refresh_connectivity(&mut self) {
        if self.session.document.as_schematic().is_none() {
            self.connectivity = None;
            return;
        }
        self.connectivity = self
            .session
            .execute("net.list", &Value::Null)
            .ok()
            .and_then(|val| serde_json::from_value::<UiConnectivityCache>(val).ok());
    }

    /// Select a net by name and inspect its membership via `Session::execute("net.inspect", ...)`.
    pub fn select_net(&mut self, name: Option<String>) {
        self.selected_net = name.clone();
        self.inspected_net = match name {
            Some(ref net_name) => self
                .session
                .execute("net.inspect", &json!({ "name": net_name }))
                .ok()
                .and_then(|val| serde_json::from_value::<UiNetDetails>(val).ok()),
            None => None,
        };
        if self.inspected_net.is_none() {
            self.selected_net = None;
        }
    }

    /// Open the floating Netlist Preview window on `format` and refresh its contents.
    pub fn open_netlist_preview(&mut self, format: NetlistExportFormat) {
        self.netlist_preview.format = format;
        self.open_panel(PanelId::Netlist);
        self.refresh_netlist_preview();
    }

    /// Re-execute the active netlist generator (`netlist.spice`, `netlist.verilog`, or
    /// `netlist.vhdl`) with current format options and update [`NetlistPreviewState`].
    pub fn refresh_netlist_preview(&mut self) {
        let format = self.netlist_preview.format;
        let params = match format {
            NetlistExportFormat::Spice => json!({ "lvs_ignore": self.netlist_preview.spice_lvs }),
            NetlistExportFormat::Verilog => {
                json!({ "verilog_2001": self.netlist_preview.verilog_2001 })
            }
            NetlistExportFormat::Vhdl => json!({}),
        };
        match self.session.execute(format.command_id(), &params) {
            Ok(val) => {
                self.netlist_preview.text = val
                    .get(format.json_text_key())
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                self.netlist_preview.top_name = val
                    .get("top_name")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                self.netlist_preview.unit_count = val
                    .get(format.json_units_key())
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                self.netlist_preview.diagnostic_count = val
                    .get("diagnostics")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                self.netlist_preview.converter_count = val
                    .pointer("/cosim/bridges")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                self.netlist_preview.is_error = false;
            }
            Err(err) => {
                let prefix = format.comment_prefix();
                self.netlist_preview.text = Some(format!(
                    "{prefix} Error generating {} netlist:\n{prefix} {err}",
                    format.label()
                ));
                self.netlist_preview.unit_count = 0;
                self.netlist_preview.diagnostic_count = 0;
                self.netlist_preview.converter_count = 0;
                self.netlist_preview.is_error = true;
            }
        }
    }

    /// Select the active category inside `Home -> Preferences`.
    pub fn set_prefs_category(&mut self, category: crate::PrefsCategory) {
        self.home_ui.prefs_category = category;
    }

    /// Cache the active document's snapshot under its recent ID so `Recents` keeps a live thumbnail.
    pub fn cache_active_recent_preview(&mut self) {
        let key = self
            .source_path
            .as_deref()
            .or(self.session.document_name.as_deref());
        if let Some(id) = key {
            self.home_ui
                .record_recent_document(id, self.session.document.clone());
        }
    }
}
