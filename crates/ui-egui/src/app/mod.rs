// SPDX-License-Identifier: GPL-3.0-or-later
//! Top-level [`FerroSchemUi`] controller synchronizing interactive canvas tools,
//! `L2` `SelectionSet`, bounded `History`, and `Session::revision()`.

pub mod actions;
pub(crate) mod document_panels;
pub(crate) mod escape;
mod open;
pub mod pinned;
pub(crate) mod shortcuts;
pub mod tabs;
pub mod types;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::Rect;
use ferroschem_core::{Document, LayerRole, Point, Symbol};
use ferroschem_engine::{LibraryProvider, SelectionSet, Session};
use ferroschem_render::{
    BoundingBox, Camera2d, IndexedScene, LayerPalette, PalettePreset, Scene2d, SceneOptions,
    ViewportRect,
};
use serde_json::{Value, json};

use crate::app::escape::TextFocus;
use crate::app::pinned::{Loan, PinnedPanel};
use crate::app::tabs::{PendingTabClose, PlatformRequest, TabSlot};
pub use crate::app::types::{
    ActiveTool, AppView, CanvasPerfStats, DragAction, DragMoveState, HomeSection,
    HostEnvironmentStatus, HostRuntimeKind, NavigationConfig, NavigationPreset,
    NetlistExportFormat, NetlistPreviewState, PersistenceStatus, PlaceToolState, PythonRunStatus,
    PythonRunnerUiState, PythonScriptDelivery, RecentDocEntry, RibbonTab, ShellLayoutSnapshot,
    SymbolDrawState, ToolProbeStatus, UiConnectivityCache, UiNetDetails, UiNetSummary, UiPinNet,
    UiPinRef, UiPortSummary, WaveformViewMode, WebBridgeHealth, WebSimBackendMode, WebSimConfig,
    WireDrawState, WireElbowMode,
};
use crate::assistant::panel::AssistantUiState;
use crate::canvas::clipboard::{PasteToolState, UiRubberbandMode};
use crate::canvas::probe::ProbeDiffDrag;
use crate::canvas::{CanvasToolInput, HitTarget, compute_unoccluded_viewport, draw_canvas};
use crate::checks::erc::ErcPanelState;
use crate::checks::find_replace::FindReplaceState;
use crate::components::panel::{FloatingId, PanelId, PanelLayout, WindowGeometry};
use crate::home::samples::{BuiltinSample, builtin_samples};
use crate::home::show_home_page;
use crate::home::thumbs::HomeUiState;
use crate::inspector::show_inspector_card;
use crate::inspector::symbol::{SymbolInspectorDrafts, sync_symbol_inspector_drafts};
use crate::library::browser::show_browser_card;
use crate::library::component_picker::{ComponentPickerState, show_component_picker};
use crate::script::console::ScriptConsoleUiState;
use crate::shell::command_palette::show_command_palette;
use crate::shell::panels_ui::{
    InspectorDock, restack_floating, show_docks, show_floating, show_panel_tab,
};
use crate::shell::pinned_ui::show_pinned;
use crate::shell::windows_ui::show_panel_windows;
use crate::shell::{
    show_bottom_nav_pill, show_floating_ribbon, show_history_scrubber,
    show_pending_tab_close_modal, show_top_app_bar,
};
use crate::sim::panel::SimUiState;
use crate::style::theme::{UiTheme, UiThemeId};
use crate::style::typography::{CodeFontFamily, TypographyConfig, UiFontFamily};
use crate::waveform::state::WaveformUiState;

type SceneCacheKey = (u64, PalettePreset, bool, bool);

