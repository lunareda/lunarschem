// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening a document never replaces another one.
//!
//! Desktop and web follow the same rule: something that is already open is
//! switched to (with its unsaved edits), anything else gets its own tab, and
//! only an untouched blank "Untitled" tab is reused.

use ferroschem_core::Document;
use ferroschem_engine::Session;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::app::tabs::{TabSlot, infer_export_format};
use crate::app::types::AppView;
use crate::home::samples::{BuiltinSample, builtin_samples};

impl FerroSchemUi {
    /// Index of the tab whose document came from `path`.
    #[must_use]
    pub fn find_open_path(&self, path: &str) -> Option<usize> {
        self.tab_summaries()
            .into_iter()
            .find(|tab| tab.source_path.as_deref() == Some(path))
            .map(|tab| tab.index)
    }

    /// Whether the tab at `index` holds what `text`, a file called `name`, says:
    /// compared with the document as last loaded or saved, ignoring layout of
    /// the text. For hosts that cannot tell two files of one name apart.
    ///
    /// A tab descended into a subcircuit answers for the sheet it shows.
    #[must_use]
    pub fn tab_holds_text(&self, index: usize, name: &str, text: &str) -> bool {
        let (session, saved_entry) = match self.tabs.get(index) {
            Some(TabSlot::Active { .. }) => (&self.session, self.saved_entry),
            Some(TabSlot::Inactive(tab)) => (&tab.session, tab.saved_entry),
            None => return false,
        };
        // A tab restored with unsaved edits has no saved snapshot, and history
        // may have dropped the one there was.
        let saved = session
            .history()
            .entries()
            .iter()
            .find(|entry| Some(entry.id) == saved_entry)
            .map_or(&session.document, |entry| &entry.document);
        let format = json!({ "format": infer_export_format(name) });
        let export = |session: &mut Session| session.execute("doc.export", &format).ok();
        let mut held = Session::new();
        held.document = saved.clone();
        let mut picked = Session::new();
        if picked
            .execute("doc.load", &json!({ "name": name, "text": text }))
            .is_err()
        {
            return false;
        }
        export(&mut held).is_some_and(|a| export(&mut picked) == Some(a))
    }

    /// Index of the tab showing a built-in sample. A user's file of the same
    /// name has another source path, so it is not taken for the sample.
    #[must_use]
    pub fn find_open_sample(&self, sample: &BuiltinSample) -> Option<usize> {
        self.tab_summaries()
            .into_iter()
            .find(|tab| {
                tab.title == sample.doc_name
                    && tab
                        .source_path
                        .as_deref()
                        .is_none_or(|p| p == sample.id || p == sample.doc_name)
            })
            .map(|tab| tab.index)
    }

    /// Index of the tab already showing the `Recent` entry `id`: a path, a
    /// sample, or the name of a document that was never saved.
    #[must_use]
    pub fn find_open_recent(&self, id: &str) -> Option<usize> {
        if let Some(index) = self.find_open_path(id) {
            return Some(index);
        }
        if let Some(sample) = builtin_samples()
            .iter()
            .find(|s| s.id == id || s.doc_name == id)
        {
            return self.find_open_sample(sample);
        }
        self.tab_summaries()
            .into_iter()
            .find(|tab| tab.source_path.is_none() && tab.title == id)
            .map(|tab| tab.index)
    }

    /// Switch to the open tab at `index` and show its document.
    pub fn reveal_tab(&mut self, index: usize) {
        let _ = self.switch_tab(index);
        self.show_document_view();
        self.view = AppView::Workspace;
        self.clear_error();
    }

    /// Open a document read by the host. If `source_path` is already open, that
    /// tab is shown and `text` is ignored, so unsaved edits are never lost.
    ///
    /// Returns the id of the tab now showing the document; on a parse error the
    /// open tabs are untouched.
    pub fn open_document(
        &mut self,
        name: &str,
        text: &str,
        source_path: Option<String>,
    ) -> Result<u64, String> {
        if let Some(index) = source_path.as_deref().and_then(|p| self.find_open_path(p)) {
            self.reveal_tab(index);
            return Ok(self.active_tab_id());
        }
        let blank = self.is_active_blank().then_some(self.active_tab_index());
        let id = self.open_document_in_new_tab(name, text, source_path)?;
        if let Some(index) = blank {
            self.discard_replaced_tab(index);
        }
        Ok(id)
    }

    /// Open a built-in sample, or switch to it if it is already open.
    pub fn open_sample(&mut self, sample: &BuiltinSample) {
        if let Some(index) = self.find_open_sample(sample) {
            self.reveal_tab(index);
            return;
        }
        if !self.is_active_blank() {
            self.open_new_tab();
        }
        self.load_sample(sample);
        self.view = AppView::Workspace;
    }

    /// An "Untitled" document that nothing has happened to.
    pub(crate) fn is_active_blank(&self) -> bool {
        let untitled = self
            .session
            .document_name
            .as_deref()
            .is_none_or(|n| n == "Untitled.fsch" || n == "Untitled.fsym");
        let empty = match &self.session.document {
            Document::Schematic(sch) => {
                sch.wires.is_empty()
                    && sch.instances.is_empty()
                    && sch.graphics.is_empty()
                    && sch.props.is_empty()
                    && sch.netlist_blocks.is_empty()
                    && sch.comment.is_empty()
            }
            Document::Symbol(sym) => {
                sym.pins.is_empty()
                    && sym.graphics.is_empty()
                    && sym.props.is_empty()
                    && sym.netlist_blocks.is_empty()
                    && sym.comment.is_empty()
            }
        };
        untitled
            && empty
            && self.source_path.is_none()
            && !self.is_active_dirty()
            // The one entry is the document as it was created.
            && self.session.history().len() <= 1
            // Imported results would be lost with the tab.
            && self.session.sim_dataset().is_none()
    }
}

#[cfg(test)]
mod tests;
