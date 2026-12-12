// SPDX-License-Identifier: GPL-3.0-or-later
//! The single owner of panel open / collapsed / placement state for the workspace.
//!
//! A panel that [requires a schematic](super::PanelSpec::requires_schematic) is
//! hidden, not closed, while a symbol is active, so most queries take
//! `has_schematic`.

use egui::{Pos2, Vec2};

use super::host::{PanelEvent, PanelOutput};
use super::spec::spec;

/// Panels drawn by the panel host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelId {
    ScriptConsole,
    Netlist,
    Waveforms,
    Erc,
    FindReplace,
    SimSetup,
    Assistant,
}

impl PanelId {
    /// Every panel, in tab order.
    pub const ALL: [Self; 7] = [
        Self::ScriptConsole,
        Self::Netlist,
        Self::Waveforms,
        Self::Erc,
        Self::FindReplace,
        Self::SimSetup,
        Self::Assistant,
    ];
}

/// Where a panel is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelPlacement {
    Floating,
    DockRight,
    DockBottom,
    /// A view of its own, reached from the top bar.
    FullTab,
}

impl PanelPlacement {
    pub const ALL: [Self; 4] = [
        Self::DockRight,
        Self::DockBottom,
        Self::Floating,
        Self::FullTab,
    ];

    /// Stable name, used in control ids and by the web bridge.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::DockRight => "right",
            Self::DockBottom => "bottom",
            Self::Floating => "float",
            Self::FullTab => "tab",
        }
    }
}

/// A side of the workspace that panels dock to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockSide {
    Right,
    Bottom,
}

