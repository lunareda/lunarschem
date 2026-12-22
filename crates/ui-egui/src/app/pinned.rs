// SPDX-License-Identifier: GPL-3.0-or-later
//! Panels that each stay with one document (ADR 0012): pinned copies, and the
//! windows and tabs of [`document_panels`](super::document_panels).
//!
//! Such a panel is drawn by lending it the live fields of [`FerroSchemUi`]:
//! its document is swapped in like a tab switch with none of the side effects,
//! and a copy's own view state is swapped over the document's. Panel bodies
//! need no second code path. [`Loan`] records what to put back.

use std::mem;

use egui::{Id, Pos2, Vec2};

use crate::app::FerroSchemUi;
use crate::app::file_tabs::FileTabKind;
use crate::app::types::{NetlistPreviewState, WaveformViewMode};
use crate::components::panel::{
    FloatingId, InstanceTitle, PanelId, PanelInstance, PanelPlacement, PanelState, WindowGeometry,
    spec,
};
use crate::waveform::state::WaveformUiState;

/// Most pinned copies open at once.
pub const MAX_PINNED_PANELS: usize = 16;

/// The view state a pinned panel has to itself.
pub(crate) enum PinnedView {
    Waveforms(Box<WaveformUiState>),
    Netlist {
        /// `None` for a document's own panel, which shows its preview.
        preview: Option<NetlistPreviewState>,
        /// `Session::revision` the text was generated at; `None` when due.
        revision: Option<u64>,
    },
    /// The document's own state: ERC, Sim Setup, and a document's own panel.
    Shared,
}

/// A panel that belongs to one document: a pinned copy, or the document's own
/// window or tab.
pub struct PinnedPanel {
    key: u64,
    kind: PanelId,
    tab_id: u64,
    pub(crate) state: PanelState,
    pub(crate) view: PinnedView,
    /// `Session::document_generation` the view state was made for.
    generation: u64,
    /// Place in the cascade of default positions.
    pub(crate) slot: usize,
    copy: bool,
}

impl PinnedPanel {
    /// Never reused while the application runs.
    #[must_use]
    pub const fn key(&self) -> u64 {
        self.key
    }

    /// A copy with a view of its own, rather than the document's own window or
    /// tab.
    #[must_use]
    pub const fn is_copy(&self) -> bool {
        self.copy
    }

    /// Where the panel is.
    #[must_use]
    pub const fn placement(&self) -> PanelPlacement {
        self.state.placement
    }

    #[must_use]
    pub const fn kind(&self) -> PanelId {
        self.kind
    }

    /// The tab whose document the panel shows.
    #[must_use]
    pub const fn tab_id(&self) -> u64 {
        self.tab_id
    }

    /// The viewer's own view state, for a pinned Waveforms copy.
    #[must_use]
    pub fn waveforms(&self) -> Option<&WaveformUiState> {
        match &self.view {
            PinnedView::Waveforms(ui) => Some(ui),
            _ => None,
        }
    }

    #[must_use]
    pub const fn collapsed(&self) -> bool {
        self.state.collapsed
    }

    /// The panel's window ids, without its title.
    pub(crate) fn instance(&self) -> PanelInstance {
        PanelInstance {
            window_id: Id::new(("pinned_panel", self.key)),
            collapsed_window_id: Id::new(("pinned_panel_collapsed", self.key)),
            title: None,
        }
    }
}

/// How far the copy in `slot` is offset from where the first would be.
pub(crate) fn cascade_step(slot: usize) -> Vec2 {
    // Slots are bounded by the panel limit.
    let step = |n: usize| f32::from(u8::try_from(n).unwrap_or(0));
    Vec2::new(
        step(slot % 8 + 1) * 32.0 + step(slot / 8) * 16.0,
        step(slot % 8 + 1) * 28.0,
    )
}

/// What a pinned panel being drawn has borrowed.
pub(crate) struct Loan {
    /// The tab that was active before.
    home: u64,
    /// The document's own view state, held while the panel's is in its place.
    view: Option<(u64, PinnedView)>,
}

impl Loan {
    /// Something other than a document is in the live fields; `home` is the active one.
    pub(crate) const fn of_document(home: u64) -> Self {
        Self { home, view: None }
    }
}

impl FerroSchemUi {
    /// Pinned copies and documents' own windows and tabs, oldest first.
    #[must_use]
    pub fn pinned_panels(&self) -> &[PinnedPanel] {
        &self.pinned
    }

    fn pinned_panel(&self, key: u64) -> Option<&PinnedPanel> {
        self.pinned.iter().find(|panel| panel.key == key)
    }

