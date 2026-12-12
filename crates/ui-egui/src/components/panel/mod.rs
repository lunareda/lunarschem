// SPDX-License-Identifier: GPL-3.0-or-later
//! Panels that float, dock, share a dock as tabs, fill the view or have an OS
//! window of their own.
//!
//! * [`state`]: which panels are open and where ([`PanelLayout`]).
//! * [`spec`]: per-panel constants ([`PanelSpec`]).
//! * [`geometry`]: pure placement maths for floating panels.
//! * [`host`]: the floating window ([`show_floating_panel`]).
//! * [`dock`]: docks and full tabs ([`show_dock`], [`show_full_panel`]).
//! * [`switcher`]: the placement buttons ([`PlacementSwitcher`]).

mod cover;
pub mod dock;
pub mod geometry;
mod header;
pub mod host;
pub mod spec;
pub mod state;
pub mod switcher;

pub use dock::{DockOutput, DockSides, DockTab, show_dock, show_full_panel, show_window_panel};
pub use geometry::{PanelEnv, WindowGeometry, clamp_pos_in_canvas};
pub use host::{
    InstanceTitle, PanelEvent, PanelFrame, PanelInstance, PanelOutput, PanelView,
    show_floating_panel,
};
pub(crate) use host::{SlotRoom, font_scale, slots_fit_header};
pub use spec::{
    ASSISTANT, DockSize, ERC, FIND, NETLIST, PanelAnchor, PanelSpec, SCRIPT_CONSOLE, SIM_SETUP,
    WAVEFORMS, spec,
};
pub use state::{DockSide, FloatingId, PanelId, PanelLayout, PanelPlacement, PanelState};
pub use switcher::{PlacementChoice, PlacementSwitcher, SwitcherOutput};
