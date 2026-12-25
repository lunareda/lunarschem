// SPDX-License-Identifier: GPL-3.0-or-later
//! Constant description of each panel.

use egui::Vec2;

use super::state::{PanelId, PanelPlacement};
use crate::style::icons::IconId;

/// Where a floating panel appears until the user moves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelAnchor {
    TopCenter,
    TopLeft,
    BottomRight,
    /// Against the right of the corridor, using its height.
    RightSide,
    /// Against the left edge of the canvas, as tall as the content needs.
    LeftEdge,
    /// Against the right edge of the canvas, as tall as the content needs.
    RightEdge,
    /// Above the navigation pill, using this fraction of the canvas height.
    BottomCenter {
        height_fraction_percent: u8,
    },
}

/// Size of a dock showing this panel: width at a side, height at the bottom.
#[derive(Debug, Clone, Copy)]
pub struct DockSize {
    pub default: f32,
    pub min: f32,
}

/// A card standing at a side of the canvas: its width follows the UI font and
/// its height the content, and the hosts scroll its body. Collapsed, it is a
/// vertical tab at the canvas edge.
#[derive(Debug, Clone, Copy)]
pub struct SideCard {
    /// Content width in UI font sizes, and the least it may come to.
    pub width_ems: f32,
    pub min_width: f32,
    /// The id of the collapse and expand control.
    pub toggle_alias: &'static str,
    pub toggle_tooltip: &'static str,
}

/// Everything the panel hosts need to know about one panel.
#[derive(Debug, Clone, Copy)]
pub struct PanelSpec {
    pub id: PanelId,
    pub window_title: &'static str,
    pub header_title: &'static str,
    /// Title of the collapsed card and of dock and top-bar tabs.
    pub short_title: &'static str,
    pub icon: IconId,
    /// Prefix of the registered control ids (`<prefix>.title`, `.close`, ...).
    pub id_prefix: &'static str,
    pub window_id: &'static str,
    pub collapsed_window_id: &'static str,
    /// Keyboard shortcut that also closes the panel, named in the close tooltip.
    pub close_shortcut: Option<&'static str>,
    pub expand_tooltip: &'static str,
    /// Smallest content size of the floating window (frame excluded).
    pub min_size: Vec2,
    /// Largest default size of the floating window (frame included).
    pub default_size: Vec2,
    pub anchor: PanelAnchor,
    /// Hidden (but kept open) while a symbol is the active document.
    pub requires_schematic: bool,
    pub default_placement: PanelPlacement,
    /// `false` for a panel that is always there: it has no close button and Esc
    /// leaves it alone.
    pub closable: bool,
    /// `Some` for a panel drawn as a side card.
    pub side: Option<SideCard>,
    pub allowed: &'static [PanelPlacement],
    pub dock_side: DockSize,
    pub dock_bottom: DockSize,
    /// Of use beside a file or another panel's full tab, not only beside the document: it is
    /// drawn there too, floating or docked.
    pub beside_tabs: bool,
    /// The default size grows with the UI font.
    pub scale_default_with_font: bool,
    /// The header offers to pin a copy for the shown document.
    pub pinnable: bool,
    /// An id registered on the whole panel.
    pub window_alias: Option<&'static str>,
    /// A second id registered on the header close button.
    pub close_alias: Option<&'static str>,
    /// Second ids registered on the header placement buttons.
    pub placement_aliases: &'static [(PanelPlacement, &'static str)],
}

const ANY_PLACEMENT: &[PanelPlacement] = &[
    PanelPlacement::DockRight,
    PanelPlacement::DockBottom,
    PanelPlacement::Floating,
    PanelPlacement::FullTab,
    PanelPlacement::Window,
];

/// [`ANY_PLACEMENT`] and the left dock.
const ANY_PLACEMENT_OR_LEFT: &[PanelPlacement] = &[
    PanelPlacement::DockLeft,
    PanelPlacement::DockRight,
    PanelPlacement::DockBottom,
    PanelPlacement::Floating,
    PanelPlacement::FullTab,
    PanelPlacement::Window,
];