    fn pinned_panel_mut(&mut self, key: u64) -> Option<&mut PinnedPanel> {
        self.pinned.iter_mut().find(|panel| panel.key == key)
    }

    /// Pin a copy of `kind` for the active document. Returns its key.
    ///
    /// A refusal is also shown to the user.
    pub fn pin_panel(&mut self, kind: PanelId) -> Result<u64, String> {
        self.try_pin_panel(kind).inspect_err(|message| {
            self.report_error(message.clone());
        })
    }

    fn try_pin_panel(&mut self, kind: PanelId) -> Result<u64, String> {
        let spec = spec(kind);
        if !spec.pinnable {
            return Err(format!("{} cannot be pinned.", spec.short_title));
        }
        if spec.requires_schematic && !self.has_schematic() {
            return Err(format!("{} needs a schematic.", spec.short_title));
        }
        let copies = || self.pinned.iter().filter(|p| p.copy);
        if copies().count() >= MAX_PINNED_PANELS {
            return Err(format!(
                "No more than {MAX_PINNED_PANELS} panels can be pinned. Close one first."
            ));
        }
        let slot = (0..MAX_PINNED_PANELS)
            .find(|slot| copies().all(|panel| panel.slot != *slot))
            .unwrap_or(0);
        self.sync_document_generation();
        let view = match kind {
            PanelId::Waveforms => {
                let mut ui = self.waveform_ui.clone();
                ui.axis_dialog = None;
                ui.dragging_cursor = None;
                ui.box_zoom_start = None;
                ui.unread_probes = 0;
                ui.apply_sidebar_default(WaveformViewMode::Floating);
                PinnedView::Waveforms(Box::new(ui))
            }
            PanelId::Netlist => PinnedView::Netlist {
                preview: Some(self.netlist_preview.clone()),
                revision: None,
            },
            _ => PinnedView::Shared,
        };
        // A copy of a panel in an OS window gets one too.
        let in_window = self.document_placement(kind).map_or_else(
            || self.panels.in_window(kind),
            |placement| placement == PanelPlacement::Window,
        );
        let placement = if in_window {
            PanelPlacement::Window
        } else {
            PanelPlacement::Floating
        };
        let state = PanelState {
            open: true,
            collapsed: false,
            placement,
            resting: placement,
            window: WindowGeometry::default(),
            floating_pos: self.beside_source(kind, slot),
            // Small enough that several can be told apart.
            floating_size: Some(spec.default_size.min(egui::vec2(560.0, 580.0))),
            collapsed_pos: None,
            edge: None,
        };
        Ok(self.push_panel(kind, state, view, slot, true))
    }

    /// Add a panel for the active document and return its key.
    pub(crate) fn push_panel(
        &mut self,
        kind: PanelId,
        state: PanelState,
        view: PinnedView,
        slot: usize,
        copy: bool,
    ) -> u64 {
        let key = self.next_pinned_key;
        self.next_pinned_key = key.saturating_add(1);
        self.pinned.push(PinnedPanel {
            key,
            kind,
            tab_id: self.active_tab_id,
            state,
            view,
            generation: self.session.document_generation(),
            slot,
            copy,
        });
        self.panels.raise(FloatingId::Pinned(key));
        key
    }

    /// A little down and right of the floating panel being copied, further for
    /// each copy so that they do not hide each other. `None` if it does not
    /// float.
    fn beside_source(&self, kind: PanelId, slot: usize) -> Option<Pos2> {
        let floating = self.document_placement(kind).is_none()
            && self.panels.placement(kind) == PanelPlacement::Floating
            && self.panels.is_shown(kind, self.has_schematic());
        let source = self.last_layout.panel_rects.get(spec(kind).id_prefix)?;
        floating.then(|| source.min + cascade_step(slot))
    }

    /// Close a pinned panel, or a document's window or tab. Returns whether it
    /// existed.
    pub fn close_pinned(&mut self, key: u64) -> bool {
        // Closing a document's own window or tab closes the panel for that
        // document: the shared one must not take its place.
        if let Some(panel) = self.pinned_panel(key).filter(|panel| !panel.copy) {
            let (kind, tab_id) = (panel.kind, panel.tab_id);
            if self.panels.get(kind).open {
                self.panels.cover.dismiss(tab_id, kind);
            }
        }
        self.remove_pinned(key)
    }

