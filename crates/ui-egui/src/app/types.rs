// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared UI shell state enums, interactive tool states, layout snapshots, and
//! engine connectivity DTOs for [`crate::app::LunarSchemUi`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::app::host_keys::{command_names, key_host};
use crate::components::panel::PanelPlacement;
use egui::Rect;
use lunarschem_core::{LayerRole, PinDirection, Point, Rotation};
use lunarschem_render::ViewportRect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One clickable entry in the Start/Home page `Recent` list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentDocEntry {
    /// Stable host-resolvable identifier (full filesystem path on desktop,
    /// storage document ID on web, or built-in sample filename).
    pub id: String,
    /// Short human-friendly display label rendered in the Start page list.
    pub name: String,
    /// When it was last opened or saved, in Unix seconds; 0 when unknown.
    #[serde(default)]
    pub opened_at: u64,
    /// Pinned entries come first and are never dropped for newer ones.
    #[serde(default)]
    pub pinned: bool,
    /// The design is kept in the browser's storage, so it stays on the list until it is deleted.
    #[serde(default)]
    pub in_browser: bool,
    /// The host found no file at `id` when Home last checked. Not stored.
    #[serde(skip)]
    pub missing: bool,
}

impl RecentDocEntry {
    /// Construct a recent-document entry from its stable `id` and display `name`.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            opened_at: 0,
            pinned: false,
            in_browser: false,
            missing: false,
        }
    }
}

/// Active top-level page in the LunarSchem UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppView {
    Home,
    #[default]
    Workspace,
}

/// Active left-sidebar tab on the Start/Home page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeSection {
    #[default]
    Start,
    Recents,
    Examples,
    Libraries,
    /// The open workspace: its files, settings and problems.
    Workspace,
    Environment,
    Preferences,
    Shortcuts,
    About,
}

/// A menu in the floating toolbar's menu row (ADR 0015).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMenu {
    /// `Schematic`, or `Symbol` in a symbol document.
    Document,
    View,
    Edit,
    Inspect,
    Simulate,
}

/// Which toolbar menu is open and which item has the keyboard. Each canvas
/// window keeps its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ToolbarMenuState {
    pub open: Option<ToolMenu>,
    /// Index of the item the arrow keys moved to.
    pub cursor: Option<usize>,
    /// The customise popover is open.
    pub customise: bool,
    /// The quick bar's overflow menu is open.
    pub overflow: bool,
}

/// Active interactive canvas tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveTool {
    #[default]
    Select,
    BoxSelect,
    Wire,
    Place,
    Paste,
    Move,
    Probe,
    DrawPin,
    DrawLine,
    DrawRect,
    DrawArc,
    DrawPolygon,
    DrawText,
}

/// Display layout mode for the interactive LunarWave Waveform Viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WaveformViewMode {
    #[default]
    Closed,
    SplitRight,
    SplitBottom,
    Floating,
    FullPage,
    /// In an OS window of its own.
    Window,
}

impl WaveformViewMode {
    /// The panel placement of an open viewer; `None` when closed.
    #[must_use]
    pub const fn placement(self) -> Option<PanelPlacement> {
        match self {
            Self::Closed => None,
            Self::SplitRight => Some(PanelPlacement::DockRight),
            Self::SplitBottom => Some(PanelPlacement::DockBottom),
            Self::Floating => Some(PanelPlacement::Floating),
            Self::FullPage => Some(PanelPlacement::FullTab),
            Self::Window => Some(PanelPlacement::Window),
        }
    }

    /// The mode showing the viewer at `placement`.
    #[must_use]
    pub const fn from_placement(placement: Option<PanelPlacement>) -> Self {
        match placement {
            // The viewer does not offer the left dock.
            None | Some(PanelPlacement::DockLeft) => Self::Closed,
            Some(PanelPlacement::DockRight) => Self::SplitRight,
            Some(PanelPlacement::DockBottom) => Self::SplitBottom,
            Some(PanelPlacement::Floating) => Self::Floating,
            Some(PanelPlacement::FullTab) => Self::FullPage,
            Some(PanelPlacement::Window) => Self::Window,
        }
    }

    /// Machine-readable slug exported in `window.lunarschem.state()` and layout buttons.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::SplitRight => "split_right",
            Self::SplitBottom => "split_bottom",
            Self::Floating => "floating",
            Self::FullPage => "full_page",
            Self::Window => "window",
        }
    }
}

