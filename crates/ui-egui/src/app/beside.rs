// SPDX-License-Identifier: GPL-3.0-or-later
//! A source or waveform tab shown beside the tab or schematic in front (ADR 0042).
//!
//! One of the two is in use: the one that was clicked last. What the editor keeps for the text in
//! front (the selection, the names offered, the find row) belongs to that one, and is put away in
//! [`Beside`] while the other one is drawn.

use egui::Rect;

use crate::app::FerroSchemUi;
use crate::app::file_tabs::{FileTab, FileTabKind};
use crate::digital::state::PaneState;

/// The tab on the right side, and what is kept for the side not in use.
pub(crate) struct Beside {
    /// The file tab shown there.
    id: u64,
    /// It is in use, and not what is on the left.
    in_use: bool,
    /// The editor's state for the side that is not in use.
    put_away: PaneState,
    /// Where it was drawn last.
    pub(crate) rect: Rect,
}

impl FerroSchemUi {
    /// The file tab shown beside the one in front.
    #[must_use]
    pub fn beside(&self) -> Option<u64> {
        self.beside.as_ref().map(|beside| beside.id)
    }

    /// The file tab in use: the one in front, or the one beside it.
    pub(crate) fn file_in_use(&self) -> Option<u64> {
        match &self.beside {
            Some(beside) if beside.in_use => Some(beside.id),
            _ => self.panels.front_file(),
        }
    }

    pub(crate) fn can_be_beside(tab: &FileTab) -> bool {
        matches!(tab.kind, FileTabKind::Source(_) | FileTabKind::Waveforms(_))
    }

    /// Show the file tab `id` beside the others. When it was in front, the source opened before it
    /// comes there, or else the schematic.
    pub fn show_beside(&mut self, id: u64) {
        if self.panels.phone() || !self.file_tab(id).is_some_and(Self::can_be_beside) {
            return;
        }
        self.end_beside();
        if self.panels.front_file() == Some(id) {
            let others = self.file_tabs.iter().rev();
            let other = others
                .filter(|tab| tab.id != id && tab.source().is_some())
                .map(FileTab::id)
                .next();
            match other {
                Some(other) => self.show_file_tab(other),
                None => self.show_document_view(),
            }
        }
        self.beside = Some(Beside {
            id,
            in_use: false,
            put_away: PaneState::default(),
            rect: Rect::NOTHING,
        });
        self.use_beside(true);
    }

    /// [`Self::show_beside`], or the tab `id` alone in front.
    pub(crate) fn toggle_beside(&mut self, id: u64, on: bool) {
        if on {
            self.show_beside(id);
        } else {
            self.end_beside();
            self.show_file_tab(id);
        }
    }

    /// Back to one tab. Its file stays open.
    pub fn end_beside(&mut self) {
        self.use_beside(false);
        self.beside = None;
    }

    /// Work on the tab beside (`true`) or the one in front from now on.
    pub(crate) fn use_beside(&mut self, on: bool) {
        let Some(beside) = self.beside.as_mut().filter(|beside| beside.in_use != on) else {
            return;
        };
        beside.in_use = on;
        self.digital.swap_pane(&mut beside.put_away);
        // Another file can have come to the side meanwhile.
        if let Some(file) = self
            .file_in_use()
            .and_then(|id| self.file_tab(id)?.source())
            && let Some(index) = self.digital.files.iter().position(|f| f.id == file)
        {
            self.digital.active = index;
        }
    }

    /// A press on one of the two sides puts it in use, before anything is drawn.
    pub(crate) fn follow_press(&mut self, ctx: &egui::Context) {
        let Some(beside) = &self.beside else {
            return;
        };
        if self.panels.phone() {
            self.end_beside();
            return;
        }
        let pressed = ctx.input(|i| {
            let down = i.pointer.any_pressed();
            down.then(|| i.pointer.interact_pos()).flatten()
        });
        let main = egui::LayerId::background();
        let Some(at) = pressed.filter(|&at| ctx.layer_id_at(at).is_none_or(|l| l == main)) else {
            return;
        };
        let on_it = beside.rect.contains(at);
        let on_other = at.x < beside.rect.left() && beside.rect.y_range().contains(at.y);
        if on_it || on_other {
            self.use_beside(on_it);
        }
    }

    /// Run `draw` with the state of one side: that of the tab beside when `beside` is true.
    pub(crate) fn with_side<R>(&mut self, beside: bool, draw: impl FnOnce(&mut Self) -> R) -> R {
        let used = self.beside.as_ref().is_some_and(|beside| beside.in_use);
        let before = self.beside();
        self.use_beside(beside);
        let out = draw(self);
        // What was clicked can have closed it or put another there.
        if self.beside() == before {
            self.use_beside(used);
        }
        out
    }

    /// The tab beside, unless it was closed.
    pub(crate) fn drop_closed_beside(&mut self) {
        if self.beside().is_some_and(|id| self.file_tab(id).is_none()) {
            // Its state goes with it.
            let mut beside = self.beside.take();
            if let Some(beside) = beside.as_mut().filter(|beside| beside.in_use) {
                self.digital.swap_pane(&mut beside.put_away);
            }
        }
    }
}