    /// Take a panel away without counting it as closed by the user, as when it
    /// moves elsewhere.
    pub(crate) fn remove_pinned(&mut self, key: u64) -> bool {
        let Some(panel) = self.pinned_panel(key) else {
            return false;
        };
        let (kind, tab_id, copy) = (panel.kind, panel.tab_id, panel.copy);
        let in_tab = panel.state.placement == PanelPlacement::FullTab;
        if !copy
            && kind == PanelId::Waveforms
            && let Some(ui) = self.viewer_mut(FloatingId::Pinned(key))
        {
            ui.axis_dialog = None;
        }
        if in_tab && tab_id == self.active_tab_id && self.active_panel_tab() == Some(kind) {
            self.panels.show_documents();
        }
        self.pinned.retain(|panel| panel.key != key);
        self.panels.forget_pinned(key);
        self.sync_window_cover();
        true
    }

    /// Collapse a pinned panel to its title card or expand it. Returns whether
    /// it exists.
    pub fn set_pinned_collapsed(&mut self, key: u64, collapsed: bool) -> bool {
        let Some(panel) = self.pinned_panel_mut(key) else {
            return false;
        };
        if panel.copy && panel.state.collapsed != collapsed {
            panel.state.collapsed = collapsed;
            self.panels.raise(FloatingId::Pinned(key));
        }
        true
    }

    /// Whether a pinned panel is drawn in an OS window of its own.
    pub(crate) fn pinned_in_window(&self, key: u64) -> bool {
        self.panels.os_windows()
            && self
                .pinned_panel(key)
                .is_some_and(|p| p.state.placement == PanelPlacement::Window)
    }

    /// Move a pinned copy between floating and an OS window of its own; it can
    /// be nowhere else. A document's own window moves to any placement.
    /// Returns whether it moved.
    pub fn set_pinned_placement(&mut self, key: u64, placement: PanelPlacement) -> bool {
        let Some(panel) = self.pinned_panel_mut(key) else {
            return false;
        };
        if !panel.copy {
            if panel.state.placement == placement {
                return false;
            }
            self.leave_document_window(key, placement);
            return true;
        }
        if !matches!(placement, PanelPlacement::Floating | PanelPlacement::Window) {
            return false;
        }
        if placement == PanelPlacement::Window && panel.state.placement != placement {
            panel.state.window.pos = None;
        }
        panel.state.placement = placement;
        panel.state.collapsed = false;
        self.panels.raise(FloatingId::Pinned(key));
        true
    }

    /// Close the pinned panels of a document that is being closed.
    pub(crate) fn close_pinned_of(&mut self, tab_id: u64) {
        let keys: Vec<u64> = self
            .pinned
            .iter()
            .filter(|panel| panel.tab_id == tab_id)
            .map(|panel| panel.key)
            .collect();
        for key in keys {
            self.remove_pinned(key);
        }
        self.document_geometry.retain(|&(tab, _), _| tab != tab_id);
        self.panels.cover.forget(tab_id);
    }

    pub(crate) fn close_all_pinned(&mut self) {
        while let Some(panel) = self.pinned.first() {
            self.remove_pinned(panel.key);
        }
        self.document_geometry.clear();
        self.panels.cover = Default::default();
        self.sync_window_cover();
    }

    /// Keep the pinned panels of a tab that another takes the place of.
    pub(crate) fn move_pinned(&mut self, from: u64, to: u64) {
        for panel in self.pinned.iter_mut().filter(|panel| panel.tab_id == from) {
            panel.tab_id = to;
            // The new document's generation may happen to equal the old one.
            panel.generation = u64::MAX;
        }
        for kind in PanelId::ALL {
            if let Some(geometry) = self.document_geometry.remove(&(from, kind)) {
                self.document_geometry.insert((to, kind), geometry);
            }
        }
        self.panels.cover.move_document(from, to);
        self.sync_window_cover();
    }

    /// Have pinned netlists regenerate, after a change that the main preview
    /// also follows.
    pub(crate) fn invalidate_pinned_netlists(&mut self) {
        // A symbol edit reaches every schematic that uses it.
        let all = !self.has_schematic();
        let tab_id = self.active_tab_id;
        for panel in &mut self.pinned {
            if (all || panel.tab_id == tab_id)
                && let PinnedView::Netlist { revision, .. } = &mut panel.view
            {
                *revision = None;
            }
        }
    }