/// Asynchronous simulation execution status for the active schematic tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SimRunStatus {
    #[default]
    Idle,
    Running {
        run_id: u64,
        summary: String,
    },
    Completed {
        summary: String,
        duration_ms: Option<u64>,
    },
    Failed {
        message: String,
    },
    /// Stopped by the user; the results are what it had computed until then.
    Stopped {
        summary: String,
    },
}

/// Verilog or VHDL blocks that a mixed-signal run needs built before ngspice starts, as
/// `sim.prepare` lists them. The host builds each job, puts the libraries into the deck
/// with [`lunarschem_engine::finish_cosim_deck`], and records `digital_nodes`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CosimPlan {
    #[serde(default)]
    pub jobs: Vec<lunarschem_hdl::CosimJob>,
    #[serde(default)]
    pub digital_nodes: Vec<String>,
}

impl CosimPlan {
    /// The plan in a `sim.prepare` result, when its deck has blocks.
    #[must_use]
    pub fn from_prepared(prepared: &serde_json::Value) -> Option<Box<Self>> {
        let plan: Self = serde_json::from_value(prepared.get("cosim")?.clone()).ok()?;
        (!plan.jobs.is_empty()).then(|| Box::new(plan))
    }
}

/// Raw simulation output delivered back to [`crate::app::LunarSchemUi`] by a host backend.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SimDelivery {
    pub raw_bytes: Vec<u8>,
    pub log: String,
    pub simulator_version: Option<String>,
    pub duration_ms: Option<u64>,
    /// Waveform of the digital blocks' nodes in VCD form, from a mixed-signal run.
    pub digital_vcd: Option<Vec<u8>>,
}

/// DC operating-point voltage badge anchored on `LayerRole::SimAnnotation`.
#[derive(Debug, Clone, PartialEq)]
pub struct OpBadge {
    pub net: String,
    pub world_pos: Point,
    pub voltage: f64,
    pub label: String,
    pub is_unnamed: bool,
    pub stale: bool,
}

/// Mouse/trackpad canvas navigation preset selectable in Preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationPreset {
    #[default]
    ClassicCad,
    PanFirstTrackpad,
    PanFirstMouse,
}

impl NavigationPreset {
    /// All available canvas navigation presets in Preferences display order.
    #[must_use]
    pub const fn all() -> [Self; 3] {
        [
            Self::ClassicCad,
            Self::PanFirstTrackpad,
            Self::PanFirstMouse,
        ]
    }

    /// Stable machine identifier for control registration and bridge APIs.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::PanFirstTrackpad => "pan_first_trackpad",
            Self::PanFirstMouse => "pan_first_mouse",
            Self::ClassicCad => "classic_cad",
        }
    }

    /// Parse a persisted navigation preset slug (case-insensitive).
    #[must_use]
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pan_first_trackpad" | "trackpad" => Some(Self::PanFirstTrackpad),
            "pan_first_mouse" | "mouse" => Some(Self::PanFirstMouse),
            "classic_cad" | "classic" => Some(Self::ClassicCad),
            _ => None,
        }
    }

    /// Human-friendly label shown in Home → Preferences.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PanFirstTrackpad => "Pan-First (Trackpad)",
            Self::PanFirstMouse => "Pan-First (Mouse)",
            Self::ClassicCad => "Classic CAD",
        }
    }

    /// Concise summary shown underneath the preset selector.
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::PanFirstTrackpad => {
                "Left-drag: Pan · Shift+Drag, Right-drag, Middle-drag: Box Select"
            }
            Self::PanFirstMouse => {
                "Left-drag, Right-drag: Pan · Middle-drag, Shift+Drag: Box Select"
            }
            Self::ClassicCad => "Left-drag: Box Select · Middle-drag, Right-drag, Space+Drag: Pan",
        }
    }
}

/// Action triggered by dragging on an empty schematic/symbol canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragAction {
    Pan,
    MarqueeSelect,
}

/// Editable canvas pointer/scroll navigation bindings (preset-backed for future remapping).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavigationConfig {
    pub preset: NavigationPreset,
    pub primary_empty_drag: DragAction,
    pub middle_drag: DragAction,
    pub secondary_drag: DragAction,
    pub scroll_zooms: bool,
}

impl Default for NavigationConfig {
    fn default() -> Self {
        Self::from_preset(NavigationPreset::default())
    }
}

