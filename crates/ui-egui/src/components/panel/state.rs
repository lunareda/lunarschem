// SPDX-License-Identifier: GPL-3.0-or-later
//! The single owner of panel open / collapsed / placement state for the workspace.
//!
//! A panel that [requires a schematic](super::PanelSpec::requires_schematic) is
//! hidden, not closed, while a symbol is active, so most queries take
//! `has_schematic`.

use egui::{Pos2, Vec2};

use super::cover::Cover;
use super::geometry::WindowGeometry;
use super::host::{PanelEvent, PanelOutput};
use super::saved::{Sides, dock_size};
use super::spec::spec;

/// Panels drawn by the panel host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PanelId {
    Browser,
    Inspector,
    ScriptConsole,
    Netlist,
    Waveforms,
    Erc,
    FindReplace,
    SimSetup,
    Assistant,
    Digital,
    LayoutChecks,
    Layout,
    Workspace,
    History,
}

impl PanelId {
    /// Every panel, in tab order.
    pub const ALL: [Self; 14] = [
        Self::Browser,
        Self::Inspector,
        Self::ScriptConsole,
        Self::Netlist,
        Self::Waveforms,
        Self::Erc,
        Self::FindReplace,
        Self::SimSetup,
        Self::Assistant,
        Self::Digital,
        Self::LayoutChecks,
        Self::Layout,
        Self::Workspace,
        Self::History,
    ];
}

/// One floating window in the stacking order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FloatingId {
    /// One of the main panels.
    Main(PanelId),
    /// A pinned panel, by its key.
    Pinned(u64),
}

/// Where a panel is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelPlacement {
    Floating,
    DockLeft,
    DockRight,
    DockBottom,
    /// A view of its own, reached from the top bar.
    FullTab,
    /// A system window of its own. Drawn as [`Self::Floating`] where the host
    /// cannot open one; see [`PanelLayout::placement`].
    Window,
}

impl PanelPlacement {
    pub const ALL: [Self; 6] = [
        Self::DockLeft,
        Self::DockRight,
        Self::DockBottom,
        Self::Floating,
        Self::FullTab,
        Self::Window,
    ];

    /// Stable name, used in control ids and by the web bridge.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::DockLeft => "left",
            Self::DockRight => "right",
            Self::DockBottom => "bottom",
            Self::Floating => "float",
            Self::FullTab => "tab",
            Self::Window => "window",
        }
    }
}

/// A side of the workspace that panels dock to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockSide {
    Left,
    Right,
    Bottom,
}

impl DockSide {
    #[must_use]
    pub const fn placement(self) -> PanelPlacement {
        match self {
            Self::Left => PanelPlacement::DockLeft,
            Self::Right => PanelPlacement::DockRight,
            Self::Bottom => PanelPlacement::DockBottom,
        }
    }

    /// The side across the canvas, which shares the width with this one.
    #[must_use]
    pub const fn opposite(self) -> Option<Self> {
        match self {
            Self::Left => Some(Self::Right),
            Self::Right => Some(Self::Left),
            Self::Bottom => None,
        }
    }
}

/// View state of one panel. Feature content lives with the feature, not here.
///
/// Change `open` and `placement` through [`PanelLayout`] so the active panels
/// stay right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelState {
    pub open: bool,
    /// Only floating panels collapse.
    pub collapsed: bool,
    pub placement: PanelPlacement,
    /// The last docked or floating placement, which is what a restart keeps.
    pub resting: PanelPlacement,
    /// Top-left of the floating window once the user has moved it.
    pub floating_pos: Option<Pos2>,
    /// Outer size of the floating window once the user has resized it.
    pub floating_size: Option<Vec2>,
    /// Top-left of the collapsed title card once the user has moved it. Side
    /// cards collapse to edge tabs, which do not move.
    pub collapsed_pos: Option<Pos2>,
    /// The canvas edge a side card belongs to, once the user has placed it at
    /// one; `None` is where it first stood.
    pub edge: Option<DockSide>,
    /// Where the OS window was last seen.
    pub window: WindowGeometry,
}