/// Docks at the sides, or floating.
const SIDE_PLACEMENTS: &[PanelPlacement] = &[
    PanelPlacement::DockLeft,
    PanelPlacement::DockRight,
    PanelPlacement::Floating,
];

const NOT_FULL_TAB: &[PanelPlacement] = &[
    PanelPlacement::DockRight,
    PanelPlacement::DockBottom,
    PanelPlacement::Floating,
];

pub const SCRIPT_CONSOLE: PanelSpec = PanelSpec {
    id: PanelId::ScriptConsole,
    window_title: "Script Console",
    header_title: "Script Console",
    short_title: "Script Console",
    icon: IconId::Terminal,
    id_prefix: "script_console",
    window_id: "floating_script_console",
    collapsed_window_id: "floating_script_console_collapsed",
    close_shortcut: Some("Ctrl+`"),
    expand_tooltip: "Expand Script Console",
    min_size: Vec2::new(340.0, 220.0),
    default_size: Vec2::new(620.0, 440.0),
    anchor: PanelAnchor::BottomCenter {
        height_fraction_percent: 46,
    },
    requires_schematic: false,
    default_placement: PanelPlacement::Floating,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT,
    dock_side: DockSize {
        default: 440.0,
        min: 340.0,
    },
    dock_bottom: DockSize {
        default: 300.0,
        min: 240.0,
    },
    beside_tabs: true,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

pub const NETLIST: PanelSpec = PanelSpec {
    id: PanelId::Netlist,
    window_title: "Netlist Preview",
    header_title: "Netlist",
    short_title: "Netlist Preview",
    icon: IconId::Spice,
    id_prefix: "netlist_preview",
    window_id: "floating_netlist_preview",
    collapsed_window_id: "floating_netlist_preview_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Netlist Preview",
    min_size: Vec2::new(200.0, 180.0),
    default_size: Vec2::new(540.0, 420.0),
    anchor: PanelAnchor::TopCenter,
    requires_schematic: true,
    default_placement: PanelPlacement::Floating,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT,
    dock_side: DockSize {
        default: 420.0,
        min: 240.0,
    },
    dock_bottom: DockSize {
        default: 260.0,
        min: 200.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: true,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

pub const WAVEFORMS: PanelSpec = PanelSpec {
    id: PanelId::Waveforms,
    window_title: "FerroSignal — Waveform Viewer",
    header_title: "FerroSignal",
    short_title: "Waveforms",
    icon: IconId::FerroSignal,
    id_prefix: "waveform",
    window_id: "waveform_floating_window",
    collapsed_window_id: "waveform_floating_window_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Waveform Viewer",
    min_size: Vec2::new(380.0, 300.0),
    default_size: Vec2::new(960.0, 600.0),
    anchor: PanelAnchor::BottomCenter {
        height_fraction_percent: 56,
    },
    requires_schematic: false,
    default_placement: PanelPlacement::DockRight,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT,
    dock_side: DockSize {
        default: 500.0,
        min: 280.0,
    },
    dock_bottom: DockSize {
        default: 280.0,
        min: 180.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: true,
    window_alias: None,
    close_alias: Some("waveform.close"),
    placement_aliases: &[
        (PanelPlacement::DockRight, "waveform.mode.right"),
        (PanelPlacement::DockBottom, "waveform.mode.bottom"),
        (PanelPlacement::Floating, "waveform.mode.floating"),
        (PanelPlacement::FullTab, "waveform.mode.full"),
    ],
};

pub const ERC: PanelSpec = PanelSpec {
    id: PanelId::Erc,
    window_title: "ERC Diagnostics",
    header_title: "ERC Diagnostics",
    short_title: "ERC",
    icon: IconId::Info,
    id_prefix: "erc",
    window_id: "erc_panel_window",
    collapsed_window_id: "erc_panel_window_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand ERC Diagnostics",
    min_size: Vec2::new(300.0, 220.0),
    default_size: Vec2::new(416.0, 340.0),
    anchor: PanelAnchor::BottomRight,
    requires_schematic: true,
    default_placement: PanelPlacement::Floating,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT,
    dock_side: DockSize {
        default: 380.0,
        min: 300.0,
    },
    dock_bottom: DockSize {
        default: 260.0,
        min: 180.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: true,
    window_alias: Some("erc.window"),
    close_alias: None,
    placement_aliases: &[],
};

pub const FIND: PanelSpec = PanelSpec {
    id: PanelId::FindReplace,
    window_title: "Find & Replace",
    header_title: "Find & Replace",
    short_title: "Find",
    icon: IconId::Search,
    id_prefix: "find",
    window_id: "find_replace_window",
    collapsed_window_id: "find_replace_window_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Find & Replace",
    min_size: Vec2::new(320.0, 230.0),
    default_size: Vec2::new(466.0, 336.0),
    anchor: PanelAnchor::TopCenter,
    requires_schematic: false,
    default_placement: PanelPlacement::Floating,
    closable: true,
    side: None,
    allowed: NOT_FULL_TAB,
    dock_side: DockSize {
        default: 380.0,
        min: 320.0,
    },
    dock_bottom: DockSize {
        default: 250.0,
        min: 200.0,
    },
    beside_tabs: false,
    scale_default_with_font: true,
    pinnable: false,
    window_alias: Some("find.window"),
    close_alias: None,
    placement_aliases: &[],
};

pub const SIM_SETUP: PanelSpec = PanelSpec {
    id: PanelId::SimSetup,
    window_title: "Simulation Setup",
    header_title: "Simulation Setup",
    short_title: "Sim Setup",
    icon: IconId::Sliders,
    id_prefix: "sim.drawer",
    window_id: "quick_sim_drawer",
    collapsed_window_id: "quick_sim_drawer_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Simulation Setup",
    min_size: Vec2::new(300.0, 392.0),
    default_size: Vec2::new(466.0, 580.0),
    anchor: PanelAnchor::TopLeft,
    requires_schematic: true,
    default_placement: PanelPlacement::Floating,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT_OR_LEFT,
    dock_side: DockSize {
        default: 400.0,
        min: 300.0,
    },
    dock_bottom: DockSize {
        default: 300.0,
        min: 200.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: true,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

/// Verilog and VHDL sources, their run settings and what the simulator reported.
pub const DIGITAL: PanelSpec = PanelSpec {
    id: PanelId::Digital,
    window_title: "Digital Sources",
    header_title: "Digital",
    short_title: "Digital",
    icon: IconId::FileText,
    id_prefix: "digital",
    window_id: "floating_digital",
    collapsed_window_id: "floating_digital_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Digital Sources",
    min_size: Vec2::new(360.0, 300.0),
    default_size: Vec2::new(720.0, 560.0),
    anchor: PanelAnchor::BottomCenter {
        height_fraction_percent: 60,
    },
    requires_schematic: false,
    default_placement: PanelPlacement::DockBottom,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT,
    dock_side: DockSize {
        default: 520.0,
        min: 360.0,
    },
    dock_bottom: DockSize {
        default: 360.0,
        min: 260.0,
    },
    beside_tabs: true,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

pub const ASSISTANT: PanelSpec = PanelSpec {
    id: PanelId::Assistant,
    window_title: "AI Assistant",
    header_title: "AI Assistant",
    short_title: "Assistant",
    icon: IconId::Sparkles,
    id_prefix: "ai.panel",
    window_id: "floating_assistant_panel",
    collapsed_window_id: "floating_assistant_panel_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand AI Assistant",
    min_size: Vec2::new(260.0, 340.0),
    default_size: Vec2::new(346.0, 640.0),
    anchor: PanelAnchor::RightSide,
    requires_schematic: false,
    default_placement: PanelPlacement::Floating,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT_OR_LEFT,
    dock_side: DockSize {
        default: 360.0,
        min: 280.0,
    },
    dock_bottom: DockSize {
        default: 320.0,
        min: 240.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: Some("ai.panel"),
    close_alias: None,
    placement_aliases: &[],
};

pub const BROWSER: PanelSpec = PanelSpec {
    id: PanelId::Browser,
    window_title: "Browser",
    header_title: "Browser",
    short_title: "Browser",
    icon: IconId::LayoutGrid,
    id_prefix: "browser",
    window_id: "floating_browser",
    collapsed_window_id: "floating_browser_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Browser",
    min_size: Vec2::new(150.0, 80.0),
    // The width of a side card comes from [`SideCard`].
    default_size: Vec2::new(248.0, 600.0),
    anchor: PanelAnchor::LeftEdge,
    requires_schematic: false,
    default_placement: PanelPlacement::Floating,
    closable: false,
    side: Some(SideCard {
        width_ems: 17.0,
        min_width: 248.0,
        toggle_alias: "browser.toggle",
        toggle_tooltip: "Toggle Browser",
    }),
    allowed: SIDE_PLACEMENTS,
    dock_side: DockSize {
        default: 280.0,
        min: 220.0,
    },
    dock_bottom: DockSize {
        default: 260.0,
        min: 180.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

pub const INSPECTOR: PanelSpec = PanelSpec {
    id: PanelId::Inspector,
    window_title: "Inspector",
    header_title: "Inspector",
    short_title: "Inspector",
    icon: IconId::BoxSelect,
    id_prefix: "inspector",
    window_id: "floating_inspector",
    collapsed_window_id: "floating_inspector_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Inspector",
    min_size: Vec2::new(150.0, 80.0),
    // The width of a side card comes from [`SideCard`].
    default_size: Vec2::new(304.0, 600.0),
    anchor: PanelAnchor::RightEdge,
    requires_schematic: false,
    default_placement: PanelPlacement::Floating,
    closable: false,
    side: Some(SideCard {
        width_ems: 21.0,
        min_width: 304.0,
        toggle_alias: "inspector.toggle",
        toggle_tooltip: "Toggle Inspector",
    }),
    allowed: SIDE_PLACEMENTS,
    dock_side: DockSize {
        default: 300.0,
        min: 240.0,
    },
    dock_bottom: DockSize {
        default: 260.0,
        min: 180.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

/// DRC, LVS and extraction: run them on a layout and list what they found.
pub const LAYOUT_CHECKS: PanelSpec = PanelSpec {
    id: PanelId::LayoutChecks,
    window_title: "Layout Checks",
    header_title: "Layout Checks",
    short_title: "Checks",
    icon: IconId::Ruler,
    id_prefix: "layout_checks",
    window_id: "floating_layout_checks",
    collapsed_window_id: "floating_layout_checks_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Layout Checks",
    min_size: Vec2::new(320.0, 260.0),
    default_size: Vec2::new(480.0, 520.0),
    anchor: PanelAnchor::BottomRight,
    requires_schematic: false,
    default_placement: PanelPlacement::Floating,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT,
    dock_side: DockSize {
        default: 420.0,
        min: 320.0,
    },
    dock_bottom: DockSize {
        default: 300.0,
        min: 200.0,
    },
    beside_tabs: true,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

/// A waveform file's tab, which has no other place.
pub const WAVEFORM_FILE: PanelSpec = PanelSpec {
    allowed: &[PanelPlacement::FullTab],
    pinnable: false,
    ..WAVEFORMS
};

/// The tab of a Verilog or VHDL file, which has no other place.
pub const SOURCE_FILE: PanelSpec = PanelSpec {
    window_title: "Source",
    header_title: "Source",
    short_title: "Source",
    id_prefix: "source",
    allowed: &[PanelPlacement::FullTab],
    ..DIGITAL
};

/// A read-only view of a `.gds` or `.mag` layout, with the DRC markers on it.
pub const LAYOUT: PanelSpec = PanelSpec {
    id: PanelId::Layout,
    window_title: "FerroLayout — Layout Viewer",
    header_title: "FerroLayout",
    short_title: "Layout",
    icon: IconId::FerroLayout,
    id_prefix: "layout",
    window_id: "floating_layout",
    collapsed_window_id: "floating_layout_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Layout",
    min_size: Vec2::new(360.0, 300.0),
    default_size: Vec2::new(760.0, 560.0),
    anchor: PanelAnchor::BottomCenter {
        height_fraction_percent: 60,
    },
    requires_schematic: false,
    default_placement: PanelPlacement::FullTab,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT,
    dock_side: DockSize {
        default: 520.0,
        min: 360.0,
    },
    dock_bottom: DockSize {
        default: 360.0,
        min: 240.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

/// Multi-root workspace file tree, quick file actions and workspace checks.
pub const WORKSPACE: PanelSpec = PanelSpec {
    id: PanelId::Workspace,
    window_title: "Workspace",
    header_title: "Workspace",
    short_title: "Files",
    icon: IconId::Folder,
    id_prefix: "workspace_explorer",
    window_id: "floating_workspace_explorer",
    collapsed_window_id: "floating_workspace_explorer_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand Workspace Explorer",
    min_size: Vec2::new(210.0, 180.0),
    default_size: Vec2::new(280.0, 600.0),
    anchor: PanelAnchor::LeftEdge,
    requires_schematic: false,
    default_placement: PanelPlacement::DockLeft,
    closable: true,
    side: None,
    allowed: SIDE_PLACEMENTS,
    dock_side: DockSize {
        default: 280.0,
        min: 210.0,
    },
    dock_bottom: DockSize {
        default: 260.0,
        min: 180.0,
    },
    beside_tabs: true,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: None,
    close_alias: None,
    placement_aliases: &[],
};

/// Undo / redo timeline, snapshots, diffs, and branch recovery.
pub const HISTORY: PanelSpec = PanelSpec {
    id: PanelId::History,
    window_title: "History",
    header_title: "History",
    short_title: "History",
    icon: IconId::Clock,
    id_prefix: "history_panel",
    window_id: "floating_history_panel",
    collapsed_window_id: "floating_history_panel_collapsed",
    close_shortcut: None,
    expand_tooltip: "Expand History",
    min_size: Vec2::new(260.0, 240.0),
    default_size: Vec2::new(340.0, 500.0),
    anchor: PanelAnchor::RightSide,
    requires_schematic: false,
    default_placement: PanelPlacement::DockRight,
    closable: true,
    side: None,
    allowed: ANY_PLACEMENT_OR_LEFT,
    dock_side: DockSize {
        default: 320.0,
        min: 250.0,
    },
    dock_bottom: DockSize {
        default: 240.0,
        min: 180.0,
    },
    beside_tabs: false,
    scale_default_with_font: false,
    pinnable: false,
    window_alias: Some("history.panel"),
    close_alias: None,
    placement_aliases: &[],
};

#[must_use]
pub const fn spec(id: PanelId) -> &'static PanelSpec {
    match id {
        PanelId::Browser => &BROWSER,
        PanelId::Inspector => &INSPECTOR,
        PanelId::ScriptConsole => &SCRIPT_CONSOLE,
        PanelId::Netlist => &NETLIST,
        PanelId::Waveforms => &WAVEFORMS,
        PanelId::Erc => &ERC,
        PanelId::FindReplace => &FIND,
        PanelId::SimSetup => &SIM_SETUP,
        PanelId::Assistant => &ASSISTANT,
        PanelId::Digital => &DIGITAL,
        PanelId::LayoutChecks => &LAYOUT_CHECKS,
        PanelId::Layout => &LAYOUT,
        PanelId::Workspace => &WORKSPACE,
        PanelId::History => &HISTORY,
    }
}