/// Complete framework-hosted `egui` viewer & editor state shared by desktop (`eframe`),
/// web (`wasm32`), and Tier 2 headless `egui::Context` tests.
pub struct FerroSchemUi {
    pub session: Session,
    pub source_path: Option<String>,
    pub saved_cursor: usize,
    pub view: AppView,
    pub home_section: HomeSection,
    pub ribbon_tab: RibbonTab,
    pub active_tool: ActiveTool,
    pub wire_draw: WireDrawState,
    pub place_tool: PlaceToolState,
    pub paste_tool: Option<PasteToolState>,
    pub clipboard_snippet: Option<String>,
    pub rubberband_mode: UiRubberbandMode,
    pub symbol_draw: SymbolDrawState,
    pub drag_move: Option<DragMoveState>,
    pub probe_diff_drag: Option<ProbeDiffDrag>,
    pub theme_id: UiThemeId,
    pub palette_preset: PalettePreset,
    pub typography: TypographyConfig,
    pub camera: Camera2d,
    pub show_grid: bool,
    pub show_pins: bool,
    pub show_hidden_text: bool,
    pub grid_spacing: f64,
    pub navigation: NavigationConfig,
    pub hidden_layers: Vec<LayerRole>,
    pub layer_drag_target: Option<bool>,
    pub browser_collapsed: bool,
    pub inspector_collapsed: bool,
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
    pub command_palette_open: bool,
    pub command_palette_focus_pending: bool,
    pub command_palette_query: String,
    pub component_picker: ComponentPickerState,
    pub inspector_prop_drafts: BTreeMap<String, String>,
    pub inspector_new_key: String,
    pub inspector_new_value: String,
    pub connectivity: Option<UiConnectivityCache>,
    pub selected_net: Option<String>,
    pub inspected_net: Option<UiNetDetails>,
    /// Open / collapsed / position of every workspace panel.
    pub panels: PanelLayout,
    /// Copies of panels that stay with one document each.
    pub(crate) pinned: Vec<PinnedPanel>,
    pub(crate) next_pinned_key: u64,
    /// Set while a pinned panel is being drawn.
    pub(crate) loan: Option<Loan>,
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
    /// Set while the right dock is in use.
    pub(crate) inspector_dock: Option<InspectorDock>,
    pub netlist_preview: NetlistPreviewState,
    pub auto_fit_on_sim: bool,
    pub sim_ui: SimUiState,
    /// Shared by every tab.
    pub(crate) next_sim_run_id: u64,
    pub web_sim: Option<WebSimConfig>,
    pub python_runner: PythonRunnerUiState,
    pub script_console: ScriptConsoleUiState,
    pub waveform_ui: WaveformUiState,
    pub recent_docs: Vec<RecentDocEntry>,
    pub persistence_status: Option<PersistenceStatus>,
    pub env_status: HostEnvironmentStatus,
    pub(crate) home_ui: HomeUiState,
    pub last_command_error: Option<String>,
    pub last_layout: ShellLayoutSnapshot,
    pub last_canvas_stats: CanvasPerfStats,
    pub(crate) cached_revision: Option<u64>,
    pub(crate) scene_cache: Option<(SceneCacheKey, Arc<IndexedScene>)>,
    pub(crate) inspector_draft_key: Option<(u64, SelectionSet)>,
    pub(crate) symbol_inspector_drafts: SymbolInspectorDrafts,
    pub(crate) edited_symbols: BTreeMap<String, Symbol>,
    pub(crate) pending_fit: bool,
    pub(crate) refit_on_viewport_change: bool,
    pub(crate) fitted_canvas_size: Option<(f32, f32)>,
    pub(crate) last_narrow_viewport: bool,
    pub(crate) active_tab_id: u64,
    pub(crate) tabs: Vec<TabSlot>,
    pub(crate) active_tab: usize,
    pub(crate) next_tab_id: u64,
    pub pending_tab_close: Option<PendingTabClose>,
    pub(crate) platform_requests: Vec<PlatformRequest>,
    pub(crate) library_provider: Option<Arc<dyn LibraryProvider>>,
    pub(crate) pdk_vars_override: BTreeMap<String, String>,
}

impl Default for FerroSchemUi {
    fn default() -> Self {
        Self::new()
    }
}

impl FerroSchemUi {
    /// Construct a viewer initialized with the first curated built-in sample in Workspace view.
    #[must_use]
    pub fn new() -> Self {
        let mut ui = Self::empty();
        if let Some(first) = builtin_samples().first() {
            ui.load_sample(first);
        }
        ui
    }

    /// Construct a viewer starting on the Start/Home gallery page.
    #[must_use]
    pub fn new_on_home() -> Self {
        let mut ui = Self::new();
        ui.view = AppView::Home;
        ui
    }