impl PanelState {
    pub(crate) const fn new(placement: PanelPlacement) -> Self {
        Self {
            open: false,
            collapsed: false,
            placement,
            resting: placement,
            floating_pos: None,
            floating_size: None,
            collapsed_pos: None,
            edge: None,
            window: WindowGeometry {
                pos: None,
                size: None,
            },
        }
    }
}

/// State of every panel, shared by all open documents.
#[derive(Debug, Clone)]
pub struct PanelLayout {
    pub browser: PanelState,
    pub inspector: PanelState,
    pub script_console: PanelState,
    pub netlist: PanelState,
    pub waveforms: PanelState,
    pub erc: PanelState,
    pub find: PanelState,
    pub sim_setup: PanelState,
    pub assistant: PanelState,
    pub digital: PanelState,
    pub layout_checks: PanelState,
    pub layout: PanelState,
    pub workspace: PanelState,
    pub history: PanelState,
    /// Floating windows from least to most recently opened or touched.
    recent: Vec<FloatingId>,
    /// Set when `recent` changed and the windows need restacking.
    restack: bool,
    active_left: Option<PanelId>,
    active_right: Option<PanelId>,
    active_bottom: Option<PanelId>,
    active_tab: Option<PanelId>,
    /// The file tab shown instead of the document or a panel's tab.
    front_file: Option<u64>,
    /// Width of the side docks and height of the bottom one, where known.
    pub(super) dock_sizes: Sides<f32>,
    /// The sizes egui remembers for the docks no longer hold.
    forget_dock_sizes: bool,
    /// The host can open OS windows.
    os_windows: bool,
    /// The host offered to open windows and then did not.
    os_windows_refused: bool,
    /// The window is in the phone size class: panels show as sheets or pages.
    phone: bool,
    /// Windows the user asked for again, to be brought to the front.
    focus_requests: Vec<FloatingId>,
    /// What hides shared panels from the active document.
    pub(crate) cover: Cover,
}

/// Where `id` is drawn on a phone.
#[must_use]
pub const fn phone_placement(id: PanelId) -> PanelPlacement {
    match id {
        PanelId::Browser
        | PanelId::Inspector
        | PanelId::Erc
        | PanelId::FindReplace
        | PanelId::Workspace
        | PanelId::History => PanelPlacement::Floating,
        PanelId::ScriptConsole
        | PanelId::Netlist
        | PanelId::Waveforms
        | PanelId::SimSetup
        | PanelId::Assistant
        | PanelId::Digital
        | PanelId::LayoutChecks
        | PanelId::Layout => PanelPlacement::FullTab,
    }
}

impl Default for PanelLayout {
    fn default() -> Self {
        let state = |id| PanelState::new(spec(id).default_placement);
        // Panels that cannot be closed are there from the start.
        let standing = |id| PanelState {
            open: true,
            ..state(id)
        };
        Self {
            browser: standing(PanelId::Browser),
            inspector: standing(PanelId::Inspector),
            script_console: state(PanelId::ScriptConsole),
            netlist: state(PanelId::Netlist),
            waveforms: state(PanelId::Waveforms),
            erc: state(PanelId::Erc),
            find: state(PanelId::FindReplace),
            sim_setup: state(PanelId::SimSetup),
            assistant: state(PanelId::Assistant),
            digital: state(PanelId::Digital),
            layout_checks: state(PanelId::LayoutChecks),
            layout: state(PanelId::Layout),
            workspace: state(PanelId::Workspace),
            history: state(PanelId::History),
            recent: PanelId::ALL.map(FloatingId::Main).to_vec(),
            restack: false,
            active_left: None,
            active_right: None,
            active_bottom: None,
            active_tab: None,
            front_file: None,
            dock_sizes: Sides::default(),
            forget_dock_sizes: false,
            os_windows: false,
            os_windows_refused: false,
            phone: false,
            focus_requests: Vec::new(),
            cover: Cover::default(),
        }
    }
}