impl NavigationConfig {
    /// Build a [`NavigationConfig`] initialized to `preset`.
    #[must_use]
    pub const fn from_preset(preset: NavigationPreset) -> Self {
        match preset {
            NavigationPreset::PanFirstTrackpad => Self {
                preset,
                primary_empty_drag: DragAction::Pan,
                middle_drag: DragAction::MarqueeSelect,
                secondary_drag: DragAction::MarqueeSelect,
                scroll_zooms: true,
            },
            NavigationPreset::PanFirstMouse => Self {
                preset,
                primary_empty_drag: DragAction::Pan,
                middle_drag: DragAction::MarqueeSelect,
                secondary_drag: DragAction::Pan,
                scroll_zooms: true,
            },
            NavigationPreset::ClassicCad => Self {
                preset,
                primary_empty_drag: DragAction::MarqueeSelect,
                middle_drag: DragAction::Pan,
                secondary_drag: DragAction::Pan,
                scroll_zooms: true,
            },
        }
    }

    /// Switch to `preset` while keeping the user's current `scroll_zooms` preference.
    pub const fn apply_preset(&mut self, preset: NavigationPreset) {
        let scroll_zooms = self.scroll_zooms;
        *self = Self::from_preset(preset);
        self.scroll_zooms = scroll_zooms;
    }
}

/// Platform-appropriate primary command modifier label (`⌘` on macOS, `Ctrl+` elsewhere).
#[must_use]
pub fn primary_mod_label() -> &'static str {
    command_names(key_host()).0
}

/// Platform-appropriate Shift+Command modifier label (`⇧⌘` on macOS, `Ctrl+Shift+` elsewhere).
#[must_use]
pub fn shift_mod_label() -> &'static str {
    command_names(key_host()).1
}

pub use lunarschem_engine::WireElbowMode;

/// Standard schematic grid spacing presets (`[2.5, 5, 10, 20, 40]`) in world units.
pub const GRID_PRESETS: &[f64] = &[2.5, 5.0, 10.0, 20.0, 40.0];

/// Format a grid spacing nicely for compact badges (`10` instead of `10.0`, `2.5` kept).
#[must_use]
pub fn format_grid_spacing(spacing: f64) -> String {
    if !spacing.is_finite() || spacing <= 0.0 {
        return "10".to_owned();
    }
    if (spacing - spacing.round()).abs() < 1e-4 {
        format!("{}", spacing.round() as i64)
    } else {
        format!("{spacing:.1}")
    }
}

/// Transient state for interactive two-click / chained wire drawing.
#[derive(Debug, Clone, Copy, Default)]
pub struct WireDrawState {
    pub start: Option<Point>,
    pub elbow: WireElbowMode,
    pub elbow_locked: bool,
}

/// Transient state for interactive symbol placement (`Place [I]`).
#[derive(Debug, Clone, Default)]
pub struct PlaceToolState {
    pub symbol: String,
    pub rot: Rotation,
    pub flip: bool,
    pub prop_overrides: BTreeMap<String, String>,
    /// By touch, where the part waits to be dropped (a ghost the finger
    /// moves). `None` until the canvas puts it at the centre of the view.
    pub touch_ghost: Option<Point>,
}

/// Transient state while click-dragging or modal-moving selected objects before committing `edit.move`.
#[derive(Debug, Clone, Copy)]
pub struct DragMoveState {
    pub start_world: Point,
    pub current_world: Point,
    pub rot: Rotation,
    pub flip: bool,
    pub modal: bool,
}

/// Transient state while dragging one repositionable component label (`sch.instance.move_label`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragLabelState {
    pub instance_idx: usize,
    pub label_index: usize,
    pub start_world: Point,
    pub current_world: Point,
}

/// Interactive drawing tool parameters and in-progress anchors for the Symbol Editor
/// and schematic cosmetic graphic tools.
#[derive(Debug, Clone)]
pub struct SymbolDrawState {
    pub layer: LayerRole,
    pub pin_dir: PinDirection,
    pub pin_prefix: String,
    pub line_start: Option<Point>,
    pub rect_start: Option<Point>,
    pub arc_center: Option<Point>,
    pub arc_sweep_deg: f64,
    pub polygon_points: Vec<Point>,
    /// Enter was pressed on the canvas: the polygon has its last point.
    pub finish_polygon: bool,
    pub polygon_closed: bool,
    pub text_draft: String,
    pub text_scale: f64,
}

impl Default for SymbolDrawState {
    fn default() -> Self {
        Self {
            layer: LayerRole::SymbolBody,
            pin_dir: PinDirection::InOut,
            pin_prefix: "P".to_owned(),
            line_start: None,
            rect_start: None,
            arc_center: None,
            arc_sweep_deg: 360.0,
            polygon_points: Vec::new(),
            finish_polygon: false,
            polygon_closed: true,
            text_draft: "@name".to_owned(),
            text_scale: 0.2,
        }
    }
}

