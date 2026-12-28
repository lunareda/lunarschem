// SPDX-License-Identifier: GPL-3.0-or-later
//! Closing several tabs at once, documents and files, from a tab's menu: the others, those
//! to its left or right, the saved ones, or all. Tabs without unsaved changes
//! close at once; each one with changes is then asked about in turn, and
//! Cancel stops the rest.

use crate::app::LunarSchemUi;

/// Which tabs a menu action closes, seen from the tab it was opened on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabCloseScope {
    Others,
    Left,
    Right,
    Saved,
    All,
}

impl TabCloseScope {
    /// Menu order and labels.
    pub const MENU: [(Self, &'static str); 5] = [
        (Self::Others, "Close Others"),
        (Self::Left, "Close to the Left"),
        (Self::Right, "Close to the Right"),
        (Self::Saved, "Close Saved"),
        (Self::All, "Close All"),
    ];

    /// Whether the tab at `other` in the row is among those closed from the tab at `index`.
    #[must_use]
    pub const fn includes(self, other: usize, dirty: bool, index: usize) -> bool {
        match self {
            Self::Others => other != index,
            Self::Left => other < index,
            Self::Right => other > index,
            Self::Saved => !dirty,
            Self::All => true,
        }
    }

    /// Short id for control names.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Others => "close_others",
            Self::Left => "close_left",
            Self::Right => "close_right",
            Self::Saved => "close_saved",
            Self::All => "close_all",
        }
    }
}

impl LunarSchemUi {
    /// The tabs as they stand in the row, documents and then files: the id of each, and whether it
    /// has unsaved changes.
    pub(crate) fn tab_row(&self) -> Vec<(u64, bool)> {
        let documents = self.tab_summaries().into_iter();
        let files = self.file_tabs().iter();
        documents
            .map(|tab| (tab.id, tab.dirty))
            .chain(files.map(|tab| (tab.id(), self.file_tab_modified(tab))))
            .collect()
    }

    /// Ids of the tabs `scope` closes, seen from the tab at `index` of the row, in tab order.
    #[must_use]
    pub fn tabs_in_close_scope(&self, index: usize, scope: TabCloseScope) -> Vec<u64> {
        let row = self.tab_row().into_iter().enumerate();
        row.filter(|&(other, (_, dirty))| scope.includes(other, dirty, index))
            .map(|(_, (id, _))| id)
            .collect()
    }

    /// Close the tabs `scope` names, seen from the tab at `index`. A lone
    /// blank tab is left as it is, since closing it changes nothing.
    pub fn close_tabs_in_scope(&mut self, index: usize, scope: TabCloseScope) {
        let ids = self.tabs_in_close_scope(index, scope);
        self.close_tabs(&ids);
    }

    /// Close the tabs `ids`: those without unsaved changes now, the others one
    /// question at a time.
    pub fn close_tabs(&mut self, ids: &[u64]) {
        let row = self.tab_row().into_iter();
        let dirty: Vec<u64> = row
            .filter(|(id, dirty)| *dirty && ids.contains(id))
            .map(|(id, _)| id)
            .collect();
        for &id in ids.iter().filter(|id| !dirty.contains(id)) {
            if self.file_tab(id).is_some() {
                self.close_file_tab(id);
                continue;
            }
            if self.tabs.len() == 1 && self.is_active_blank() {
                continue;
            }
            if let Some(index) = self.find_tab_index_by_id(id) {
                let _ = self.close_tab(index);
            }
        }
        self.tab_close_queue = dirty;
        self.ask_next_tab_close();
    }

    /// Ask about the next tab waiting to be closed, once no question is open and the save that the last
    /// answer started has ended: its file dialog can still be open, and there is only one at a time.
    pub(crate) fn ask_next_tab_close(&mut self) {
        while !self.question_open() && !self.is_saving_any() && !self.tab_close_queue.is_empty() {
            let id = self.tab_close_queue.remove(0);
            if let Some(index) = self.find_tab_index_by_id(id) {
                let _ = self.request_close_tab(index);
            } else {
                self.request_close_file_tab(id);
            }
        }
    }

    /// Whether a question about a file waits for its answer; nothing else gets the keys then.
    pub(crate) fn question_open(&self) -> bool {
        self.pending_tab_close.is_some()
            || self.pending_replace.is_some()
            || self.quit_question().is_some()
    }

    /// Cancel the question open now, every close still waiting after it, and a quit.
    pub(crate) fn stop_closing_tabs(&mut self) {
        self.tab_close_queue.clear();
        self.pending_replace = None;
        self.cancel_quit();
        self.cancel_pending_tab_close();
    }
}

#[cfg(test)]
mod tests {
    use super::TabCloseScope;
    use crate::app::LunarSchemUi;
    use crate::app::tabs::RestoredTabInput;

