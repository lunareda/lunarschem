// SPDX-License-Identifier: GPL-3.0-or-later
//! The sources in the tabs and the session's copy of them, which agents read and edit.

use ferroschem_hdl::HdlFile;

use crate::app::FerroSchemUi;
use crate::components::toast::Severity;
use crate::digital::state::DigitalFile;

impl FerroSchemUi {
    /// Give the source `path` a new text, in its tab, where it can be saved and undone.
    pub(crate) fn put_source_text(&mut self, path: &str, text: &str) {
        let index = self.digital.files.iter().position(|f| f.path == path);
        let Some(index) = index else {
            return;
        };
        if let Some(file) = self.digital.files.get_mut(index) {
            file.replace_text(text.to_owned());
        }
        self.open_changed_source(index);
    }

    /// Take the edits that agents made to the sources (`hdl.source.edit`), and lend the open document's
    /// session the texts as they are now.
    pub(crate) fn share_sources(&mut self) {
        let edited = self.session.take_source_edits();
        self.put_source_edits(&edited);
        self.lend_sources();
    }

    /// Put `edited`, what agents made of the sources, into their tabs.
    pub(crate) fn put_source_edits(&mut self, edited: &[HdlFile]) {
        for file in edited {
            if !self.digital.files.iter().any(|f| f.path == file.path)
                && let Err(e) = self.digital.add_file(&file.path, String::new(), None)
            {
                self.report_error(e);
                continue;
            }
            self.put_source_text(&file.path, &file.text);
        }
        if let [first, ..] = edited {
            let more = match edited.len() {
                1 => String::new(),
                n => format!(" and {} more", n - 1),
            };
            let text = format!("{}{more} changed. Save to keep it", first.path);
            self.toasts.push(Severity::Info, text);
        }
    }

    /// Lend the open document's session the texts of the sources as they are now.
    pub(crate) fn lend_sources(&mut self) {
        let lent = self.session.lent_sources();
        let same =
            |(own, lent): (&DigitalFile, &HdlFile)| own.path == lent.path && own.text == lent.text;
        let sources = &self.digital;
        if sources.sources().count() != lent.len() || !sources.sources().zip(lent).all(same) {
            let files = sources.sources().map(|f| HdlFile {
                path: f.path.clone(),
                text: f.text.clone(),
            });
            let files = files.collect();
            self.session.lend_sources(files);
        }
    }
}