    /// Title and hover text of the document in `tab_id`.
    pub(crate) fn pinned_title(&self, kind: PanelId, tab_id: u64, copy: bool) -> InstanceTitle {
        let tab = self.tab_summaries().into_iter().find(|t| t.id == tab_id);
        let (document, path) =
            tab.map_or_else(|| (String::new(), None), |tab| (tab.title, tab.source_path));
        let ending = if copy { " (copy)" } else { "" };
        // The waveform viewer goes by its product name; other panels by their short name.
        let name = match kind {
            PanelId::Waveforms => spec(kind).header_title,
            _ => spec(kind).short_title,
        };
        let text = format!("{name} - {document}{ending}");
        let tooltip = path.map_or_else(|| text.clone(), |path| format!("{text}\n{path}"));
        InstanceTitle {
            text,
            tooltip,
            copy,
        }
    }

    /// The title of the active document.
    pub(crate) fn active_document_title(&self) -> String {
        self.document_title(self.active_tab_id)
    }

    /// The title of the document in `tab_id`, empty if there is no such tab.
    #[must_use]
    pub fn document_title(&self, tab_id: u64) -> String {
        self.tab_summaries()
            .into_iter()
            .find(|tab| tab.id == tab_id)
            .map_or_else(String::new, |tab| tab.title)
    }

    /// Floating in the main window with its body. An OS window has its own
    /// keys, so it is left out.
    pub(crate) fn is_pinned_expanded(&self, key: u64) -> bool {
        self.is_pinned_floating(key) && self.pinned_panel(key).is_some_and(|p| !p.collapsed())
    }

    /// Whether a pinned panel is drawn over the workspace of the main window.
    pub(crate) fn is_pinned_floating(&self, key: u64) -> bool {
        !self.pinned_in_window(key)
            && self
                .pinned_panel(key)
                .is_some_and(|p| p.state.placement != PanelPlacement::FullTab)
    }

    /// The viewer being drawn: a pinned panel, or the main one.
    pub(crate) fn drawn_viewer(&self) -> FloatingId {
        self.loan
            .as_ref()
            .and_then(|loan| loan.view.as_ref())
            .map_or(FloatingId::Main(PanelId::Waveforms), |(key, _)| {
                FloatingId::Pinned(*key)
            })
    }

    /// The axis dialog that Enter and Esc act on in the main window: that of
    /// the viewer nearest the front.
    pub(crate) fn front_axis_dialog(&self) -> Option<FloatingId> {
        if let Some(FileTabKind::Waveforms(wave)) = self.active_file_tab().map(|tab| &tab.kind)
            && wave.waveform_ui.axis_dialog.is_some()
        {
            return Some(FloatingId::Main(PanelId::Waveforms));
        }
        self.panels.stacking().rev().find(|&id| match id {
            FloatingId::Main(id) => {
                id == PanelId::Waveforms
                    && self.waveform_ui.axis_dialog.is_some()
                    && self.panels.is_expanded(id, self.has_schematic())
            }
            FloatingId::Pinned(key) => {
                self.is_pinned_expanded(key)
                    && matches!(
                        self.pinned_panel(key).map(|p| &p.view),
                        Some(PinnedView::Waveforms(ui)) if ui.axis_dialog.is_some()
                    )
            }
        })
    }

    /// The floating window of the viewer `owner`, if it has one.
    pub(crate) fn viewer_window(&self, owner: FloatingId) -> Option<Id> {
        match owner {
            FloatingId::Main(id) => (self.panels.placement(id) == PanelPlacement::Floating
                && self.document_placement(id).is_none())
            .then(|| PanelInstance::main(spec(id)).window_id),
            FloatingId::Pinned(key) => self
                .pinned_panel(key)
                .filter(|_| self.is_pinned_floating(key))
                .map(|p| p.instance().window_id),
        }
    }

    pub(crate) fn close_front_axis_dialog(&mut self) {
        if let Some(owner) = self.front_axis_dialog()
            && let Some(ui) = self.viewer_mut(owner)
        {
            ui.axis_dialog = None;
        }
    }

    /// The view state of one viewer, if `owner` is one. Not for use while a
    /// pinned panel is being drawn.
    pub(crate) fn viewer_mut(&mut self, owner: FloatingId) -> Option<&mut WaveformUiState> {
        match owner {
            // A waveform file in front is drawn as the main viewer.
            FloatingId::Main(PanelId::Waveforms) if self.front_wave_mut().is_some() => {
                self.front_wave_mut().map(|wave| &mut wave.waveform_ui)
            }
            FloatingId::Main(PanelId::Waveforms) => Some(&mut self.waveform_ui),
            FloatingId::Main(_) => None,
            FloatingId::Pinned(key) => {
                let panel = self.pinned_panel(key)?;
                if !panel.copy {
                    if panel.kind != PanelId::Waveforms {
                        return None;
                    }
                    let tab_id = panel.tab_id;
                    return self.sim_tab(tab_id).map(|tab| tab.waveform_ui);
                }
                match &mut self.pinned_panel_mut(key)?.view {
                    PinnedView::Waveforms(ui) => Some(ui),
                    _ => None,
                }
            }
        }
    }

