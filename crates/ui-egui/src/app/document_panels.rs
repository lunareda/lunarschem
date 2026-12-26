// SPDX-License-Identifier: GPL-3.0-or-later
//! The window or tab a document has for a panel (ADR 0012, point 7).
//!
//! Such a panel is a [`PinnedPanel`] that is not a copy: it has no view state
//! of its own and shows the document's traces, netlist and settings. A document
//! has at most one per kind, placed in [`PanelPlacement::Window`] or
//! [`PanelPlacement::FullTab`], and while it has one the shared docked or
//! floating panel of that kind is hidden for it.
//!
//! On a main panel of these kinds, `Window` and `FullTab` are only the
//! *preference*: asking for the panel opens the document's own instead.

use egui::Vec2;

use crate::app::LunarSchemUi;
use crate::app::pinned::{PinnedPanel, PinnedView};
use crate::app::types::AppView;
use crate::components::panel::{
    FloatingId, PanelId, PanelPlacement, PanelState, WindowGeometry, spec,
};

/// How far a new window is placed from the one it takes its place from.
const WINDOW_OFFSET: Vec2 = Vec2::new(40.0, 40.0);

/// Whether a panel of this kind shows one document, and so each document can
/// have its own. These are the kinds that can be pinned.
pub(crate) const fn document_bound(kind: PanelId) -> bool {
    spec(kind).pinnable
}

impl LunarSchemUi {
    /// The window or tab that the document in `tab_id` has for `kind`.
    pub(crate) fn document_panel_of(&self, tab_id: u64, kind: PanelId) -> Option<&PinnedPanel> {
        self.pinned
            .iter()
            .find(|panel| !panel.is_copy() && panel.kind() == kind && panel.tab_id() == tab_id)
    }

    /// Whether the active document shows `kind` in a window or a tab of its
    /// own, and which.
    #[must_use]
    pub fn document_placement(&self, kind: PanelId) -> Option<PanelPlacement> {
        self.document_panel_of(self.active_tab_id, kind)
            .map(|panel| panel.state.placement)
    }

    /// Key of the active document's window for `kind`, if it has one.
    #[must_use]
    pub fn document_window(&self, kind: PanelId) -> Option<u64> {
        self.document_panel_of(self.active_tab_id, kind)
            .filter(|panel| panel.state.placement == PanelPlacement::Window)
            .map(PinnedPanel::key)
    }

    /// Whether the user has `kind` open for the active document, wherever it is.
    #[must_use]
    pub fn panel_open_here(&self, kind: PanelId) -> bool {
        self.document_placement(kind).is_some()
            || (self.panels.get(kind).open && !self.panels.is_covered(kind))
    }

    /// Bring the active document's own `kind` to the front. Returns whether it
    /// has one.
    pub(crate) fn show_document_panel(&mut self, kind: PanelId) -> bool {
        match self.document_placement(kind) {
            Some(PanelPlacement::FullTab) => {
                self.change_panels(|panels| panels.select_tab(kind));
            }
            Some(_) => {
                if let Some(key) = self.document_window(kind) {
                    self.panels.request_focus(FloatingId::Pinned(key));
                }
            }
            None => return false,
        }
        true
    }

    /// Give the active document its own `kind` in `placement`, which is
    /// `Window` or `FullTab`, or bring the one it has to the front.
    pub(crate) fn open_document_panel(&mut self, kind: PanelId, placement: PanelPlacement) {
        if self.document_placement(kind) != Some(placement) {
            if spec(kind).requires_schematic && !self.has_schematic() {
                let name = match kind {
                    PanelId::Netlist => "netlist preview",
                    PanelId::Erc => "ERC diagnostics",
                    _ => "simulation setup",
                };
                self.report_error(format!("Open a schematic to use the {name}."));
                return;
            }
            // It is in one place only.
            if let Some(key) = self
                .document_panel_of(self.active_tab_id, kind)
                .map(PinnedPanel::key)
            {
                self.remove_pinned(key);
            }
            let mut state = PanelState::new(placement);
            state.open = true;
            if placement == PanelPlacement::Window {
                state.window = self.new_window_geometry(kind);
            }
            if kind == PanelId::Waveforms {
                // It was placed for where the viewer was.
                self.waveform_ui.axis_dialog = None;
            }
            let view = match kind {
                PanelId::Netlist => PinnedView::Netlist {
                    preview: None,
                    revision: None,
                },
                _ => PinnedView::Shared,
            };
            self.push_panel(kind, state, view, 0, false);
            self.sync_window_cover();
            if placement == PanelPlacement::FullTab {
                self.panels.select_tab(kind);
            }
            return;
        }
        self.show_document_panel(kind);
    }

