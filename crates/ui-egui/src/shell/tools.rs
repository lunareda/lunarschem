// SPDX-License-Identifier: GPL-3.0-or-later
//! The one table of toolbar tools (ADR 0015). Menus, the quick bar, its
//! overflow menu and the customise list all draw from [`TOOLS`], so a tool is
//! defined once. What a tool does, and when it is on or chosen, is in
//! [`super::tool_actions`].

use crate::app::types::ToolMenu;
use crate::style::icons::IconId;

/// Where a tool sits on the quick bar and in the customise list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolGroup {
    View,
    Parts,
    Power,
    Wire,
    Draw,
    Modify,
    Clipboard,
    Inspect,
    Simulate,
    Document,
    Panels,
}

impl ToolGroup {
    /// Short label drawn before the group on the quick bar.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::View => "View",
            Self::Parts => "Parts",
            Self::Power => "Power",
            Self::Wire => "Wire",
            Self::Draw => "Draw",
            Self::Modify => "Modify",
            Self::Clipboard => "Clipboard",
            Self::Inspect => "Inspect",
            Self::Simulate => "Simulate",
            Self::Document => "Document",
            Self::Panels => "Panels",
        }
    }
}

/// Documents a tool applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Docs {
    Any,
    Schematic,
    Symbol,
}

/// One tool. `id` is stable: it is stored in the quick bar preferences.
#[derive(Debug, Clone, Copy)]
pub struct Tool {
    pub id: &'static str,
    pub label: &'static str,
    /// Tools with an icon can go on the quick bar.
    pub icon: Option<IconId>,
    pub shortcut: &'static str,
    pub menu: ToolMenu,
    pub group: ToolGroup,
    pub docs: Docs,
    /// Existing control id, kept for tests and the web bridge.
    pub rect_id: Option<&'static str>,
}

impl Tool {
    /// The control id its button or menu item registers.
    #[must_use]
    pub fn control_id(&self) -> String {
        self.rect_id
            .map_or_else(|| format!("toolbar.{}", self.id), str::to_owned)
    }

    /// `Name [Shortcut]`, for tooltips.
    #[must_use]
    pub fn tooltip(&self, label: &str) -> String {
        if self.shortcut.is_empty() {
            label.to_owned()
        } else {
            format!("{label} [{}]", self.shortcut)
        }
    }

    /// Whether it can sit on the quick bar.
    #[must_use]
    pub const fn quick(&self) -> bool {
        self.icon.is_some()
    }

    /// Whether it applies to a schematic (`true`) or symbol (`false`) document.
    #[must_use]
    pub fn applies(&self, schematic: bool) -> bool {
        match self.docs {
            Docs::Any => true,
            Docs::Schematic => schematic,
            Docs::Symbol => !schematic,
        }
    }
}

#[allow(clippy::too_many_arguments)]
const fn t(
    id: &'static str,
    label: &'static str,
    icon: Option<IconId>,
    shortcut: &'static str,
    menu: ToolMenu,
    group: ToolGroup,
    docs: Docs,
    rect_id: Option<&'static str>,
) -> Tool {
    Tool {
        id,
        label,
        icon,
        shortcut,
        menu,
        group,
        docs,
        rect_id,
    }
}

use Docs::{Any, Schematic, Symbol};
use ToolGroup as G;
use ToolMenu as M;