    fn restored(title: &str, dirty: bool) -> RestoredTabInput {
        RestoredTabInput {
            title: title.to_owned(),
            source_path: Some(format!("/designs/{title}")),
            text: "(lunarschem_sch (version 1))\n".to_owned(),
            dirty,
            unsaved_sheets: Vec::new(),
            sheets: Vec::new(),
            history: None,
        }
    }

    fn titles(ui: &LunarSchemUi) -> Vec<String> {
        ui.tab_summaries()
            .into_iter()
            .map(|tab| tab.title)
            .collect()
    }

    fn four_tabs() -> LunarSchemUi {
        let mut ui = LunarSchemUi::new();
        ui.replace_workspace_tabs(
            vec![
                restored("a.lsch", false),
                restored("b.lsch", true),
                restored("c.lsch", false),
                restored("d.lsch", true),
            ],
            2,
            &[],
        );
        ui
    }

    /// Closing to the right of `b` closes the saved `c` at once and asks about
    /// the edited `d`; the edited `b` itself is kept.
    #[test]
    fn closing_many_tabs_asks_about_each_unsaved_one() {
        let mut ui = four_tabs();
        ui.close_tabs_in_scope(1, TabCloseScope::Right);
        assert_eq!(titles(&ui), ["a.lsch", "b.lsch", "d.lsch"]);
        let asked = ui.pending_tab_close.as_ref().map(|p| p.title.clone());
        assert_eq!(asked.as_deref(), Some("d.lsch"));
        assert!(ui.confirm_discard_pending_tab_close());
        assert_eq!(titles(&ui), ["a.lsch", "b.lsch"]);

        // Close All asks about `b`; Cancel keeps it and stops there.
        ui.close_tabs_in_scope(0, TabCloseScope::All);
        assert_eq!(titles(&ui), ["b.lsch"]);
        ui.stop_closing_tabs();
        assert!(ui.pending_tab_close.is_none());
        assert!(ui.tab_close_queue.is_empty());
        assert_eq!(titles(&ui), ["b.lsch"]);
    }

    /// Save on a tab without a file opens a dialog, and the next question waits for its end.
    #[test]
    fn the_next_question_waits_for_the_save_before_it() {
        let mut ui = LunarSchemUi::new();
        let tabs = ["a.lsch", "b.lsch"].map(|name| RestoredTabInput {
            source_path: None,
            ..restored(name, true)
        });
        ui.replace_workspace_tabs(tabs.into(), 0, &[]);
        ui.close_tabs_in_scope(0, TabCloseScope::All);
        let asked = ui.pending_tab_close.clone();
        assert!(asked.is_some());
        if let Some(asked) = asked {
            crate::shell::close_prompt::save(&mut ui, &asked);
        }
        ui.ask_next_tab_close();
        assert!(ui.is_saving_any() && ui.pending_tab_close.is_none());
        let requests = ui.drain_platform_requests();
        let asked = requests.iter().find_map(|request| match request {
            crate::PlatformRequest::SaveFileAsDialog {
                tab_id, save_id, ..
            } => Some((*tab_id, *save_id)),
            _ => None,
        });
        let (tab, save) = asked.unwrap_or_default();
        ui.finish_save(tab, save, Some("/designs/a.lsch".to_owned()));
        ui.ask_next_tab_close();
        assert!(ui.pending_tab_close.is_some());
    }

    /// Files stand after the documents, and are closed with them.
    #[test]
    fn files_are_among_the_tabs_that_are_closed() {
        let mut ui = four_tabs();
        for name in ["top.v", "models.spice"] {
            ui.deliver_hdl_files(vec![crate::OpenedHdlFile {
                path: name.to_owned(),
                text: String::new(),
                disk_path: None,
            }]);
        }
        let names = |ui: &LunarSchemUi| -> Vec<String> {
            let tabs = ui.file_tabs().iter();
            tabs.map(|tab| tab.name().to_owned()).collect()
        };
        ui.close_tabs_in_scope(4, TabCloseScope::Right);
        assert_eq!(names(&ui), ["top.v"]);
        ui.close_tabs_in_scope(0, TabCloseScope::Saved);
        assert_eq!(titles(&ui), ["b.lsch", "d.lsch"]);
        assert!(names(&ui).is_empty());
    }

    /// Close Saved never asks a question and never loses an edit.
    #[test]
    fn close_saved_keeps_every_edited_tab() {
        let mut ui = four_tabs();
        ui.close_tabs_in_scope(0, TabCloseScope::Saved);
        assert_eq!(titles(&ui), ["b.lsch", "d.lsch"]);
        assert!(ui.pending_tab_close.is_none());
    }
}