impl PanelLayout {
    #[must_use]
    pub const fn get(&self, id: PanelId) -> &PanelState {
        match id {
            PanelId::Browser => &self.browser,
            PanelId::Inspector => &self.inspector,
            PanelId::ScriptConsole => &self.script_console,
            PanelId::Netlist => &self.netlist,
            PanelId::Waveforms => &self.waveforms,
            PanelId::Erc => &self.erc,
            PanelId::FindReplace => &self.find,
            PanelId::SimSetup => &self.sim_setup,
            PanelId::Assistant => &self.assistant,
            PanelId::Digital => &self.digital,
            PanelId::LayoutChecks => &self.layout_checks,
            PanelId::Layout => &self.layout,
            PanelId::Workspace => &self.workspace,
            PanelId::History => &self.history,
        }
    }

    pub const fn get_mut(&mut self, id: PanelId) -> &mut PanelState {
        match id {
            PanelId::Browser => &mut self.browser,
            PanelId::Inspector => &mut self.inspector,
            PanelId::ScriptConsole => &mut self.script_console,
            PanelId::Netlist => &mut self.netlist,
            PanelId::Waveforms => &mut self.waveforms,
            PanelId::Erc => &mut self.erc,
            PanelId::FindReplace => &mut self.find,
            PanelId::SimSetup => &mut self.sim_setup,
            PanelId::Assistant => &mut self.assistant,
            PanelId::Digital => &mut self.digital,
            PanelId::LayoutChecks => &mut self.layout_checks,
            PanelId::Layout => &mut self.layout,
            PanelId::Workspace => &mut self.workspace,
            PanelId::History => &mut self.history,
        }
    }

    /// Tell the layout whether the host can open OS windows.
    pub fn set_os_windows(&mut self, supported: bool) {
        self.os_windows = supported && !self.os_windows_refused;
    }

    /// Stop using OS windows: the host embedded one it was asked to open.
    pub(crate) fn refuse_os_windows(&mut self) {
        self.os_windows_refused = true;
        self.os_windows = false;
    }

    #[must_use]
    pub const fn os_windows(&self) -> bool {
        self.os_windows
    }

    /// Tell the layout whether the window is in the phone size class. The
    /// placements the user chose are kept for a larger window.
    pub fn set_phone(&mut self, phone: bool) {
        self.phone = phone;
    }

    #[must_use]
    pub const fn phone(&self) -> bool {
        self.phone
    }

    /// Where `id` is drawn. Without OS windows a window panel floats. On a
    /// phone the side panels, ERC and Find float, to be drawn as bottom
    /// sheets, and every other panel is a page of its own (the mobile plan,
    /// section 3).
    #[must_use]
    pub const fn placement(&self, id: PanelId) -> PanelPlacement {
        if self.phone {
            return phone_placement(id);
        }
        self.preferred_placement(id)
    }

    /// Where the user wants `id`, as far as the host allows, whatever the
    /// window's size: without OS windows a window panel floats.
    #[must_use]
    pub const fn preferred_placement(&self, id: PanelId) -> PanelPlacement {
        match self.get(id).placement {
            PanelPlacement::Window if !self.os_windows => PanelPlacement::Floating,
            placement => placement,
        }
    }

    /// Whether `id` is drawn in an OS window, when open.
    #[must_use]
    pub fn in_window(&self, id: PanelId) -> bool {
        self.placement(id) == PanelPlacement::Window
    }

    /// Ask for the open window `id` to be brought to the front.
    pub(crate) fn request_focus(&mut self, id: FloatingId) {
        self.focus_requests.push(id);
    }

    /// Whether the shared panel is hidden from the active document.
    #[must_use]
    pub fn is_covered(&self, id: PanelId) -> bool {
        self.cover.hides(id)
    }

    /// Show the tab of `id`, a full tab or the active document's own.
    pub(crate) fn select_tab(&mut self, id: PanelId) {
        self.active_tab = Some(id);
        self.front_file = None;
    }

    /// Show the tab of file `id`.
    pub(crate) fn select_file(&mut self, id: u64) {
        self.active_tab = None;
        self.front_file = Some(id);
    }

    /// The file tab in front.
    #[must_use]
    pub(crate) const fn front_file(&self) -> Option<u64> {
        self.front_file
    }