impl SymbolDrawState {
    /// Clear any in-progress multi-click drawing anchors without changing tool presets.
    pub fn clear_in_progress(&mut self) {
        self.line_start = None;
        self.rect_start = None;
        self.arc_center = None;
        self.polygon_points.clear();
        self.finish_polygon = false;
    }

    /// Return `true` when a multi-click shape (`Line`, `Rect`, `Arc`, `Polygon`) is mid-draw.
    #[must_use]
    pub fn has_in_progress(&self) -> bool {
        self.line_start.is_some()
            || self.rect_start.is_some()
            || self.arc_center.is_some()
            || !self.polygon_points.is_empty()
    }
}

/// Target HDL / circuit netlist format for preview and export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetlistExportFormat {
    #[default]
    Spice,
    Verilog,
    Vhdl,
}

impl NetlistExportFormat {
    /// Human-visible label shown in UI tabs and tooltips.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spice => "SPICE",
            Self::Verilog => "Verilog",
            Self::Vhdl => "VHDL",
        }
    }

    /// Default filename extension (without leading dot).
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Spice => "cir",
            Self::Verilog => "v",
            Self::Vhdl => "vhdl",
        }
    }

    /// Engine command ID executing netlist generation for this format.
    #[must_use]
    pub const fn command_id(self) -> &'static str {
        match self {
            Self::Spice => "netlist.spice",
            Self::Verilog => "netlist.verilog",
            Self::Vhdl => "netlist.vhdl",
        }
    }

    /// JSON field name carrying the generated netlist text in command output.
    #[must_use]
    pub const fn json_text_key(self) -> &'static str {
        match self {
            Self::Spice => "spice",
            Self::Verilog => "verilog",
            Self::Vhdl => "vhdl",
        }
    }

    /// JSON field name carrying the emitted unit list (`subcircuits` / `modules` / `entities`).
    #[must_use]
    pub const fn json_units_key(self) -> &'static str {
        match self {
            Self::Spice => "subcircuits",
            Self::Verilog => "modules",
            Self::Vhdl => "entities",
        }
    }

    /// Unit noun used in metadata summaries.
    #[must_use]
    pub const fn unit_noun(self, count: usize) -> &'static str {
        match (self, count) {
            (Self::Spice, 1) => "subckt",
            (Self::Spice, _) => "subckts",
            (Self::Verilog, 1) => "module",
            (Self::Verilog, _) => "modules",
            (Self::Vhdl, 1) => "entity",
            (Self::Vhdl, _) => "entities",
        }
    }

    /// Single-line comment prefix for error placeholders or headers.
    #[must_use]
    pub const fn comment_prefix(self) -> &'static str {
        match self {
            Self::Spice => "*",
            Self::Verilog => "//",
            Self::Vhdl => "--",
        }
    }

    /// Parse a format or extension string case-insensitively.
    #[must_use]
    pub fn from_str_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "spice" | "cir" => Some(Self::Spice),
            "verilog" | "v" => Some(Self::Verilog),
            "vhdl" | "vhd" => Some(Self::Vhdl),
            _ => None,
        }
    }
}

/// Per-document content of the Netlist Preview panel (`SPICE | Verilog | VHDL`).
#[derive(Debug, Clone)]
pub struct NetlistPreviewState {
    pub format: NetlistExportFormat,
    pub spice_lvs: bool,
    pub verilog_2001: bool,
    pub text: Option<String>,
    pub top_name: Option<String>,
    pub unit_count: usize,
    pub diagnostic_count: usize,
    pub is_error: bool,
    /// Converters the SPICE netlister added between analog nets and HDL blocks.
    pub converter_count: usize,
}

impl Default for NetlistPreviewState {
    fn default() -> Self {
        Self {
            format: NetlistExportFormat::Spice,
            spice_lvs: false,
            verilog_2001: true,
            text: None,
            top_name: None,
            unit_count: 0,
            diagnostic_count: 0,
            is_error: false,
            converter_count: 0,
        }
    }
}