    /// Whether the live fields hold a document other than the active one.
    pub(crate) fn drawing_other_document(&self) -> bool {
        self.loan
            .as_ref()
            .is_some_and(|loan| loan.home != self.active_tab_id)
    }

    /// Run `draw` with the document and view state of pinned panel `key` in the
    /// live fields. `None` if the panel or its document is gone.
    ///
    /// `draw` may call [`Self::adopt_drawn_document`], which ends the loan.
    pub(crate) fn with_pinned<R>(
        &mut self,
        key: u64,
        draw: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        self.with_document_of(key, |ui| {
            ui.lend_view(key);
            draw(ui)
        })
    }

    /// Run `act` with the document of a pinned panel swapped in, but not the
    /// panel's own view: what follows a change then stays the document's.
    pub(crate) fn with_document_of<R>(
        &mut self,
        key: u64,
        act: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        let tab_id = self.pinned_panel(key)?.tab_id;
        self.with_tab(tab_id, act)
    }

    /// Run `act` with the document of `tab_id` swapped in like a tab switch
    /// with none of its side effects.
    pub(crate) fn with_tab<R>(
        &mut self,
        tab_id: u64,
        act: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        let home = self.active_tab_id;
        if tab_id != home {
            let index = self.find_tab_index_by_id(tab_id)?;
            if !self.swap_tabs(index) {
                return None;
            }
        }
        self.loan = Some(Loan { home, view: None });
        self.sync_document_generation();
        let out = act(self);
        self.end_loan();
        Some(out)
    }

    /// Put the pinned panel's view state in place of the document's.
    fn lend_view(&mut self, key: u64) {
        let generation = self.session.document_generation();
        let revision_now = self.session.revision();
        let Some(index) = self.pinned.iter().position(|panel| panel.key == key) else {
            return;
        };
        let Some(panel) = self.pinned.get_mut(index) else {
            return;
        };
        let replaced = panel.generation != generation;
        panel.generation = generation;
        let mut view = mem::replace(&mut panel.view, PinnedView::Shared);
        let mut stale_netlist = false;
        match &mut view {
            PinnedView::Waveforms(ui) => {
                if replaced {
                    **ui = WaveformUiState::default();
                    ui.apply_sidebar_default(WaveformViewMode::Floating);
                }
                mem::swap(&mut **ui, &mut self.waveform_ui);
            }
            PinnedView::Netlist { preview, revision } => {
                stale_netlist = replaced || *revision != Some(revision_now);
                if let Some(preview) = preview {
                    mem::swap(preview, &mut self.netlist_preview);
                }
            }
            PinnedView::Shared => {}
        }
        if let Some(loan) = &mut self.loan {
            loan.view = Some((key, view));
        }
        if stale_netlist {
            self.refresh_netlist_preview();
        }
    }

    /// Give back what the pinned panel borrowed. Does nothing without a loan.
    fn end_loan(&mut self) {
        let Some(loan) = self.loan.take() else {
            return;
        };
        if let Some((key, mut view)) = loan.view {
            match &mut view {
                PinnedView::Waveforms(ui) => mem::swap(&mut **ui, &mut self.waveform_ui),
                PinnedView::Netlist { preview, revision } => {
                    if let Some(preview) = preview {
                        mem::swap(preview, &mut self.netlist_preview);
                    }
                    *revision = Some(self.session.revision());
                }
                PinnedView::Shared => {}
            }
            if let Some(panel) = self.pinned_panel_mut(key) {
                panel.view = view;
            }
        }
        if loan.home != self.active_tab_id
            && let Some(index) = self.find_tab_index_by_id(loan.home)
        {
            self.swap_tabs(index);
        }
    }

    /// Called by a panel body before acting on what is on screen: if it is
    /// drawn for a document that is not active, switch to that document.
    pub(crate) fn adopt_drawn_document(&mut self) {
        // A schematic window's document never moves to the main window.
        if !self.drawing_other_document() || self.canvas_window.is_some() {
            return;
        }
        let drawn = self.active_tab_id;
        self.end_loan();
        if let Some(index) = self.find_tab_index_by_id(drawn) {
            self.switch_tab(index);
        }
    }
}