    /// The windows asked for since the last call.
    pub(crate) fn take_focus_requests(&mut self) -> Vec<FloatingId> {
        std::mem::take(&mut self.focus_requests)
    }

    /// Whether the shared panel `id` can be shown.
    fn available(&self, id: PanelId, has_schematic: bool) -> bool {
        self.get(id).open && !self.is_covered(id) && (has_schematic || !spec(id).requires_schematic)
    }

    /// Open panels docked on `side`, in tab order.
    pub fn docked(&self, side: DockSide, has_schematic: bool) -> impl Iterator<Item = PanelId> {
        PanelId::ALL.into_iter().filter(move |&id| {
            self.available(id, has_schematic) && self.placement(id) == side.placement()
        })
    }

    /// The panels of [`Self::docked`] that the tab in front leaves on screen, all of them beside
    /// a document.
    pub fn docked_here(
        &self,
        side: DockSide,
        has_schematic: bool,
    ) -> impl Iterator<Item = PanelId> {
        let documents = self.documents_shown(has_schematic);
        self.docked(side, has_schematic)
            .filter(move |&id| documents || self.stays_beside_tabs(id))
    }

    /// No file or panel tab is in front.
    fn documents_shown(&self, has_schematic: bool) -> bool {
        self.active_tab(has_schematic).is_none() && self.front_file.is_none()
    }

    /// Whether `id` can be on screen with a file or panel tab. A phone shows one page at a time.
    fn stays_beside_tabs(&self, id: PanelId) -> bool {
        spec(id).beside_tabs && !self.phone
    }

    /// The panel whose content `side` shows.
    #[must_use]
    pub fn active(&self, side: DockSide, has_schematic: bool) -> Option<PanelId> {
        self.chosen(side)
            .filter(|&id| {
                self.docked_here(side, has_schematic)
                    .any(|other| other == id)
            })
            .or_else(|| self.docked_here(side, has_schematic).next())
    }

    /// The dock tab last picked on `side`.
    pub(super) const fn chosen(&self, side: DockSide) -> Option<PanelId> {
        match side {
            DockSide::Left => self.active_left,
            DockSide::Right => self.active_right,
            DockSide::Bottom => self.active_bottom,
        }
    }

    /// Size of the dock on `side`, if it was shown or restored.
    pub(crate) fn dock_size(&self, side: DockSide) -> Option<f32> {
        self.dock_sizes.get(side)
    }

    pub(crate) fn set_dock_size(&mut self, side: DockSide, size: f32) {
        if let Some(size) = dock_size(size) {
            self.dock_sizes.set(side, Some(size));
        }
    }

    /// Whether the docks have to be sized afresh; asking clears the request.
    pub(crate) fn take_dock_reset(&mut self) -> bool {
        std::mem::take(&mut self.forget_dock_sizes)
    }

    /// Finish replacing the panel states: stacking, dock sizes and tabs.
    pub(super) fn restart(&mut self, sizes: Sides<f32>, active: Sides<PanelId>) {
        self.recent = Self::default().recent;
        self.restack = true;
        self.focus_requests.clear();
        // A document's own tab stays in view.
        self.active_tab = self.active_tab.filter(|&id| self.cover.is_tabbed(id));
        self.active_left = active.left;
        self.active_right = active.right;
        self.active_bottom = active.bottom;
        self.dock_sizes = sizes;
        self.forget_dock_sizes = true;
    }

    /// Open panels that have a tab of their own in the top bar.
    pub fn full_tabs(&self, has_schematic: bool) -> impl Iterator<Item = PanelId> {
        PanelId::ALL.into_iter().filter(move |&id| {
            self.cover.is_tabbed(id)
                || (self.available(id, has_schematic)
                    && self.placement(id) == PanelPlacement::FullTab)
        })
    }

    /// The panel replacing the document view, if any.
    #[must_use]
    pub fn active_tab(&self, has_schematic: bool) -> Option<PanelId> {
        self.active_tab
            .filter(|&id| self.full_tabs(has_schematic).any(|other| other == id))
    }