/// Layout rects and registered interactive widget IDs captured on the latest `ui()` frame.
#[derive(Debug, Clone, Default)]
pub struct ShellLayoutSnapshot {
    /// The layout inside each panel's OS window, in that window's own
    /// coordinates, by control id prefix (`pinned.<key>` for pinned panels).
    pub windows: std::collections::BTreeMap<String, ShellLayoutSnapshot>,
    pub top_bar_rect: Option<Rect>,
    pub history_bar_rect: Option<Rect>,
    pub history_panel_rect: Option<Rect>,
    pub canvas_rect: Option<Rect>,
    pub unoccluded_rect: Option<ViewportRect>,
    pub ribbon_rect: Option<Rect>,
    pub browser_rect: Option<Rect>,
    pub inspector_rect: Option<Rect>,
    pub assistant_panel_rect: Option<Rect>,
    pub nav_pill_rect: Option<Rect>,
    /// The docked status bar, when it is shown in place of the pill.
    pub status_bar_rect: Option<Rect>,
    pub netlist_preview_rect: Option<Rect>,
    pub component_picker_rect: Option<Rect>,
    pub sim_drawer_rect: Option<Rect>,
    pub waveform_rect: Option<Rect>,
    pub script_console_rect: Option<Rect>,
    pub error_toast_rect: Option<Rect>,
    /// Rect of every panel drawn this frame, by id prefix.
    pub panel_rects: BTreeMap<&'static str, Rect>,
    pub registered_controls: BTreeSet<String>,
    pub control_rects: BTreeMap<String, Rect>,
}

impl ShellLayoutSnapshot {
    pub fn register(&mut self, id: impl Into<String>) {
        self.registered_controls.insert(id.into());
    }

    pub fn register_rect(&mut self, id: impl Into<String>, rect: Rect) {
        let key = id.into();
        self.registered_controls.insert(key.clone());
        self.control_rects.insert(key, rect);
    }
}

/// Net summary entry returned by `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiNetSummary {
    pub name: String,
    pub bus_width: usize,
    pub is_unnamed: bool,
    pub is_global: bool,
    pub global_kind: Option<String>,
    pub is_port: bool,
    pub is_noconn: bool,
    pub wire_count: usize,
    pub device_pin_count: usize,
}

/// Port summary entry returned by `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiPortSummary {
    pub name: String,
    pub direction: PinDirection,
    pub net: String,
    pub instance_index: usize,
}

/// Pin-to-net binding returned by `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiPinNet {
    pub instance_index: usize,
    pub pin_index: usize,
    pub net: String,
}

/// Cached schematic connectivity summary queried through `Session::execute("net.list", ...)`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct UiConnectivityCache {
    pub nets: Vec<UiNetSummary>,
    pub ports: Vec<UiPortSummary>,
    pub wire_to_net: BTreeMap<String, String>,
    pub pin_to_net: Vec<UiPinNet>,
    pub diagnostics: Vec<Value>,
    pub has_shorts: bool,
}

/// Connected pin reference returned by `Session::execute("net.inspect", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiPinRef {
    pub instance_index: usize,
    pub instance_name: Option<String>,
    pub pin_index: usize,
    pub pin_name: String,
}

/// Detailed net inspection payload returned by `Session::execute("net.inspect", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UiNetDetails {
    pub name: String,
    pub bus_width: usize,
    pub signals: Vec<String>,
    pub is_unnamed: bool,
    pub is_global: bool,
    pub global_kind: Option<String>,
    pub is_port: bool,
    pub is_noconn: bool,
    pub wire_indices: Vec<usize>,
    pub device_pins: Vec<UiPinRef>,
    pub label_instances: Vec<usize>,
}

/// Host-reported local persistence / offline status badge (populated by web hosts; `None` on desktop).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistenceStatus {
    /// Initial storage bootstrap has not completed yet.
    Loading,
    /// Workspace edits and preferences are persisted locally in browser storage.
    SavedLocal { offline: bool },
    /// Debounced auto-save is queued and about to flush to local storage.
    Saving { offline: bool },
    /// Something unsaved is not in local storage, and closing the page would lose it.
    Partly { message: String, offline: bool },
    /// A non-fatal local storage error occurred.
    Error { message: String, offline: bool },
}