    /// A document's own last geometry, else the last size of the kind beside
    /// the last place of the kind.
    fn new_window_geometry(&self, kind: PanelId) -> WindowGeometry {
        if let Some(saved) = self.document_geometry.get(&(self.active_tab_id, kind)) {
            return *saved;
        }
        let last = self.panels.get(kind).window;
        let taken = |pos: egui::Pos2| {
            self.pinned
                .iter()
                .filter(|panel| !panel.is_copy() && panel.kind() == kind)
                .filter_map(|panel| panel.state.window.pos)
                .any(|other| other.distance(pos) < WINDOW_OFFSET.x / 2.0)
        };
        let pos = last.pos.map(|pos| {
            let mut pos = pos + WINDOW_OFFSET;
            // One step for each window that could be in the way.
            for _ in 0..self.pinned.len() {
                if !taken(pos) {
                    break;
                }
                pos += WINDOW_OFFSET;
            }
            pos
        });
        WindowGeometry {
            pos,
            size: last.size,
        }
    }

    /// Turn a main panel that a change left open with the `Window` or `Tab`
    /// preference into the active document's own. `preferred_window` are the
    /// kinds that preferred a window before the change.
    pub(crate) fn move_to_document_panels(&mut self, preferred_window: &[PanelId]) {
        for kind in PanelId::ALL.into_iter().filter(|&id| document_bound(id)) {
            let state = *self.panels.get(kind);
            if state.placement == PanelPlacement::Window
                && !preferred_window.contains(&kind)
                && let Some(saved) = self.document_geometry.get_mut(&(self.active_tab_id, kind))
            {
                // Sending it to a window anew places it afresh.
                saved.pos = None;
            }
            // Without OS windows a window preference is drawn floating.
            let placement = self.panels.preferred_placement(kind);
            if state.open && matches!(placement, PanelPlacement::Window | PanelPlacement::FullTab) {
                self.panels.close(kind);
                self.open_document_panel(kind, placement);
            }
        }
    }

    /// Hide the shared panels whose content the active document shows in a
    /// window or a tab.
    pub(crate) fn sync_window_cover(&mut self) {
        let (mut covered, mut tabbed) = (Vec::new(), Vec::new());
        for kind in PanelId::ALL {
            if let Some(placement) = self.document_placement(kind) {
                covered.push(kind);
                if placement == PanelPlacement::FullTab {
                    tabbed.push(kind);
                }
            }
        }
        self.panels
            .cover
            .set_document(self.active_tab_id, covered, tabbed);
    }

    /// Put windows, tabs and main panels in step with the host, before drawing.
    pub(crate) fn settle_document_panels(&mut self) {
        if !self.panels.os_windows() {
            // The host turned out to have no windows: float what they showed.
            let windows: Vec<(u64, PanelId, u64)> = self
                .pinned
                .iter()
                .filter(|p| !p.is_copy() && p.state.placement == PanelPlacement::Window)
                .map(|panel| (panel.key(), panel.kind(), panel.tab_id()))
                .collect();
            for (key, kind, tab_id) in windows {
                self.remove_pinned(key);
                if tab_id == self.active_tab_id {
                    self.open_panel(kind);
                }
            }
        }
        let preferred = self.window_preferences();
        self.move_to_document_panels(&preferred);
        self.sync_window_cover();
        self.sync_side_docks();
    }

    /// The kinds that have the `Window` preference.
    pub(crate) fn window_preferences(&self) -> Vec<PanelId> {
        PanelId::ALL
            .into_iter()
            .filter(|&id| self.panels.get(id).placement == PanelPlacement::Window)
            .collect()
    }

    /// A dock, float or tab button in a document window: show that document
    /// with the panel there instead.
    pub(crate) fn leave_document_window(&mut self, key: u64, placement: PanelPlacement) {
        let Some((kind, tab_id)) = self
            .pinned
            .iter()
            .find(|panel| panel.key() == key && !panel.is_copy())
            .map(|panel| (panel.kind(), panel.tab_id()))
        else {
            return;
        };
        self.remove_pinned(key);
        if let Some(index) = self.find_tab_index_by_id(tab_id) {
            self.switch_tab(index);
        }
        self.view = AppView::Workspace;
        self.set_panel_placement(kind, placement);
        self.open_panel(kind);
    }

    /// Remember where a panel window was seen.
    pub(crate) fn observe_window(&mut self, key: u64, info: &egui::ViewportInfo) {
        let Some(panel) = self.pinned.iter_mut().find(|panel| panel.key() == key) else {
            return;
        };
        let geometry = panel.state.window.observed(info);
        if geometry == panel.state.window {
            return;
        }
        panel.state.window = geometry;
        if !panel.is_copy() {
            let (kind, tab_id) = (panel.kind(), panel.tab_id());
            self.document_geometry.insert((tab_id, kind), geometry);
            self.panels.get_mut(kind).window = geometry;
        }
    }

    /// Whether a window was minimized when last drawn, on platforms that say.
    pub(crate) fn window_minimized(&self, key: u64) -> bool {
        self.minimized_windows.contains(&FloatingId::Pinned(key))
    }

    /// A minimized waveform window is back: what was probed has been seen.
    pub(crate) fn mark_probes_seen(&mut self, key: u64) {
        let Some(tab_id) = self
            .pinned
            .iter()
            .find(|panel| panel.key() == key && !panel.is_copy())
            .filter(|panel| panel.kind() == PanelId::Waveforms)
            .map(PinnedPanel::tab_id)
        else {
            return;
        };
        if let Some(tab) = self.sim_tab(tab_id) {
            tab.waveform_ui.unread_probes = 0;
        }
    }
}