    fn empty() -> Self {
        Self {
            session: Session::new(),
            source_path: None,
            saved_cursor: 0,
            view: AppView::Workspace,
            home_section: HomeSection::Start,
            ribbon_tab: RibbonTab::View,
            active_tool: ActiveTool::Select,
            wire_draw: WireDrawState::default(),
            place_tool: PlaceToolState::default(),
            paste_tool: None,
            clipboard_snippet: None,
            rubberband_mode: UiRubberbandMode::Orthogonal,
            symbol_draw: SymbolDrawState::default(),
            drag_move: None,
            probe_diff_drag: None,
            theme_id: UiThemeId::FerroDark,
            palette_preset: PalettePreset::DarkIc,
            typography: TypographyConfig::default(),
            camera: Camera2d::default(),
            show_grid: true,
            show_pins: true,
            show_hidden_text: false,
            grid_spacing: 10.0,
            navigation: NavigationConfig::default(),
            hidden_layers: Vec::new(),
            layer_drag_target: None,
            browser_collapsed: false,
            inspector_collapsed: false,
            show_ai_features: false,
            assistant: AssistantUiState::default(),
            hovered_world: None,
            hovered_hit: HitTarget::None,
            marquee_anchor: None,
            find_replace: FindReplaceState::default(),
            erc_panel: ErcPanelState::default(),
            text_focus: None,
            menu_open: false,
            command_palette_open: false,
            command_palette_focus_pending: false,
            command_palette_query: String::new(),
            component_picker: ComponentPickerState::default(),
            inspector_prop_drafts: BTreeMap::new(),
            inspector_new_key: String::new(),
            inspector_new_value: String::new(),
            connectivity: None,
            selected_net: None,
            inspected_net: None,
            panels: PanelLayout::default(),
            pinned: Vec::new(),
            next_pinned_key: 1,
            loan: None,
            front_dialog: None,
            open_windows: BTreeMap::new(),
            document_geometry: BTreeMap::new(),
            minimized_windows: BTreeSet::new(),
            popup_windows: BTreeSet::new(),
            focused_window: None,
            inspector_dock: None,
            netlist_preview: NetlistPreviewState::default(),
            auto_fit_on_sim: true,
            sim_ui: SimUiState::default(),
            next_sim_run_id: 1,
            web_sim: None,
            python_runner: PythonRunnerUiState::default(),
            script_console: ScriptConsoleUiState::default(),
            waveform_ui: WaveformUiState::default(),
            recent_docs: Vec::new(),
            persistence_status: None,
            env_status: HostEnvironmentStatus::desktop_initial(),
            home_ui: HomeUiState::default(),
            last_command_error: None,
            last_layout: ShellLayoutSnapshot::default(),
            last_canvas_stats: CanvasPerfStats::default(),
            cached_revision: None,
            scene_cache: None,
            inspector_draft_key: None,
            symbol_inspector_drafts: SymbolInspectorDrafts::default(),
            edited_symbols: BTreeMap::new(),
            pending_fit: true,
            refit_on_viewport_change: true,
            fitted_canvas_size: None,
            last_narrow_viewport: false,
            active_tab_id: 1,
            tabs: vec![TabSlot::Active { id: 1 }],
            active_tab: 0,
            next_tab_id: 2,
            pending_tab_close: None,
            platform_requests: Vec::new(),
            library_provider: None,
            pdk_vars_override: BTreeMap::new(),
        }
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
        let _ = self.load_document_text("Untitled.fsch", "(ferroschem_sch (version 1))\n");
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
        self.saved_cursor = self.session.history().cursor();
        self.selected_net = None;
        self.inspected_net = None;
        self.netlist_preview.text = None;
        self.erc_panel.report = None;
        self.erc_panel.report_doc_revision = None;
        // A newly loaded document is shown, not hidden behind a panel tab.
        self.change_panels(PanelLayout::show_documents);
        self.cached_revision = None;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        self.record_recent(name, name);
        Ok(())
    }

    /// Descend into a hierarchical subcircuit instance by name.
    pub fn descend_hierarchy(&mut self, instance_name: &str) -> Result<(), String> {
        self.session
            .execute("hier.descend", &json!({ "instance": instance_name }))
            .map_err(|e| e.to_string())?;
        self.reset_transient_state();
        self.selected_net = None;
        self.inspected_net = None;
        self.netlist_preview.text = None;
        self.erc_panel.report = None;
        self.erc_panel.report_doc_revision = None;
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
        // The sheet changed even if the revision did not: re-query everything.
        self.cached_revision = None;
        self.sync_from_revision();
        self.pending_fit = true;
        self.refit_on_viewport_change = true;
        Ok(())
    }