impl PersistenceStatus {
    /// Compact status label suitable for the Top App Bar and Home sidebar footer.
    #[must_use]
    pub const fn short_label(&self) -> &'static str {
        match self {
            Self::Loading => "Loading...",
            Self::SavedLocal { offline: false } => "Saved locally",
            Self::SavedLocal { offline: true } => "Offline · Saved",
            Self::Saving { offline: false } => "Saving...",
            Self::Saving { offline: true } => "Offline · Saving...",
            Self::Partly { offline: false, .. } => "Not all kept",
            Self::Partly { offline: true, .. } => "Offline · Not all kept",
            Self::Error { offline: false, .. } => "Storage error",
            Self::Error { offline: true, .. } => "Offline · Storage error",
        }
    }

    /// Whether something was not kept, or cannot be.
    #[must_use]
    pub const fn needs_attention(&self) -> bool {
        matches!(self, Self::Partly { .. } | Self::Error { .. })
    }

    /// Machine-readable slug exported in `window.lunarschem.state()`.
    #[must_use]
    pub const fn status_slug(&self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::SavedLocal { offline: false } => "saved_local",
            Self::SavedLocal { offline: true } => "offline_saved",
            Self::Saving { offline: false } => "saving",
            Self::Saving { offline: true } => "offline_saving",
            Self::Partly { offline: false, .. } => "partly_saved",
            Self::Partly { offline: true, .. } => "offline_partly_saved",
            Self::Error { offline: false, .. } => "error",
            Self::Error { offline: true, .. } => "offline_error",
        }
    }

    /// Detailed hover tooltip explaining offline persistence and the BYOA key boundary.
    #[must_use]
    pub fn detail_tooltip(&self) -> String {
        match self {
            Self::Loading => "Restoring workspace and preferences from browser IndexedDB...".to_owned(),
            Self::SavedLocal { offline: false } => {
                "Workspace, companion symbols, and preferences are auto-saved in browser IndexedDB (BYOA API keys stay in tab RAM only).".to_owned()
            }
            Self::SavedLocal { offline: true } => {
                "Browser is offline. Workspace, companion symbols, and preferences are saved locally in IndexedDB (BYOA API keys stay in tab RAM only).".to_owned()
            }
            Self::Saving { offline: false } => {
                "Debounced auto-save to browser IndexedDB is pending...".to_owned()
            }
            Self::Saving { offline: true } => {
                "Browser is offline. Debounced auto-save to IndexedDB is pending...".to_owned()
            }
            Self::Partly { message, .. } => message.clone(),
            Self::Error { message, offline } => {
                let prefix = if *offline {
                    "Offline — local IndexedDB error: "
                } else {
                    "Local IndexedDB error: "
                };
                format!("{prefix}{message}")
            }
        }
    }
}

/// Web-only simulation execution backend choice (ADR 0009 Phase 5).
///
/// Desktop builds leave `LunarSchemUi::web_sim` as `None` so native `ngspice`
/// subprocess execution remains zero-config.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WebSimBackendMode {
    #[default]
    InBrowserWasm,
    LocalBridge,
    RawOnly,
}

impl WebSimBackendMode {
    /// All selectable Web simulation backend modes in UI order.
    #[must_use]
    pub const fn all() -> [Self; 3] {
        [Self::InBrowserWasm, Self::LocalBridge, Self::RawOnly]
    }

    /// Stable machine-readable slug used in `IndexedDB` preferences and `window.lunarschem.state()`.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::InBrowserWasm => "in_browser_wasm",
            Self::LocalBridge => "local_bridge",
            Self::RawOnly => "raw_only",
        }
    }

    /// Parse a persisted or bridge backend mode slug.
    #[must_use]
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "in_browser_wasm" | "wasm" | "ngspice-wasm" => Some(Self::InBrowserWasm),
            "local_bridge" | "bridge" | "sim-bridge" => Some(Self::LocalBridge),
            "raw_only" | "raw" => Some(Self::RawOnly),
            _ => None,
        }
    }

    /// Human-readable chip label shown in Home → Preferences and Setup & Log.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::InBrowserWasm => "In-Browser (ngspice-wasm)",
            Self::LocalBridge => "Local Bridge (sim-bridge)",
            Self::RawOnly => ".raw File Import Only",
        }
    }

    /// Concise guidance rendered below the Web backend selector.
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::InBrowserWasm => {
                "Runs offline in a browser Web Worker (analog + BSIM3/4/SOI/EKV + imported Web library models)."
            }
            Self::LocalBridge => {
                "Forwards SPICE runs to local `lunarschem-cli sim-bridge` (native ngspice + XSPICE + local PDKs)."
            }
            Self::RawOnly => {
                "Disables in-browser execution; inspect simulations via Import waveforms."
            }
        }
    }
}

/// Live health-check status for the optional Web `sim-bridge` loopback server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WebBridgeHealth {
    #[default]
    Unknown,
    Checking,
    Connected {
        version: String,
    },
    Failed {
        message: String,
    },
}

