// SPDX-License-Identifier: GPL-3.0-or-later
//! Panels that float, dock, share a dock as tabs, fill the view or have an OS
//! window of their own.
//!
//! * [`state`]: which panels are open and where ([`PanelLayout`]).
//! * [`spec`]: per-panel constants ([`PanelSpec`]).
//! * [`geometry`]: pure placement maths for floating panels.
//! * [`host`]: the floating window ([`show_floating_panel`]).
//! * `card`, `press`: its collapsed card, move and resize.
//! * `side`, `edge_tab`: side cards and the edge tabs they collapse to.
//! * [`saved`]: what of the layout survives a restart ([`SavedLayout`]).
//! * [`dock`]: docks and full tabs ([`show_dock`], [`show_full_panel`]).
//! * [`switcher`]: the placement buttons ([`PlacementSwitcher`]).

mod card;
mod cover;
pub mod dock;
mod edge_tab;
pub mod geometry;
mod header;
pub mod host;
mod press;
pub mod saved;
mod side;
pub mod spec;
pub mod state;
pub mod switcher;

pub use dock::{
    Dock, DockOutput, DockSides, DockTab, PageOutput, forget_dock_sizes, min_side_width,
    show_beside_panel, show_dock, show_full_panel, show_page_panel, show_window_panel,
};
pub use geometry::{PanelEnv, WindowGeometry, clamp_pos_in_canvas, edge_of};
pub use host::{
    InstanceTitle, PanelEvent, PanelFrame, PanelInstance, PanelOutput, PanelView,
    show_floating_panel,
};
pub(crate) use host::{SlotRoom, font_scale, slots_fit_header};
pub use saved::SavedLayout;
pub use spec::{
    ASSISTANT, BROWSER, DockSize, ERC, FIND, HISTORY, INSPECTOR, NETLIST, PanelAnchor, PanelSpec,
    SCRIPT_CONSOLE, SIM_SETUP, SideCard, WAVEFORMS, WORKSPACE, spec,
};
pub use state::{DockSide, FloatingId, PanelId, PanelLayout, PanelPlacement, PanelState};
pub use switcher::{PlacementChoice, PlacementSwitcher, SwitcherOutput};
