// SPDX-License-Identifier: GPL-3.0-or-later
//! The Start page's recent files: record, pin, remove and the missing-file marker.

use super::LunarSchemUi;
use super::types::RecentDocEntry;
use crate::home::samples::builtin_samples;

/// Unpinned recent files kept; pinned ones are kept on top of these.
pub const MAX_RECENT: usize = 12;

/// What a recent file is, by its name: it decides how the file opens and how its card looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecentKind {
    Schematic,
    Symbol,
    /// A chip layout: GDSII (also gzipped), a Magic `.mag` file, or DEF and LEF.
    Layout,
    /// Simulation results: a SPICE `.raw`, VCD or FST file.
    Waveform,
}

impl RecentKind {
    #[must_use]
    pub fn of(name: &str) -> Self {
        let lower = name.trim().to_ascii_lowercase();
        let lower = lower.strip_suffix(".gz").unwrap_or(&lower);
        let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
        match ext {
            "lsym" | "fsym" | "sym" => Self::Symbol,
            "gds" | "gds2" | "gdsii" | "mag" | "def" | "lef" | "tlef" => Self::Layout,
            "raw" | "vcd" | "fst" => Self::Waveform,
            _ => Self::Schematic,
        }
    }

    /// A schematic or symbol: opens as a tab and has a drawn preview.
    #[must_use]
    pub fn is_document(self) -> bool {
        matches!(self, Self::Schematic | Self::Symbol)
    }
}

impl LunarSchemUi {
    /// Record a document at the front of the Start/Home page `Recent` list
    /// (deduplicated; at most [`MAX_RECENT`] unpinned entries plus the pinned ones).
    pub fn record_recent(&mut self, id: impl Into<String>, name: impl Into<String>) {
        let id = id.into();
        let name = name.into();
        if id.trim().is_empty() || name.trim().is_empty() {
            return;
        }
        if RecentKind::of(&name).is_document() {
            self.home_ui
                .record_recent_document(&id, self.session.document.clone());
        }
        // A pin survives the file being opened again.
        let before = self.recent_docs.iter().find(|e| e.id == id);
        let (pinned, in_browser) = before.map_or((false, false), |e| (e.pinned, e.in_browser));
        // If we are upgrading a bare filename entry to a full path (same display name),
        // avoid keeping a duplicate bare entry underneath the full path.
        self.recent_docs
            .retain(|existing| existing.id != id && !(existing.id == name && id != name));
        let mut entry = RecentDocEntry::new(id, name);
        entry.opened_at = (self.clock)();
        entry.pinned = pinned;
        entry.in_browser = in_browser;
        self.recent_docs.insert(0, entry);
        self.trim_recent();
    }

    /// Replace the Start/Home page `Recent` list (when hydrating stored entries).
    /// Blank and repeated entries are skipped.
    pub fn set_recent_docs(&mut self, entries: Vec<RecentDocEntry>) {
        self.recent_docs.clear();
        for entry in entries {
            if entry.id.trim().is_empty() || entry.name.trim().is_empty() {
                continue;
            }
            if self.recent_docs.iter().any(|e| e.id == entry.id) {
                continue;
            }
            self.recent_docs.push(entry);
        }
        self.trim_recent();
        self.home_ui.request_missing_check();
    }

    /// Pin or unpin a recent file.
    pub fn pin_recent(&mut self, id: &str, pinned: bool) {
        if let Some(entry) = self.recent_docs.iter_mut().find(|e| e.id == id) {
            entry.pinned = pinned;
        }
        self.trim_recent();
    }

    /// Remove a recent file from the list (the file itself is untouched).
    pub fn remove_recent(&mut self, id: &str) {
        self.recent_docs.retain(|e| e.id != id);
    }

    /// Set the missing-file marker from the host's check; `exists` is asked once per entry.
    /// A built-in example has no file and is never missing.
    pub fn mark_missing_recents(&mut self, exists: impl Fn(&str) -> bool) {
        for entry in &mut self.recent_docs {
            let example = builtin_samples()
                .iter()
                .any(|s| s.id == entry.id || s.doc_name == entry.id);
            entry.missing = !example && !exists(&entry.id);
        }
    }

    /// Recent files in the order the Start page shows them: pinned first,
    /// then newest first, each with its index in [`LunarSchemUi::recent_docs`].
    #[must_use]
    pub fn recents_in_display_order(&self) -> Vec<(usize, RecentDocEntry)> {
        let mut list: Vec<(usize, RecentDocEntry)> =
            self.recent_docs.iter().cloned().enumerate().collect();
        // Stable: within pinned and unpinned, the stored (newest first) order stays.
        list.sort_by_key(|(_, e)| !e.pinned);
        list
    }

    /// For the host: whether Home asked for a missing-file check (on opening
    /// and on Refresh). Answer with [`LunarSchemUi::mark_missing_recents`].
    pub fn take_recent_missing_check(&mut self) -> bool {
        self.home_ui.take_missing_check()
    }

    /// For the host: recent files (id, name) whose card has no preview yet.
    /// Each is asked for once. Read the file, off the UI thread where possible,
    /// and pass its text to [`LunarSchemUi::provide_recent_preview`].
    pub fn take_recent_preview_requests(&mut self) -> Vec<(String, String)> {
        let ids = self.home_ui.take_preview_requests();
        self.recent_docs
            .iter()
            .filter(|e| ids.contains(&e.id))
            .map(|e| (e.id.clone(), e.name.clone()))
            .collect()
    }

    /// Build a recent file's card preview from the text the host read.
    pub fn provide_recent_preview(&mut self, id: &str, name: &str, text: &str) {
        self.home_ui.provide_recent_preview(id, name, text);
    }

    fn trim_recent(&mut self) {
        let mut unpinned = 0;
        self.recent_docs.retain(|e| {
            // The list is the only way to a design that is kept in the browser.
            if e.pinned || e.in_browser {
                return true;
            }
            unpinned += 1;
            unpinned <= MAX_RECENT
        });
    }
}