    /// On screen, possibly as a collapsed card.
    #[must_use]
    pub fn is_shown(&self, id: PanelId, has_schematic: bool) -> bool {
        if self.cover.is_tabbed(id) {
            return self.active_tab(has_schematic) == Some(id);
        }
        if !self.available(id, has_schematic) {
            return false;
        }
        let docked = |side| self.active(side, has_schematic) == Some(id);
        match self.placement(id) {
            PanelPlacement::Window => true,
            PanelPlacement::Floating => {
                self.documents_shown(has_schematic) || self.stays_beside_tabs(id)
            }
            PanelPlacement::DockLeft => docked(DockSide::Left),
            PanelPlacement::DockRight => docked(DockSide::Right),
            PanelPlacement::DockBottom => docked(DockSide::Bottom),
            PanelPlacement::FullTab => self.active_tab(has_schematic) == Some(id),
        }
    }

    /// On screen with its body.
    #[must_use]
    pub fn is_expanded(&self, id: PanelId, has_schematic: bool) -> bool {
        self.is_shown(id, has_schematic) && !self.get(id).collapsed
    }

    /// Make `id` the most recently used panel, in front of the others.
    pub fn touch(&mut self, id: PanelId) {
        self.raise(FloatingId::Main(id));
    }

    /// Put a floating window, main or pinned, in front of the others.
    pub fn raise(&mut self, id: FloatingId) {
        if self.recent.last() != Some(&id) {
            self.recent.retain(|&other| other != id);
            self.recent.push(id);
            self.restack = true;
        }
    }

    /// Drop a pinned panel that was closed from the stacking order.
    pub fn forget_pinned(&mut self, key: u64) {
        self.recent.retain(|&id| id != FloatingId::Pinned(key));
        self.restack = true;
    }

