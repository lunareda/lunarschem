// SPDX-License-Identifier: GPL-3.0-or-later
//! What hides the shared panel of a kind from the active document.

use super::state::PanelId;

/// The shared docked or floating panel is one for all documents. One document
/// may not be shown it: because it has a window or tab of its own, or because
/// the user closed that and the shared one must not take its place.
#[derive(Debug, Clone, Default)]
pub(crate) struct Cover {
    /// Tab id of the active document.
    document: u64,
    /// Kinds the active document has a window or tab for.
    own: Vec<PanelId>,
    /// Those of `own` that are tabs.
    tabbed: Vec<PanelId>,
    /// Documents, by tab id, that a kind stays closed for.
    dismissed: Vec<(u64, PanelId)>,
}

impl Cover {
    pub(crate) fn set_document(&mut self, document: u64, own: Vec<PanelId>, tabbed: Vec<PanelId>) {
        self.document = document;
        self.own = own;
        self.tabbed = tabbed;
    }

    /// Whether the active document is not shown the shared panel.
    pub(crate) fn hides(&self, id: PanelId) -> bool {
        self.own.contains(&id) || self.dismissed.contains(&(self.document, id))
    }

    pub(crate) fn is_tabbed(&self, id: PanelId) -> bool {
        self.tabbed.contains(&id)
    }

    /// Keep the shared panel closed for the document in `document`.
    pub(crate) fn dismiss(&mut self, document: u64, id: PanelId) {
        if !self.dismissed.contains(&(document, id)) {
            self.dismissed.push((document, id));
        }
    }

    /// The active document asked for the panel again.
    pub(crate) fn restore(&mut self, id: PanelId) {
        let document = self.document;
        self.dismissed.retain(|&entry| entry != (document, id));
    }

    /// The document in `document` is gone.
    pub(crate) fn forget(&mut self, document: u64) {
        self.dismissed.retain(|&(tab, _)| tab != document);
    }

    /// Another tab takes the place of the one in `from`.
    pub(crate) fn move_document(&mut self, from: u64, to: u64) {
        for (tab, _) in &mut self.dismissed {
            if *tab == from {
                *tab = to;
            }
        }
    }
}