    /// Keep `inspector_prop_drafts` synchronized with the active single selection & revision.
    pub fn sync_inspector_drafts(&mut self) {
        let key = (self.session.revision(), self.session.selection.clone());
        if self.inspector_draft_key.as_ref() == Some(&key) {
            return;
        }
        self.inspector_draft_key = Some(key);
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
                self.netlist_preview.is_error = true;
            }
        }
    }

    /// Switch the outer UI chrome theme without altering the schematic canvas palette.
    pub fn set_theme(&mut self, id: UiThemeId) {
        self.theme_id = id;
    }

    /// Cycle through built-in UI chrome themes.
    pub fn cycle_theme(&mut self) {
        let all = UiThemeId::all();
        let cur = all.iter().position(|&t| t == self.theme_id).unwrap_or(0);
        let next = all.get((cur + 1) % all.len()).copied().unwrap_or_default();
        self.theme_id = next;
    }

    /// Switch the schematic canvas palette independently of the UI chrome theme.
    pub fn set_palette(&mut self, preset: PalettePreset) {
        self.palette_preset = preset;
    }

    /// Parse a persisted palette slug (`dark_ic`, `light_cad`, `paper`) and apply it.
    pub fn set_palette_slug(&mut self, raw: &str) -> bool {
        let parsed = match raw.trim().to_ascii_lowercase().as_str() {
            "dark_ic" | "dark ic" | "dark" => Some(PalettePreset::DarkIc),
            "light_cad" | "light cad" | "light" => Some(PalettePreset::LightCad),
            "paper" => Some(PalettePreset::Paper),
            _ => None,
        };
        if let Some(preset) = parsed {
            self.set_palette(preset);
            true
        } else {
            false
        }
    }

    /// Set the active UI font family.
    pub fn set_ui_font(&mut self, font: UiFontFamily) {
        self.typography.ui_font = font;
    }

    /// Set the active monospace code font family.
    pub fn set_code_font(&mut self, font: CodeFontFamily) {
        self.typography.code_font = font;
    }

    /// Set the base UI font size (clamped to `[12.0, 20.0]`).
    pub fn set_ui_font_size(&mut self, size: f32) {
        self.typography.set_ui_size(size);
    }

    /// Set the monospace code font size (clamped to `[11.0, 18.0]`).
    pub fn set_code_font_size(&mut self, size: f32) {
        self.typography.set_code_size(size);
    }

    /// Reset all typography preferences back to defaults.
    pub fn reset_typography(&mut self) {
        self.typography.reset();
    }

    /// Build and cache the spatially-indexed [`IndexedScene`] using the active document,
    /// library, and palette, returning a cheap `Arc` clone with zero display-list copying.
    #[must_use]
    pub fn current_indexed_scene(&mut self) -> Arc<IndexedScene> {
        let key = (
            self.session.revision(),
            self.palette_preset,
            self.show_hidden_text,
            self.show_pins,
        );
        if let Some((cached_key, cached_indexed)) = &self.scene_cache
            && *cached_key == key
        {
            return Arc::clone(cached_indexed);
        }
        let palette = LayerPalette::from_preset(self.palette_preset);
        let scene = self.session.build_evaluated_scene(
            &palette,
            &SceneOptions {
                show_hidden_text: self.show_hidden_text,
                show_pins: self.show_pins,
            },
        );
        let resolver = self.session.resolver();
        let indexed = Arc::new(IndexedScene::build(
            scene,
            &self.session.document,
            &resolver,
        ));
        self.scene_cache = Some((key, Arc::clone(&indexed)));
        indexed
    }

    /// Build the current [`Scene2d`] display list using the active document, library, and palette,
    /// evaluating inline `tcleval(...)` / `lua(...)` expressions and caching by revision + view flags.
    #[must_use]
    pub fn current_scene(&mut self) -> Scene2d {
        self.current_indexed_scene().scene.clone()
    }

    /// Fit the active design inside the latest unoccluded canvas rectangle (or full viewport).
    pub fn fit_to_view(&mut self) {
        let indexed = self.current_indexed_scene();
        let Some(bounds) = indexed.scene.bounds.or_else(|| {
            BoundingBox::from_points(Point::new(-160.0, -120.0), Point::new(160.0, 120.0))
        }) else {
            return;
        };
        let Some(vp) = self.last_layout.unoccluded_rect.or_else(|| {
            self.last_layout.canvas_rect.and_then(|r| {
                ViewportRect::new(
                    f64::from(r.left()),
                    f64::from(r.top()),
                    f64::from(r.width().max(1.0)),
                    f64::from(r.height().max(1.0)),
                )
            })
        }) else {
            self.pending_fit = true;
            self.refit_on_viewport_change = true;
            return;
        };
        self.camera.fit_to_bounds(&bounds, vp, 36.0);
        self.pending_fit = false;
        self.refit_on_viewport_change = true;
        self.fitted_canvas_size = self
            .last_layout
            .canvas_rect
            .map(|r| (r.width(), r.height()));
    }

    /// Zoom around the center of the unoccluded viewport.
    pub fn zoom_center(&mut self, factor: f64) {
        self.refit_on_viewport_change = false;
        if let Some(vp) = self.last_layout.unoccluded_rect {
            self.camera.zoom_at_screen_point(factor, vp.center());
        } else {
            self.camera.set_zoom(self.camera.zoom * factor);
        }
    }

    /// Enable Web-specific simulation backend preferences (`ngspice-wasm` / `sim-bridge` / `.raw`).
    ///
    /// Called by `apps/ferroschem-web`; native desktop keeps `web_sim` as `None`.
    pub fn enable_web_sim(&mut self) {
        self.web_sim.get_or_insert_with(WebSimConfig::default);
        self.env_status = HostEnvironmentStatus::web_initial();
    }

    /// Update the host-projected [`HostEnvironmentStatus`] snapshot.
    pub fn set_environment_status(&mut self, status: HostEnvironmentStatus) {
        self.env_status = status;
    }

    /// Ask the host runner to refresh live toolchain & connection telemetry asynchronously.
    pub fn request_refresh_environment_status(&mut self) {
        self.env_status.probing = true;
        self.platform_requests
            .push(PlatformRequest::RefreshEnvironmentStatus);
    }

    /// Enqueue [`PlatformRequest::TestSimBridge`] for the configured Web `sim-bridge` URL.
    pub fn request_test_sim_bridge(&mut self) {
        let Some(cfg) = self.web_sim.as_mut() else {
            return;
        };
        let url = cfg.bridge_url.trim().to_owned();
        cfg.bridge_health = WebBridgeHealth::Checking;
        self.platform_requests
            .push(PlatformRequest::TestSimBridge { url });
    }

    /// Deliver the asynchronous `/health` probe result from [`PlatformRequest::TestSimBridge`].
    pub fn deliver_sim_bridge_health(&mut self, result: Result<String, String>) {
        let Some(cfg) = self.web_sim.as_mut() else {
            return;
        };
        cfg.bridge_health = match result {
            Ok(version) => WebBridgeHealth::Connected { version },
            Err(message) => WebBridgeHealth::Failed { message },
        };
    }

    /// Request the host to run an opt-in local Python script (`path: None` prompts on Desktop).
    pub fn request_run_python_script(&mut self, path: Option<String>, timeout_ms: u64) -> u64 {
        if let Some(prev_id) = self.python_runner.active_run_id.take() {
            self.platform_requests
                .push(PlatformRequest::CancelPythonScript { run_id: prev_id });
        }
        let run_id = self.python_runner.next_run_id;
        self.python_runner.next_run_id = self.python_runner.next_run_id.saturating_add(1);
        self.python_runner.active_run_id = Some(run_id);
        let script_name = path
            .as_deref()
            .map(crate::app::tabs::file_name_from_path)
            .unwrap_or("script.py")
            .to_owned();
        self.python_runner.status = PythonRunStatus::Running {
            run_id,
            script_name,
        };
        self.platform_requests
            .push(PlatformRequest::RunPythonScript {
                run_id,
                path,
                timeout_ms,
            });
        run_id
    }

    /// Update the displayed script name once the host OS file dialog picks a `.py` file.
    pub fn update_python_run_script_name(&mut self, run_id: u64, name: &str) {
        if let PythonRunStatus::Running {
            run_id: active_id,
            script_name,
        } = &mut self.python_runner.status
            && *active_id == run_id
        {
            *script_name = name.to_owned();
        }
    }

    /// Reset Python runner state back to `Idle` when the user cancels the OS file picker.
    pub fn cancel_python_script_selection(&mut self, run_id: u64) {
        if self.python_runner.active_run_id == Some(run_id) {
            self.python_runner.active_run_id = None;
            self.python_runner.status = PythonRunStatus::Idle;
        }
    }

    /// Cancel an in-flight Desktop `.py` script run, if any.
    pub fn request_cancel_python_script(&mut self) {
        if let Some(run_id) = self.python_runner.active_run_id.take() {
            self.platform_requests
                .push(PlatformRequest::CancelPythonScript { run_id });
            self.python_runner.status = PythonRunStatus::Idle;
        }
    }

    /// Deliver the asynchronous result of [`PlatformRequest::RunPythonScript`].
    pub fn deliver_python_script_result(
        &mut self,
        run_id: u64,
        outcome: Result<PythonScriptDelivery, String>,
    ) {
        if self.python_runner.active_run_id != Some(run_id) {
            return;
        }
        self.python_runner.active_run_id = None;
        self.script_console.log_python_outcome(run_id, &outcome);
        self.python_runner.status = match outcome {
            Ok(delivery) => PythonRunStatus::Completed(delivery),
            Err(message) => PythonRunStatus::Failed { message },
        };
    }

    /// Render one immediate-mode UI frame into `ctx`.
    pub fn ui(&mut self, ctx: &egui::Context) {
        self.panels.set_os_windows(!ctx.embed_viewports());
        self.settle_document_panels();
        self.sync_from_revision();

        let theme = UiTheme::from_id(self.theme_id);
        theme.apply(ctx);
        self.typography.apply(ctx);

        self.handle_keyboard_shortcuts(ctx);
        // Decided before drawing, so that closing one dialog does not pass the
        // same press of Enter on to the next.
        self.front_dialog = self.front_axis_dialog();

        let mut layout = ShellLayoutSnapshot::default();
        match self.view {
            AppView::Home => {
                show_home_page(self, ctx, &theme, &mut layout);
                let toast_bounds = layout.canvas_rect.unwrap_or_else(|| ctx.screen_rect());
                self.show_main_error_toast(ctx, &theme, toast_bounds, &mut layout);
            }
            AppView::Workspace => self.show_workspace(ctx, &theme, &mut layout),
        }
        show_pending_tab_close_modal(self, ctx, &theme, &mut layout);
        self.remember_for_escape(ctx);
        self.last_layout = layout;
        // Last, so that their bodies see this frame's main window.
        show_panel_windows(self, ctx, &theme);
    }

    fn show_workspace(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
    ) {
        self.sync_dock_inspector();
        show_top_app_bar(self, ctx, theme, layout);
        if let Some(id) = self.active_panel_tab() {
            // Overlays drawn over the tab are kept inside the space below the top bar.
            let bounds = show_panel_tab(self, ctx, theme, id, layout);
            show_floating(self, ctx, theme, PanelId::ScriptConsole, bounds, layout);
            show_pinned(self, ctx, theme, bounds, layout);
            restack_floating(self, ctx);
            show_command_palette(self, ctx, theme, bounds, layout);
            self.show_main_error_toast(ctx, theme, bounds, layout);
            show_probe_toast(self, ctx, theme, bounds, layout);
            return;
        }

        show_history_scrubber(self, ctx, theme, layout);
        let docked = show_docks(self, ctx, theme, layout);

        let op_badges = self.compute_op_badges();
        let show_op_badges = self.sim_ui.show_op_badges;
        let indexed = self.current_indexed_scene();
        let mut canvas_rect_captured = Rect::NOTHING;
        let mut canvas_out = crate::canvas::CanvasOutput::default();
        let resolver = self.session.resolver();
        let active_hier_path = self.session.hier_path();

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                canvas_rect_captured = ui.available_rect_before_wrap();
                canvas_out = draw_canvas(
                    ui,
                    &indexed,
                    &mut self.camera,
                    &self.session.document,
                    &resolver,
                    &self.hidden_layers,
                    self.show_grid,
                    CanvasToolInput {
                        active_tool: self.active_tool,
                        snap_to_grid: self.session.snap_to_grid,
                        grid_spacing: self.grid_spacing,
                        navigation: self.navigation,
                        selection: &self.session.selection,
                        marquee_anchor: &mut self.marquee_anchor,
                        wire_draw: &mut self.wire_draw,
                        place_tool: &self.place_tool,
                        paste_tool: self.paste_tool.as_ref(),
                        rubberband_mode: self.rubberband_mode,
                        symbol_draw: &mut self.symbol_draw,
                        drag_move: &mut self.drag_move,
                        probe_diff_drag: &mut self.probe_diff_drag,
                        connectivity: self.connectivity.as_ref(),
                        highlighted_nets: self.session.highlighted_nets(),
                        selected_net: self.selected_net.as_deref(),
                        op_badges: &op_badges,
                        show_op_badges,
                        erc_panel: &self.erc_panel,
                        active_hier_path: &active_hier_path,
                        docked,
                    },
                );
                layout.register("canvas.viewport");
            });

        let is_narrow = canvas_rect_captured.width() < 760.0;
        if is_narrow && !self.last_narrow_viewport {
            self.inspector_collapsed = true;
            if canvas_rect_captured.width() < 680.0 {
                self.browser_collapsed = true;
            }
        }
        self.last_narrow_viewport = is_narrow;

        self.hovered_world = canvas_out.hovered_world;
        self.hovered_hit = canvas_out.hovered_hit;
        self.last_canvas_stats = canvas_out.perf_stats;
        if canvas_out.panned || canvas_out.zoomed {
            self.refit_on_viewport_change = false;
        }
        if let Some((hit, shift)) = canvas_out.clicked_hit {
            self.select_hit(hit, shift);
        }
        if let Some(probe_req) = canvas_out.probe_request {
            self.handle_probe_request(probe_req);
        }
        if let Some((a, b, crossing, shift)) = canvas_out.marquee_box {
            self.select_box(a, b, crossing, shift);
        }
        if let Some((a, b, elbow)) = canvas_out.wire_commit {
            self.commit_wire(a, b, elbow);
        }
        if let Some(pos) = canvas_out.place_commit {
            self.commit_place(pos);
        }
        if let Some((pos, keep_tool)) = canvas_out.paste_commit {
            self.commit_paste_at(pos, keep_tool);
        }
        self.commit_draw_commits(canvas_out.draw_commits);
        if let Some((dx, dy, rot, flip)) = canvas_out.move_commit {
            self.commit_move_transform(dx, dy, rot, flip);
        }
        if canvas_out.cancel_tool_step {
            if self.wire_draw.start.is_some() {
                self.wire_draw.start = None;
            } else if self.symbol_draw.has_in_progress() {
                self.symbol_draw.clear_in_progress();
            } else {
                self.set_tool(ActiveTool::Select);
            }
        }
        layout.canvas_rect = Some(canvas_rect_captured);

        show_floating_ribbon(self, ctx, theme, canvas_rect_captured, layout);
        let left_w = show_browser_card(self, ctx, theme, canvas_rect_captured, layout);
        let inspector_w = show_inspector_card(self, ctx, theme, canvas_rect_captured, layout);
        // The Assistant comes first so that other panels can keep clear of it.
        show_floating(
            self,
            ctx,
            theme,
            PanelId::Assistant,
            canvas_rect_captured,
            layout,
        );
        let right_w = inspector_w + self.assistant_inset(layout);
        show_bottom_nav_pill(self, ctx, theme, canvas_rect_captured, layout);
        let canvas = canvas_rect_captured;
        show_floating(self, ctx, theme, PanelId::Netlist, canvas, layout);
        show_floating(self, ctx, theme, PanelId::FindReplace, canvas, layout);
        show_floating(self, ctx, theme, PanelId::Erc, canvas, layout);
        show_floating(self, ctx, theme, PanelId::SimSetup, canvas, layout);
        show_floating(self, ctx, theme, PanelId::ScriptConsole, canvas, layout);
        show_pinned(self, ctx, theme, canvas, layout);
        show_command_palette(self, ctx, theme, canvas_rect_captured, layout);
        show_component_picker(self, ctx, theme, canvas_rect_captured, layout);
        show_floating(self, ctx, theme, PanelId::Waveforms, canvas, layout);
        restack_floating(self, ctx);
        self.show_main_error_toast(ctx, theme, canvas_rect_captured, layout);
        show_probe_toast(self, ctx, theme, canvas_rect_captured, layout);

        let top_inset = layout
            .ribbon_rect
            .map_or(52.0, |r| (r.bottom() - canvas_rect_captured.top()) + 8.0);
        let bottom_inset = layout
            .nav_pill_rect
            .map_or(52.0, |r| (canvas_rect_captured.bottom() - r.top()) + 8.0);
        layout.unoccluded_rect = compute_unoccluded_viewport(
            canvas_rect_captured,
            top_inset,
            bottom_inset,
            left_w,
            right_w,
        );

        let curr_canvas_size = (canvas_rect_captured.width(), canvas_rect_captured.height());
        let canvas_resized = match self.fitted_canvas_size {
            Some((pw, ph)) => {
                (pw - curr_canvas_size.0).abs() > 8.0 || (ph - curr_canvas_size.1).abs() > 8.0
            }
            None => true,
        };

        let fit_bounds = indexed.scene.bounds.or_else(|| {
            BoundingBox::from_points(Point::new(-160.0, -120.0), Point::new(160.0, 120.0))
        });
        if (self.pending_fit || (self.refit_on_viewport_change && canvas_resized))
            && let (Some(fit_bounds), Some(vp)) = (fit_bounds, layout.unoccluded_rect)
        {
            self.camera.fit_to_bounds(&fit_bounds, vp, 36.0);
            self.pending_fit = false;
            self.fitted_canvas_size = Some(curr_canvas_size);
            ctx.request_repaint();
        }
    }

    /// The error toast, unless the panel window in use is showing it.
    fn show_main_error_toast(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        bounds: Rect,
        layout: &mut ShellLayoutSnapshot,
    ) {
        let main_focused = ctx.input(|i| i.viewport().focused) == Some(true);
        if main_focused || self.focused_window.is_none() {
            show_error_toast(self, ctx, theme, bounds, layout);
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

    /// Record a document at the front of the Start/Home page `Recent` list (deduplicated, max 12).
    pub fn record_recent(&mut self, id: impl Into<String>, name: impl Into<String>) {
        let id = id.into();
        let name = name.into();
        if id.trim().is_empty() || name.trim().is_empty() {
            return;
        }
        // If we are upgrading a bare filename entry to a full path (same display name),
        // avoid keeping a duplicate bare entry underneath the full path.
        self.recent_docs
            .retain(|existing| existing.id != id && !(existing.id == name && id != name));
        self.home_ui
            .record_recent_document(&id, self.session.document.clone());
        self.recent_docs.insert(0, RecentDocEntry::new(id, name));
        self.recent_docs.truncate(12);
    }

    /// Replace the Start/Home page `Recent` list (e.g., when hydrating persisted entries on web).
    pub fn set_recent_docs(&mut self, entries: Vec<RecentDocEntry>) {
        self.recent_docs.clear();
        for entry in entries {
            if entry.id.trim().is_empty() || entry.name.trim().is_empty() {
                continue;
            }
            if self.recent_docs.iter().any(|e| e.id == entry.id) {
                continue;
            }
            self.recent_docs.push(entry);
            if self.recent_docs.len() >= 12 {
                break;
            }
        }
    }
}

pub(crate) fn show_error_toast(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    bounds_rect: egui::Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(msg) = ui_state.last_command_error.clone() else {
        return;
    };
    let bottom_y = layout
        .nav_pill_rect
        .map_or(bounds_rect.bottom() - 20.0, |r| r.top() - 8.0);
    let offset = egui::Vec2::new(
        bounds_rect.center().x - ctx.screen_rect().center().x,
        bottom_y - ctx.screen_rect().bottom(),
    );
    let max_toast_w = (bounds_rect.width() - 48.0).clamp(200.0, 620.0);
    let area = egui::Area::new(egui::Id::new("command_error_toast"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_BOTTOM, offset)
        .show(ctx, |ui| {
            theme.pill_frame().show(ui, |ui| {
                ui.set_max_width(max_toast_w);
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(msg).color(theme.danger)).wrap());
                    let close_resp = crate::style::icons::icon_button(
                        ui,
                        crate::style::icons::IconId::Close,
                        "Dismiss error",
                        theme.text_muted,
                        true,
                    );
                    if close_resp.clicked() {
                        ui_state.last_command_error = None;
                    }
                    layout.register_rect("toast.error.close", close_resp.rect);
                });
            });
        });
    layout.error_toast_rect = Some(area.response.rect);
}

fn show_probe_toast(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    bounds_rect: egui::Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some((msg, ttl)) = ui_state.waveform_ui.probe_toast.clone() else {
        return;
    };
    if ttl == 0 {
        ui_state.waveform_ui.probe_toast = None;
        return;
    }
    ui_state.waveform_ui.probe_toast = Some((msg.clone(), ttl.saturating_sub(1)));
    let bottom_y = layout
        .error_toast_rect
        .map(|r| r.top() - 8.0)
        .or_else(|| layout.nav_pill_rect.map(|r| r.top() - 8.0))
        .unwrap_or(bounds_rect.bottom() - 56.0);
    let offset = egui::Vec2::new(
        bounds_rect.center().x - ctx.screen_rect().center().x,
        bottom_y - ctx.screen_rect().bottom(),
    );
    let area = egui::Area::new(egui::Id::new("waveform_probe_toast"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_BOTTOM, offset)
        .show(ctx, |ui| {
            theme.pill_frame().show(ui, |ui| {
                ui.label(egui::RichText::new(msg).color(theme.accent));
            });
        });
    layout.register_rect("toast.probe", area.response.rect);
}