impl DockSide {
    #[must_use]
    pub const fn placement(self) -> PanelPlacement {
        match self {
            Self::Right => PanelPlacement::DockRight,
            Self::Bottom => PanelPlacement::DockBottom,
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
    /// The last placement that was not [`PanelPlacement::FullTab`].
    pub last_windowed: PanelPlacement,
    /// Top-left of the floating window once the user has moved it.
    pub floating_pos: Option<Pos2>,
    /// Outer size of the floating window once the user has resized it.
    pub floating_size: Option<Vec2>,
    /// Top-left of the collapsed title card once the user has moved it.
    pub collapsed_pos: Option<Pos2>,
}

impl PanelState {
    const fn new(placement: PanelPlacement) -> Self {
        Self {
            open: false,
            collapsed: false,
            placement,
            last_windowed: placement,
            floating_pos: None,
            floating_size: None,
            collapsed_pos: None,
        }
    }
}

/// State of every panel, shared by all open documents.
#[derive(Debug, Clone)]
pub struct PanelLayout {
    pub script_console: PanelState,
    pub netlist: PanelState,
    pub waveforms: PanelState,
    pub erc: PanelState,
    pub find: PanelState,
    pub sim_setup: PanelState,
    pub assistant: PanelState,
    /// Panels from least to most recently opened or touched.
    recent: Vec<PanelId>,
    /// Set when `recent` changed and the windows need restacking.
    restack: bool,
    active_right: Option<PanelId>,
    active_bottom: Option<PanelId>,
    active_tab: Option<PanelId>,
}

impl Default for PanelLayout {
    fn default() -> Self {
        let state = |id| PanelState::new(spec(id).default_placement);
        Self {
            script_console: state(PanelId::ScriptConsole),
            netlist: state(PanelId::Netlist),
            waveforms: state(PanelId::Waveforms),
            erc: state(PanelId::Erc),
            find: state(PanelId::FindReplace),
            sim_setup: state(PanelId::SimSetup),
            assistant: state(PanelId::Assistant),
            recent: PanelId::ALL.to_vec(),
            restack: false,
            active_right: None,
            active_bottom: None,
            active_tab: None,
        }
    }
}

impl PanelLayout {
    #[must_use]
    pub const fn get(&self, id: PanelId) -> &PanelState {
        match id {
            PanelId::ScriptConsole => &self.script_console,
            PanelId::Netlist => &self.netlist,
            PanelId::Waveforms => &self.waveforms,
            PanelId::Erc => &self.erc,
            PanelId::FindReplace => &self.find,
            PanelId::SimSetup => &self.sim_setup,
            PanelId::Assistant => &self.assistant,
        }
    }

    pub const fn get_mut(&mut self, id: PanelId) -> &mut PanelState {
        match id {
            PanelId::ScriptConsole => &mut self.script_console,
            PanelId::Netlist => &mut self.netlist,
            PanelId::Waveforms => &mut self.waveforms,
            PanelId::Erc => &mut self.erc,
            PanelId::FindReplace => &mut self.find,
            PanelId::SimSetup => &mut self.sim_setup,
            PanelId::Assistant => &mut self.assistant,
        }
    }

    fn available(&self, id: PanelId, has_schematic: bool) -> bool {
        self.get(id).open && (has_schematic || !spec(id).requires_schematic)
    }

    /// Open panels docked on `side`, in tab order.
    pub fn docked(&self, side: DockSide, has_schematic: bool) -> impl Iterator<Item = PanelId> {
        PanelId::ALL.into_iter().filter(move |&id| {
            self.available(id, has_schematic) && self.get(id).placement == side.placement()
        })
    }

    /// The panel whose content `side` shows.
    #[must_use]
    pub fn active(&self, side: DockSide, has_schematic: bool) -> Option<PanelId> {
        let chosen = match side {
            DockSide::Right => self.active_right,
            DockSide::Bottom => self.active_bottom,
        };
        chosen
            .filter(|&id| self.docked(side, has_schematic).any(|other| other == id))
            .or_else(|| self.docked(side, has_schematic).next())
    }

    /// Open panels that have a tab of their own in the top bar.
    pub fn full_tabs(&self, has_schematic: bool) -> impl Iterator<Item = PanelId> {
        PanelId::ALL.into_iter().filter(move |&id| {
            self.available(id, has_schematic) && self.get(id).placement == PanelPlacement::FullTab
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
        if !self.available(id, has_schematic) {
            return false;
        }
        let tab = self.active_tab(has_schematic);
        match self.get(id).placement {
            PanelPlacement::Floating => tab.is_none() || spec(id).floats_over_tabs,
            PanelPlacement::DockRight => {
                tab.is_none() && self.active(DockSide::Right, has_schematic) == Some(id)
            }
            PanelPlacement::DockBottom => {
                tab.is_none() && self.active(DockSide::Bottom, has_schematic) == Some(id)
            }
            PanelPlacement::FullTab => tab == Some(id),
        }
    }

    /// On screen with its body.
    #[must_use]
    pub fn is_expanded(&self, id: PanelId, has_schematic: bool) -> bool {
        self.is_shown(id, has_schematic) && !self.get(id).collapsed
    }

    /// Make `id` the most recently used panel, in front of the others.
    pub fn touch(&mut self, id: PanelId) {
        if self.recent.last() != Some(&id) {
            self.recent.retain(|&other| other != id);
            self.recent.push(id);
            self.restack = true;
        }
    }

    /// Panels from the back to the front.
    pub fn stacking(&self) -> impl DoubleEndedIterator<Item = PanelId> + '_ {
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

    /// The expanded floating panel used most recently: the one Esc closes.
    #[must_use]
    pub fn front_floating(&self, has_schematic: bool) -> Option<PanelId> {
        self.stacking().rev().find(|&id| {
            self.get(id).placement == PanelPlacement::Floating
                && self.is_expanded(id, has_schematic)
        })
    }

    /// Open, expand and bring a panel to the front.
    pub fn open(&mut self, id: PanelId) {
        self.touch(id);
        // A window that was closed comes back in front even if it was last used.
        self.restack = true;
        let state = self.get_mut(id);
        state.open = true;
        state.collapsed = false;
        match state.placement {
            PanelPlacement::Floating => {
                if !spec(id).floats_over_tabs {
                    self.active_tab = None;
                }
            }
            PanelPlacement::DockRight => {
                self.active_right = Some(id);
                self.active_tab = None;
            }
            PanelPlacement::DockBottom => {
                self.active_bottom = Some(id);
                self.active_tab = None;
            }
            PanelPlacement::FullTab => self.active_tab = Some(id),
        }
    }

    /// Open a panel at its windowed placement, in front on its side, without
    /// leaving the full tab that is being viewed.
    pub fn open_in_background(&mut self, id: PanelId) {
        if self.get(id).placement == PanelPlacement::FullTab {
            self.hand_over(id);
            let state = self.get_mut(id);
            state.placement = state.last_windowed;
        }
        let state = self.get_mut(id);
        state.open = true;
        state.collapsed = false;
        match state.placement {
            PanelPlacement::DockRight => self.active_right = Some(id),
            PanelPlacement::DockBottom => self.active_bottom = Some(id),
            PanelPlacement::Floating | PanelPlacement::FullTab => {}
        }
    }

    pub fn close(&mut self, id: PanelId) {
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
        let (right, bottom) = (next(DockSide::Right), next(DockSide::Bottom));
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
    }

    /// Move a panel. Placements the panel does not allow are ignored.
    pub fn set_placement(&mut self, id: PanelId, placement: PanelPlacement) {
        if !spec(id).allowed.contains(&placement) || self.get(id).placement == placement {
            return;
        }
        self.hand_over(id);
        let state = self.get_mut(id);
        state.placement = placement;
        state.collapsed = false;
        if placement != PanelPlacement::FullTab {
            state.last_windowed = placement;
        }
        if state.open {
            self.open(id);
        }
    }

    pub fn set_collapsed(&mut self, id: PanelId, collapsed: bool) {
        let state = self.get_mut(id);
        state.collapsed = collapsed && state.placement == PanelPlacement::Floating;
    }

    /// Carry out what the user asked for in a panel's header or tab.
    pub fn apply_event(&mut self, id: PanelId, event: PanelEvent) {
        match event {
            PanelEvent::Close => self.close(id),
            PanelEvent::Collapse => self.set_collapsed(id, true),
            PanelEvent::Expand => self.set_collapsed(id, false),
            PanelEvent::Place(placement) => self.set_placement(id, placement),
            PanelEvent::Activate => self.open(id),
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
        if output.pressed {
            self.touch(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use PanelId::{Netlist, ScriptConsole, Waveforms};
    use PanelPlacement::{DockBottom, DockRight, Floating, FullTab};

    #[derive(Debug, Clone, Copy)]
    enum Op {
        Open(PanelId),
        Close(PanelId),
        Move(PanelId, PanelPlacement),
        Documents,
    }

    fn check(layout: &PanelLayout, step: &str) {
        for (side, stored) in [
            (DockSide::Right, layout.active_right),
            (DockSide::Bottom, layout.active_bottom),
        ] {
            if let Some(id) = stored {
                let state = layout.get(id);
                assert!(
                    state.open && state.placement == side.placement(),
                    "{step}: {id:?} active on {side:?}"
                );
            }
            assert_eq!(
                stored.is_some(),
                layout.docked(side, true).next().is_some(),
                "{step}: {side:?}"
            );
        }
        if let Some(id) = layout.active_tab {
            let state = layout.get(id);
            assert!(state.open && state.placement == FullTab, "{step}: {id:?}");
        }
        for id in PanelId::ALL {
            assert_ne!(layout.get(id).last_windowed, FullTab, "{step}: {id:?}");
        }
    }

    #[test]
    fn invariants_hold_over_open_close_move_and_activate_sequences() {
        use Op::{Close, Documents, Move, Open};
        let sequences: [&[Op]; 5] = [
            &[Open(Waveforms), Open(Netlist), Close(Waveforms)],
            &[
                Move(ScriptConsole, DockRight),
                Move(Netlist, DockRight),
                Open(ScriptConsole),
                Open(Netlist),
                Open(Waveforms),
                Open(Netlist),
                Close(Netlist),
                Close(ScriptConsole),
                Close(Waveforms),
            ],
            &[
                Open(Waveforms),
                Open(Netlist),
                Move(Netlist, DockBottom),
                Move(Waveforms, DockBottom),
                Move(Netlist, FullTab),
                Move(Waveforms, FullTab),
                Documents,
                Open(Netlist),
                Close(Netlist),
                Move(Waveforms, Floating),
            ],
            &[
                Move(Netlist, FullTab),
                Open(Netlist),
                Move(Netlist, DockRight),
            ],
            &[
                Close(ScriptConsole),
                Documents,
                Move(ScriptConsole, DockBottom),
            ],
        ];
        for (n, sequence) in sequences.iter().enumerate() {
            let mut layout = PanelLayout::default();
            for (i, op) in sequence.iter().enumerate() {
                match *op {
                    Open(id) => layout.open(id),
                    Close(id) => layout.close(id),
                    Move(id, placement) => layout.set_placement(id, placement),
                    Documents => layout.show_documents(),
                }
                check(&layout, &format!("sequence {n} step {i} {op:?}"));
            }
        }
    }

    #[test]
    fn closing_the_active_dock_panel_activates_its_neighbour() {
        let mut layout = PanelLayout::default();
        layout.set_placement(ScriptConsole, DockRight);
        layout.open(ScriptConsole);
        layout.open(Waveforms);
        assert_eq!(layout.active(DockSide::Right, true), Some(Waveforms));
        assert!(!layout.is_shown(ScriptConsole, true));
        layout.close(Waveforms);
        assert_eq!(layout.active(DockSide::Right, true), Some(ScriptConsole));
        layout.close(ScriptConsole);
        assert_eq!(layout.active(DockSide::Right, true), None);
    }

    #[test]
    fn the_front_floating_panel_is_the_one_used_last() {
        let mut layout = PanelLayout::default();
        layout.open(ScriptConsole);
        layout.open(Netlist);
        assert_eq!(layout.front_floating(true), Some(Netlist));
        layout.touch(ScriptConsole);
        assert_eq!(layout.front_floating(true), Some(ScriptConsole));
        layout.set_collapsed(ScriptConsole, true);
        assert_eq!(layout.front_floating(true), Some(Netlist));
        assert_eq!(layout.front_floating(false), None);
    }

    #[test]
    fn opening_in_the_background_keeps_the_current_tab() {
        let mut layout = PanelLayout::default();
        layout.set_placement(Netlist, FullTab);
        layout.open(Netlist);
        layout.set_placement(Waveforms, FullTab);
        layout.open_in_background(Waveforms);
        assert_eq!(layout.active_tab(true), Some(Netlist));
        assert_eq!(layout.waveforms.placement, DockRight);
        assert_eq!(layout.active(DockSide::Right, true), Some(Waveforms));
        check(&layout, "background");
    }

    #[test]
    fn hidden_netlist_gives_up_its_dock_without_closing() {
        let mut layout = PanelLayout::default();
        layout.set_placement(Netlist, DockBottom);
        layout.open(Netlist);
        assert_eq!(layout.active(DockSide::Bottom, false), None);
        assert!(layout.netlist.open);
        assert_eq!(layout.active(DockSide::Bottom, true), Some(Netlist));
    }
}