/// Every tool, in menu order.
#[rustfmt::skip]
pub const TOOLS: &[Tool] = &[
    // Schematic / Symbol
    t("doc.make_symbol", "Make Symbol", Some(IconId::EditSymbol), "", M::Document, G::Document, Schematic, Some("ribbon.inspect.make_symbol")),
    t("doc.make_symbol_power", "Make Symbol (Power Top/Bottom)", None, "", M::Document, G::Document, Schematic, None),
    t("doc.descend", "Descend into Subcircuit", Some(IconId::Descend), "", M::Document, G::Document, Schematic, None),
    t("doc.ascend", "Ascend to Parent", Some(IconId::Ascend), "", M::Document, G::Document, Schematic, None),
    t("doc.make_subcircuit", "Make Subcircuit...", None, "", M::Document, G::Document, Schematic, None),
    t("doc.dissolve_subcircuit", "Dissolve Subcircuit", None, "", M::Document, G::Document, Schematic, None),
    t("doc.export_spice", "Export SPICE...", Some(IconId::Download), "", M::Document, G::Document, Schematic, None),
    t("doc.export_verilog", "Export Verilog...", None, "", M::Document, G::Document, Schematic, None),
    t("doc.export_vhdl", "Export VHDL...", None, "", M::Document, G::Document, Schematic, None),
    t("doc.export_xschem", "Export for xschem...", None, "", M::Document, G::Document, Any, None),
    t("draw.pin", "Pin", Some(IconId::Pin), "P", M::Document, G::Draw, Symbol, Some("ribbon.tool.draw_pin")),
    t("draw.line", "Line", Some(IconId::Line), "Shift+L", M::Document, G::Draw, Any, Some("ribbon.tool.draw_line")),
    t("draw.rect", "Rect", Some(IconId::Rect), "", M::Document, G::Draw, Any, Some("ribbon.tool.draw_rect")),
    t("draw.arc", "Arc", Some(IconId::Arc), "", M::Document, G::Draw, Symbol, Some("ribbon.tool.draw_arc")),
    t("draw.polygon", "Polygon", Some(IconId::Polygon), "", M::Document, G::Draw, Symbol, Some("ribbon.tool.draw_polygon")),
    t("draw.text", "Text", Some(IconId::Text), "T", M::Document, G::Draw, Any, Some("ribbon.tool.draw_text")),
    // View
    t("view.fit", "Fit", Some(IconId::Maximize), "F", M::View, G::View, Any, Some("ribbon.fit")),
    t("view.fit_selection", "Fit Selection", Some(IconId::Maximize), "Shift+Z", M::View, G::View, Any, None),
    t("view.zoom_in", "Zoom In", Some(IconId::ZoomIn), "+", M::View, G::View, Any, None),
    t("view.zoom_out", "Zoom Out", Some(IconId::ZoomOut), "-", M::View, G::View, Any, None),
    t("view.grid", "Grid", Some(IconId::Grid), "Shift+G", M::View, G::View, Any, Some("ribbon.grid")),
    t("view.pins", "Pins", Some(IconId::Pin), "", M::View, G::View, Any, Some("ribbon.pins")),
    t("view.param_labels", "Parameter Labels", None, "", M::View, G::View, Schematic, None),
    t("view.compact_helpers", "Compact Helper Blocks", None, "", M::View, G::View, Schematic, None),
    t("view.text_larger", "Larger Schematic Text", None, "", M::View, G::View, Any, None),
    t("view.text_smaller", "Smaller Schematic Text", None, "", M::View, G::View, Any, None),
    t("view.text_reset", "Schematic Text at Its Own Size", None, "", M::View, G::View, Any, None),
    t("panel.browser", "Browser", None, "", M::View, G::Panels, Any, None),
    t("panel.inspector", "Inspector", None, "", M::View, G::Panels, Any, None),
    t("panel.workspace", "Workspace Files", Some(IconId::Folder), "", M::View, G::Panels, Any, None),
    t("panel.history", "History", Some(IconId::Clock), "Shift+Ctrl/Cmd+H", M::View, G::Panels, Any, None),
    t("view.history_bar", "History Timeline Bar", None, "", M::View, G::Panels, Any, None),
    t("panel.waveforms", "Waveforms", Some(IconId::Waveform), "", M::View, G::Panels, Schematic, None),
    t("panel.console", "Script Console", Some(IconId::Terminal), "", M::View, G::Panels, Any, None),
    t("panel.digital", "Digital Sources", Some(IconId::FileText), "", M::View, G::Panels, Any, None),
    t("panel.layout", "Layout", Some(IconId::Polygon), "", M::View, G::Panels, Any, None),
    // Edit
    t("edit.undo", "Undo", Some(IconId::Undo), "Ctrl/Cmd+Z", M::Edit, G::Modify, Any, None),
    t("edit.redo", "Redo", Some(IconId::Redo), "Ctrl/Cmd+Shift+Z", M::Edit, G::Modify, Any, None),
    t("tool.select", "Select", Some(IconId::Select), "Esc", M::Edit, G::View, Any, Some("ribbon.tool.select")),
    t("tool.box_select", "Box Select", Some(IconId::BoxSelect), "B", M::Edit, G::View, Any, Some("ribbon.tool.box_select")),
    t("tool.components", "Part Search", Some(IconId::Search), "A", M::Edit, G::Parts, Schematic, Some("ribbon.tool.components")),
    t("tool.place", "Place", Some(IconId::Place), "I", M::Edit, G::Parts, Schematic, Some("ribbon.tool.place")),
    t("library.import_model", "Import Model File...", Some(IconId::Upload), "", M::Edit, G::Parts, Any, None),
    t("place.resistor", "Resistor", Some(IconId::Resistor), "R", M::Edit, G::Parts, Schematic, None),
    t("place.capacitor", "Capacitor", Some(IconId::Capacitor), "C", M::Edit, G::Parts, Schematic, None),
    t("place.inductor", "Inductor", Some(IconId::Inductor), "L", M::Edit, G::Parts, Schematic, None),
    t("place.diode", "Diode", Some(IconId::Diode), "D", M::Edit, G::Parts, Schematic, None),
    t("place.nmos", "NMOS", Some(IconId::Nmos), "Shift+N", M::Edit, G::Parts, Schematic, None),
    t("place.pmos", "PMOS", Some(IconId::Pmos), "Shift+P", M::Edit, G::Parts, Schematic, None),
    t("place.npn", "NPN", Some(IconId::Npn), "", M::Edit, G::Parts, Schematic, None),
    t("place.vsource", "Voltage Source", Some(IconId::VSource), "V", M::Edit, G::Power, Schematic, None),
    t("place.isource", "Current Source", None, "Shift+I", M::Edit, G::Power, Schematic, None),
    t("place.ground", "Ground", Some(IconId::Ground), "G", M::Edit, G::Power, Schematic, None),
    t("place.supply", "Supply", Some(IconId::Supply), "Shift+V", M::Edit, G::Power, Schematic, None),
    t("place.port", "Port", Some(IconId::Port), "", M::Edit, G::Power, Schematic, None),
    t("tool.wire", "Wire", Some(IconId::Wire), "W", M::Edit, G::Wire, Schematic, Some("ribbon.tool.wire")),
    t("place.net_label", "Net Label", Some(IconId::NetLabel), "N", M::Edit, G::Wire, Schematic, None),
    t("edit.copy", "Copy", None, "Ctrl/Cmd+C", M::Edit, G::Clipboard, Any, Some("ribbon.edit.copy")),
    t("edit.cut", "Cut", None, "Ctrl/Cmd+X", M::Edit, G::Clipboard, Any, Some("ribbon.edit.cut")),
    t("edit.paste", "Paste", None, "Ctrl/Cmd+V", M::Edit, G::Clipboard, Any, Some("ribbon.edit.paste")),
    t("edit.duplicate", "Duplicate", Some(IconId::Duplicate), "Ctrl/Cmd+D", M::Edit, G::Modify, Any, Some("ribbon.edit.duplicate")),
    t("edit.move", "Move", None, "M", M::Edit, G::Modify, Any, Some("ribbon.edit.move")),
    t("edit.rotate", "Rotate", Some(IconId::RotateCw), "Ctrl/Cmd+R", M::Edit, G::Modify, Any, None),
    t("edit.mirror", "Mirror", Some(IconId::FlipH), "X", M::Edit, G::Modify, Any, None),
    t("edit.mirror_y", "Mirror Vertically", Some(IconId::FlipV), "Y", M::Edit, G::Modify, Any, None),
    t("edit.delete", "Delete", Some(IconId::Trash), "Del", M::Edit, G::Modify, Any, None),
    t("edit.rubberband", "Rubberband", None, "U", M::Edit, G::Modify, Schematic, Some("ribbon.edit.rubberband")),
    t("edit.snap", "Snap to Grid", Some(IconId::Grid), "", M::Edit, G::Modify, Any, Some("ribbon.edit.snap")),
    // Inspect
    t("inspect.netlist", "Netlist", Some(IconId::Spice), "", M::Inspect, G::Inspect, Schematic, Some("ribbon.inspect.netlist")),
    t("inspect.highlight", "Highlight Net", Some(IconId::Net), "K", M::Inspect, G::Inspect, Schematic, Some("ribbon.inspect.highlight")),
    t("inspect.clear_highlight", "Clear Highlights", None, "Shift+K", M::Inspect, G::Inspect, Schematic, None),
    t("inspect.find", "Find & Replace", Some(IconId::Search), "Ctrl/Cmd+F", M::Inspect, G::Inspect, Any, Some("ribbon.inspect.find")),
    t("inspect.erc", "Run ERC", Some(IconId::Info), "", M::Inspect, G::Inspect, Schematic, Some("ribbon.inspect.erc")),
    t("inspect.layout_checks", "Layout Checks (DRC, LVS)", Some(IconId::Ruler), "", M::Inspect, G::Inspect, Any, None),
    // Simulate
    t("sim.run", "Run", Some(IconId::Play), "F5", M::Simulate, G::Simulate, Schematic, Some("ribbon.sim.run")),
    t("sim.directive", "SPICE Directive / Analysis...", Some(IconId::Spice), "S", M::Simulate, G::Simulate, Schematic, Some("ribbon.sim.directive")),
    t("tool.probe", "Probe", Some(IconId::Probe), "P", M::Simulate, G::Simulate, Schematic, Some("ribbon.tool.probe")),
    t("sim.setup", "Setup & Log", Some(IconId::Sliders), "", M::Simulate, G::Simulate, Schematic, Some("ribbon.sim.drawer")),
    t("sim.op_badges", "Operating Point Badges", None, "", M::Simulate, G::Simulate, Schematic, Some("ribbon.sim.op_badges")),
    t("sim.open_waves", "Open Waveform Files...", Some(IconId::Waveform), "", M::Simulate, G::Simulate, Any, None),
    t("sim.import_raw", "Import waveforms", Some(IconId::Upload), "", M::Simulate, G::Simulate, Schematic, Some("ribbon.sim.import_raw")),
];

/// The quick bar a new user gets.
pub const DEFAULT_QUICK_BAR: &[&str] = &[
    "tool.select",
    "tool.box_select",
    "view.zoom_in",
    "view.zoom_out",
    "view.fit",
    "place.resistor",
    "place.capacitor",
    "place.inductor",
    "place.diode",
    "place.nmos",
    "place.pmos",
    "place.npn",
    "tool.components",
    "place.vsource",
    "place.ground",
    "place.supply",
    "place.port",
    "tool.wire",
    "place.net_label",
    "draw.pin",
    "draw.line",
    "draw.rect",
    "draw.arc",
    "draw.polygon",
    "draw.text",
    "edit.rotate",
    "edit.mirror",
    "edit.duplicate",
    "edit.delete",
    "tool.probe",
    "sim.run",
];

/// The tool with this id.
#[must_use]
pub fn tool(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.id == id)
}

/// Tools of `menu` that apply to the document, in menu order.
#[must_use]
pub fn menu_tools(menu: ToolMenu, schematic: bool) -> Vec<&'static Tool> {
    TOOLS
        .iter()
        .filter(|tool| tool.menu == menu && tool.applies(schematic))
        .collect()
}
