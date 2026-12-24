// SPDX-License-Identifier: GPL-3.0-or-later
//! Quitting the app with unsaved work: one question about all of it, saving one document after
//! another, and the answer for the host (ADR 0040).
//!
//! The host asks with [`FerroSchemUi::request_quit`] and looks for the answer with
//! [`FerroSchemUi::settle_quit`] each frame, after it has handled the requests of that frame. Only
//! the answer ends the app. A save that is cancelled, refused or fails withdraws the quit.

use std::collections::VecDeque;

use ferroschem_core::Document;
use ferroschem_engine::app_update::InstallEnd;

use crate::app::FerroSchemUi;
use crate::app::tabs::file_name_from_path;

/// Why the app is to quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitReason {
    /// The window was closed, or Quit was chosen.
    User,
    /// To finish installing an update, which stays ready when the user cancels.
    Update,
}

/// The app may quit now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuitAnswer {
    pub reason: QuitReason,
    /// The user gave up what is still unsaved, so none of it is to be kept.
    pub discard: bool,
}

/// How far a quit that was asked for has come.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// The question is on the screen.
    Asking,
    /// Saving, one document at a time: a new one asks for its file name.
    Saving {
        left: VecDeque<u64>,
        current: Option<u64>,
    },
    Discarded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Quitting {
    reason: QuitReason,
    step: Step,
}

/// A document whose changes are in no file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnsavedDocument {
    id: u64,
    pub(crate) name: String,
    pub(crate) kind: &'static str,
}

impl FerroSchemUi {
    /// Every schematic, symbol, layout and source with unsaved changes, in tab order.
    pub(crate) fn unsaved_documents(&self) -> Vec<UnsavedDocument> {
        let tabs = self.tab_summaries().into_iter().filter(|tab| tab.dirty);
        let documents = tabs.map(|tab| {
            let session = self.tab_document(tab.id).map(|(session, _)| session);
            let symbol = session.is_some_and(|s| matches!(s.document, Document::Symbol(_)));
            UnsavedDocument {
                id: tab.id,
                name: tab.file_title,
                kind: if symbol { "symbol" } else { "schematic" },
            }
        });
        let layouts = self.unsaved_layouts().into_iter();
        let sources = self.unsaved_sources().into_iter();
        documents
            .chain(layouts.map(|layout| UnsavedDocument {
                id: layout.tab_id,
                name: layout.name,
                kind: "layout",
            }))
            .chain(sources.map(|source| UnsavedDocument {
                id: source.tab_id,
                name: file_name_from_path(&source.path).to_owned(),
                kind: "source",
            }))
            .collect()
    }

    /// Quit once unsaved work is dealt with: [`Self::settle_quit`] says when.
    pub fn request_quit(&mut self, reason: QuitReason) {
        if self.quitting.is_some() {
            if reason == QuitReason::Update {
                self.updates.install_finished(InstallEnd::Postponed);
            }
            return;
        }
        // This question covers the tabs that were being closed.
        self.stop_closing_tabs();
        self.command_palette_open = false;
        self.command_palette_query.clear();
        self.close_component_picker();
        self.quitting = Some(Quitting {
            reason,
            step: Step::Asking,
        });
    }

    /// Why the app is to quit, while the user is asked about unsaved work.
    pub(crate) fn quit_question(&self) -> Option<QuitReason> {
        self.quitting
            .as_ref()
            .filter(|quitting| quitting.step == Step::Asking)
            .map(|quitting| quitting.reason)
    }

    pub(crate) fn save_and_quit(&mut self) {
        let left = self.unsaved_documents().iter().map(|d| d.id).collect();
        if let Some(quitting) = &mut self.quitting {
            quitting.step = Step::Saving {
                left,
                current: None,
            };
        }
    }

    pub(crate) fn quit_without_saving(&mut self) {
        if let Some(quitting) = &mut self.quitting {
            quitting.step = Step::Discarded;
        }
    }

    /// Stay open, with everything as it is. An update waits for the next try.
    pub(crate) fn cancel_quit(&mut self) {
        if let Some(quitting) = self.quitting.take()
            && quitting.reason == QuitReason::Update
        {
            self.updates.install_finished(InstallEnd::Postponed);
        }
    }

    /// Carry a quit further, and return the answer once the app may quit. `dialog_open` holds the
    /// next save back while a file dialog is on the screen, since only one can be.
    pub fn settle_quit(&mut self, dialog_open: bool) -> Option<QuitAnswer> {
        let quitting = self.quitting.clone()?;
        self.settle_layouts();
        let reason = quitting.reason;
        let discard = match quitting.step {
            Step::Discarded => true,
            Step::Asking if self.unsaved_documents().is_empty() => false,
            Step::Asking => return None,
            Step::Saving { left, current } => {
                if dialog_open || !self.save_for_quit(left, current) {
                    return None;
                }
                false
            }
        };
        self.quitting = None;
        Some(QuitAnswer { reason, discard })
    }

    /// Save what is left, as far as that goes without an answer from the host or the user.
    /// Whether nothing is unsaved any more.
    fn save_for_quit(&mut self, mut left: VecDeque<u64>, mut current: Option<u64>) -> bool {
        loop {
            if let Some(id) = current {
                // Waiting for the file, or for the answer about a file that changed.
                if self.is_saving(id) || self.question_open() {
                    break;
                }
                // Cancelled, refused or failed, or changed again meanwhile.
                if self.unsaved_documents().iter().any(|d| d.id == id) {
                    self.cancel_quit();
                    return false;
                }
            }
            let unsaved = self.unsaved_documents();
            current = left.pop_front();
            match current {
                Some(id) if unsaved.iter().any(|d| d.id == id) => {
                    self.show_unnamed(id);
                    self.save_tab(id, false);
                }
                Some(_) => current = None,
                None if unsaved.is_empty() => return true,
                None => {
                    // Something changed after the question, so ask about that too.
                    if let Some(quitting) = &mut self.quitting {
                        quitting.step = Step::Asking;
                    }
                    return false;
                }
            }
        }
        if let Some(quitting) = &mut self.quitting {
            quitting.step = Step::Saving { left, current };
        }
        false
    }

    /// Bring a document without a file to the front, so that it is clear what the dialog names.
    fn show_unnamed(&mut self, id: u64) {
        if let Some(tab) = self.file_tab(id) {
            if tab.path.is_none() {
                self.show_file_tab(id);
            }
        } else if self
            .tab_document(id)
            .is_some_and(|(_, path)| path.is_none())
            && let Some(index) = self.find_tab_index_by_id(id)
        {
            self.reveal_tab(index);
        }
    }

    /// Whether the host still has to answer a save.
    #[must_use]
    pub fn is_saving_any(&self) -> bool {
        !self.pending_saves.is_empty()
            || !self.open_layouts.saves.is_empty()
            || !self.digital.saves.is_empty()
    }

    /// Whether the host still has to answer a save of tab `id`.
    fn is_saving(&self, id: u64) -> bool {
        self.pending_saves.contains_key(&id)
            || self.open_layouts.saves.contains_key(&id)
            || self.digital.saves.contains_key(&id)
    }
}