impl WebBridgeHealth {
    /// Machine-readable status string exported in `window.lunarschem.state()`.
    #[must_use]
    pub fn status_slug(&self) -> String {
        match self {
            Self::Unknown => "unknown".to_owned(),
            Self::Checking => "checking".to_owned(),
            Self::Connected { version } => format!("connected:{version}"),
            Self::Failed { message } => format!("failed:{message}"),
        }
    }
}

/// Web-only simulation backend preferences & ephemeral bridge credentials.
///
/// **Security boundary (ADR 0007):** `bridge_token` lives in tab RAM only, is
/// redacted in [`fmt::Debug`], and is never persisted to `IndexedDB`.
#[derive(Clone, PartialEq, Eq)]
pub struct WebSimConfig {
    pub mode: WebSimBackendMode,
    pub bridge_url: String,
    pub bridge_token: String,
    pub bridge_health: WebBridgeHealth,
    /// `lunarschem-cli serve` gave the page: its files, tools and libraries are on that computer.
    pub served: bool,
}

impl Default for WebSimConfig {
    fn default() -> Self {
        Self {
            mode: WebSimBackendMode::InBrowserWasm,
            bridge_url: "http://127.0.0.1:17410".to_owned(),
            bridge_token: String::new(),
            bridge_health: WebBridgeHealth::Unknown,
            served: false,
        }
    }
}

impl fmt::Debug for WebSimConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSimConfig")
            .field("mode", &self.mode)
            .field("bridge_url", &self.bridge_url)
            .field(
                "bridge_token",
                &if self.bridge_token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("bridge_health", &self.bridge_health)
            .finish()
    }
}

/// Output delivered by [`PlatformRequest::RunPythonScript`] on Desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonScriptDelivery {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    pub cancelled: bool,
}

/// Execution state for the opt-in Desktop Python script runner.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PythonRunStatus {
    #[default]
    Idle,
    Running {
        run_id: u64,
        script_name: String,
    },
    Completed(PythonScriptDelivery),
    Failed {
        message: String,
    },
}

/// UI-level state tracking opt-in Desktop `.py` script runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PythonRunnerUiState {
    pub status: PythonRunStatus,
    pub active_run_id: Option<u64>,
    pub next_run_id: u64,
}

impl Default for PythonRunnerUiState {
    fn default() -> Self {
        Self {
            status: PythonRunStatus::Idle,
            active_run_id: None,
            next_run_id: 1,
        }
    }
}

/// Per-frame schematic/symbol canvas rendering & culling telemetry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasPerfStats {
    pub total_items: usize,
    pub visible_items: usize,
    pub drawn_items: usize,
    pub culled_items: usize,
    pub lod_skipped: usize,
    pub junctions_drawn: usize,
}

/// Target host environment projected into `L4 lunarschem-ui-egui` without OS/browser coupling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HostRuntimeKind {
    #[default]
    Desktop,
    WebWasm,
}

impl HostRuntimeKind {
    /// Human-readable host runtime badge label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Native Desktop",
            Self::WebWasm => "Web IDE (WASM)",
        }
    }

    /// Machine-readable slug exported in `window.lunarschem.state()`.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::WebWasm => "web_wasm",
        }
    }
}

/// Live readiness state for a single simulation, compiler, scripting, or storage capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolProbeStatus {
    Checking,
    Ready { detail: String },
    Available { detail: String },
    Unavailable { detail: String },
    Disabled { detail: String },
    Error { detail: String },
}

impl ToolProbeStatus {
    /// [`Self::Checking`], for a snapshot saved before a row existed.
    #[must_use]
    pub const fn checking() -> Self {
        Self::Checking
    }

    /// Short badge label for UI pills.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Checking => "Checking...",
            Self::Ready { .. } => "Ready",
            Self::Available { .. } => "Available",
            Self::Unavailable { .. } => "Unavailable",
            Self::Disabled { .. } => "Off",
            Self::Error { .. } => "Error",
        }
    }

    /// Detailed diagnostic/version string shown beneath the tool name.
    #[must_use]
    pub fn detail(&self) -> &str {
        match self {
            Self::Checking => "Probing host capability...",
            Self::Ready { detail }
            | Self::Available { detail }
            | Self::Unavailable { detail }
            | Self::Disabled { detail }
            | Self::Error { detail } => detail.as_str(),
        }
    }

    /// Machine-readable status slug for tests and bridge snapshots.
    #[must_use]
    pub const fn slug(&self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::Ready { .. } => "ready",
            Self::Available { .. } => "available",
            Self::Unavailable { .. } => "unavailable",
            Self::Disabled { .. } => "disabled",
            Self::Error { .. } => "error",
        }
    }
}