    /// Floating windows from the back to the front.
    pub fn stacking(&self) -> impl DoubleEndedIterator<Item = FloatingId> + '_ {
        self.recent.iter().copied()
    }

    /// Ask for the windows to be restacked on a later frame.
    pub fn request_restack(&mut self) {
        self.restack = true;
    }

    /// Whether the windows need restacking; asking clears the request.
    pub fn take_restack(&mut self) -> bool {
        std::mem::take(&mut self.restack)
    }

    /// The expanded floating panel used most recently, among those that can be
    /// closed: the one Esc closes.
    /// `pinned` says whether the pinned panel with a key is expanded on screen.
    #[must_use]
    pub fn front_floating(
        &self,
        has_schematic: bool,
        pinned: impl Fn(u64) -> bool,
    ) -> Option<FloatingId> {
        self.stacking().rev().find(|&id| match id {
            FloatingId::Main(id) => {
                spec(id).closable
                    && self.placement(id) == PanelPlacement::Floating
                    && !self.is_covered(id)
                    && self.is_expanded(id, has_schematic)
            }
            FloatingId::Pinned(key) => pinned(key),
        })
    }

    /// Open, expand and bring a panel to the front.
    pub fn open(&mut self, id: PanelId) {
        self.cover.restore(id);
        self.touch(id);
        // A window that was closed comes back in front even if it was last used.
        self.restack = true;
        let placement = self.placement(id);
        let state = self.get_mut(id);
        state.open = true;
        state.collapsed = false;
        match placement {
            PanelPlacement::Window => {
                self.focus_requests.push(FloatingId::Main(id));
                return;
            }
            PanelPlacement::FullTab => {
                self.select_tab(id);
                return;
            }
            PanelPlacement::Floating => {}
            PanelPlacement::DockLeft => self.active_left = Some(id),
            PanelPlacement::DockRight => self.active_right = Some(id),
            PanelPlacement::DockBottom => self.active_bottom = Some(id),
        }
        if !self.stays_beside_tabs(id) {
            self.show_documents();
        }
    }

    /// Open a panel, in front on its side, without leaving the full tab that is
    /// being viewed.
    pub fn open_in_background(&mut self, id: PanelId) {
        self.cover.restore(id);
        let placement = self.placement(id);
        let state = self.get_mut(id);
        state.open = true;
        state.collapsed = false;
        match placement {
            PanelPlacement::DockLeft => self.active_left = Some(id),
            PanelPlacement::DockRight => self.active_right = Some(id),
            PanelPlacement::DockBottom => self.active_bottom = Some(id),
            PanelPlacement::Floating | PanelPlacement::FullTab | PanelPlacement::Window => {}
        }
    }

    /// Close a panel. One that cannot be closed stays.
    pub fn close(&mut self, id: PanelId) {
        if !spec(id).closable {
            return;
        }
        self.get_mut(id).open = false;
        self.hand_over(id);
    }

    /// Give up whatever `id` was the active panel of.
    fn hand_over(&mut self, id: PanelId) {
        if self.active_tab == Some(id) {
            self.active_tab = None;
        }
        // A dock falls back to another panel on the same side, or to none.
        let next = |side: DockSide| {
            PanelId::ALL.into_iter().find(|&other| {
                other != id && self.get(other).open && self.get(other).placement == side.placement()
            })
        };
        let [left, right, bottom] = [DockSide::Left, DockSide::Right, DockSide::Bottom].map(next);
        if self.active_left == Some(id) {
            self.active_left = left;
        }
        if self.active_right == Some(id) {
            self.active_right = right;
        }
        if self.active_bottom == Some(id) {
            self.active_bottom = bottom;
        }
    }

    /// Return to the document view, leaving panel tabs open.
    pub fn show_documents(&mut self) {
        self.active_tab = None;
        self.front_file = None;
    }

    /// Move a panel. Placements the panel does not allow are ignored.
    pub fn set_placement(&mut self, id: PanelId, placement: PanelPlacement) {
        if !spec(id).allowed.contains(&placement) || self.get(id).placement == placement {
            return;
        }
        self.hand_over(id);
        let state = self.get_mut(id);
        state.placement = placement;
        if !matches!(placement, PanelPlacement::Window | PanelPlacement::FullTab) {
            state.resting = placement;
        }
        state.collapsed = false;
        // Sending a panel to a window again places it afresh, which is the way
        // back for one that was left out of reach.
        if placement == PanelPlacement::Window {
            state.window.pos = None;
        }
        if state.open {
            self.open(id);
        }
    }

    /// Collapse or expand a floating panel. Collapsing a docked panel that
    /// cannot be closed returns it to the edge it was docked at.
    pub fn set_collapsed(&mut self, id: PanelId, collapsed: bool) {
        if collapsed && !spec(id).closable && self.placement(id) != PanelPlacement::Floating {
            let side = match self.placement(id) {
                PanelPlacement::DockLeft => Some(DockSide::Left),
                PanelPlacement::DockRight => Some(DockSide::Right),
                _ => None,
            };
            self.set_placement(id, PanelPlacement::Floating);
            if spec(id).side.is_some() && side.is_some() {
                let state = self.get_mut(id);
                state.edge = side;
                state.floating_pos = None;
            }
        }
        let floating = self.placement(id) == PanelPlacement::Floating;
        self.get_mut(id).collapsed = collapsed && floating;
        if !collapsed && floating {
            self.touch(id);
        }
    }

    /// Carry out what the user asked for in a panel's header or tab.
    pub fn apply_event(&mut self, id: PanelId, event: PanelEvent) {
        match event {
            PanelEvent::Close => self.close(id),
            PanelEvent::Collapse => self.set_collapsed(id, true),
            PanelEvent::Expand => self.set_collapsed(id, false),
            PanelEvent::Place(placement) => self.set_placement(id, placement),
            PanelEvent::Activate => self.open(id),
            // Pinned panels are not part of this layout.
            PanelEvent::Pin => {}
        }
    }

    /// Write back the floating geometry the host reported for this frame.
    ///
    /// Only geometry is applied, so changes a panel body made to the layout
    /// while it was drawn are kept.
    pub fn apply_geometry(&mut self, id: PanelId, output: &PanelOutput) {
        let state = self.get_mut(id);
        state.floating_pos = output.floating_pos;
        state.floating_size = output.floating_size;
        state.collapsed_pos = output.collapsed_pos;
        state.edge = output.edge;
        if output.pressed {
            self.touch(id);
        }
    }
}

#[cfg(test)]
mod tests;