/// Pure-data host environment & toolchain telemetry projected into [`crate::app::LunarSchemUi`].
///
/// Desktop (`apps/lunarschem-desktop`) populates this asynchronously on a background thread;
/// Web (`apps/lunarschem-web`) projects browser worker, `sim-bridge`, `IndexedDB`, and PWA state.
/// `L4 ui-egui` never spawns processes, touches `std::fs`, or makes network calls directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostEnvironmentStatus {
    pub runtime: HostRuntimeKind,
    pub ngspice: ToolProbeStatus,
    pub openvaf: ToolProbeStatus,
    pub xspice_cc: ToolProbeStatus,
    /// Icarus Verilog, Verilator and GHDL, for the Digital panel's runs.
    #[serde(default = "ToolProbeStatus::checking")]
    pub digital_sims: ToolProbeStatus,
    pub lua_sandbox: ToolProbeStatus,
    pub tcl_runtime: ToolProbeStatus,
    pub python_runtime: ToolProbeStatus,
    pub control_channel: ToolProbeStatus,
    pub storage_sync: ToolProbeStatus,
    /// Each external tool's path in use, where it came from and its version, for the
    /// Preferences Tools page. Empty where the host has no external tools.
    #[serde(default)]
    pub tools: Vec<crate::app::workspace_ui::ToolPathRow>,
    pub probing: bool,
    pub last_checked_label: Option<String>,
}

impl Default for HostEnvironmentStatus {
    fn default() -> Self {
        Self::desktop_initial()
    }
}

impl HostEnvironmentStatus {
    /// Initial pure-data snapshot for a native desktop host before async probes complete.
    #[must_use]
    pub fn desktop_initial() -> Self {
        Self {
            runtime: HostRuntimeKind::Desktop,
            ngspice: ToolProbeStatus::Checking,
            openvaf: ToolProbeStatus::Checking,
            xspice_cc: ToolProbeStatus::Checking,
            digital_sims: ToolProbeStatus::Checking,
            lua_sandbox: ToolProbeStatus::Ready {
                detail: "Built-in piccolo Lua 5.4 sandbox".to_owned(),
            },
            tcl_runtime: ToolProbeStatus::Ready {
                detail: "Built-in Tcl (xschemrc / tcleval)".to_owned(),
            },
            python_runtime: ToolProbeStatus::Checking,
            control_channel: ToolProbeStatus::Disabled {
                detail: "Starting loopback control channel...".to_owned(),
            },
            storage_sync: ToolProbeStatus::Ready {
                detail: "Local filesystem".to_owned(),
            },
            tools: Vec::new(),
            probing: false,
            last_checked_label: None,
        }
    }

    /// Initial pure-data snapshot for the `wasm32` Web IDE before browser state settles.
    #[must_use]
    pub fn web_initial() -> Self {
        Self {
            runtime: HostRuntimeKind::WebWasm,
            ngspice: ToolProbeStatus::Available {
                detail: "ngspice-wasm Web Worker (lazy load)".to_owned(),
            },
            openvaf: ToolProbeStatus::Unavailable {
                detail: "Desktop / Local Bridge (sim-bridge) only".to_owned(),
            },
            xspice_cc: ToolProbeStatus::Unavailable {
                detail: "Desktop native C compiler only".to_owned(),
            },
            digital_sims: ToolProbeStatus::Unavailable {
                detail: "Desktop app only for now".to_owned(),
            },
            lua_sandbox: ToolProbeStatus::Ready {
                detail: "Built-in piccolo Lua 5.4 (in-browser)".to_owned(),
            },
            tcl_runtime: ToolProbeStatus::Ready {
                detail: "Built-in Tcl sandbox (xschemrc / tcleval)".to_owned(),
            },
            python_runtime: ToolProbeStatus::Unavailable {
                detail: "Desktop / lunarschem-cli rpc only".to_owned(),
            },
            control_channel: ToolProbeStatus::Ready {
                detail: "Browser JS bridge (window.lunarschem)".to_owned(),
            },
            storage_sync: ToolProbeStatus::Checking,
            tools: Vec::new(),
            probing: false,
            last_checked_label: None,
        }
    }
}

/// Whether `lunarschem-cli` runs from any terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandLineLink {
    Missing,
    /// Asked for, and not made yet.
    Linking,
    Linked,
}
