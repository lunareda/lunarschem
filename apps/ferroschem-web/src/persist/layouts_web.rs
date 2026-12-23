// SPDX-License-Identifier: GPL-3.0-or-later
//! Unsaved layouts in browser storage, so that they come back after a reload, a crash or a closed
//! page (ADR 0039).
//!
//! Each is one record, `layout:<page>:<number>`, with its name and its contents as GDSII. A page is
//! one run of the app in one browser tab. It holds a lock on its name for as long as it runs, so
//! another tab that starts takes over only the layouts of pages that are gone.
//!
//! A layout is written when drawing pauses, and the pause has to be longer the larger it is.

use std::collections::VecDeque;

use ferroschem_engine::base64;
use ferroschem_ui_egui::{FerroSchemUi, Severity, UnsavedLayout};
use serde::{Deserialize, Serialize};

use crate::file_io::MAX_WEB_FILE_BYTES;
use crate::storage_schema::{WebStorageBackend, WebStorageChannel};

/// What the key of every kept layout starts with.
pub(crate) const LAYOUT_PREFIX: &str = "layout:";
/// Largest layout kept, as GDSII.
pub const MAX_KEPT_LAYOUT_BYTES: usize = MAX_WEB_FILE_BYTES;
/// Largest record read back: base64 takes four characters for three bytes.
const MAX_RECORD_BYTES: usize = MAX_KEPT_LAYOUT_BYTES / 3 * 4 + 256 * 1024;
const RECORD_VERSION: u32 = 1;

/// Seconds without a change before a layout is written.
const PAUSE_SECS: f64 = 1.0;
/// Bytes that make that pause a second longer.
const BYTES_PER_PAUSE_SEC: f64 = 2.0 * 1024.0 * 1024.0;
/// So many pauses after the first change it is written anyway.
const PAUSES_AT_MOST: f64 = 15.0;
/// Seconds before a layout that could not be kept is tried again.
const RETRY_SECS: f64 = 60.0;

/// The page a key belongs to.
pub(crate) fn page_of(key: &str) -> Option<&str> {
    key.strip_prefix(LAYOUT_PREFIX)?
        .split_once(':')
        .map(|(page, _)| page)
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    schema_version: u32,
    name: String,
    path: Option<String>,
    gds_base64: String,
}

/// The version alone, which is read before the rest: a newer record may look different.
#[derive(Debug, Deserialize)]
struct Version {
    schema_version: u32,
}

/// A layout with unsaved changes and its record.
#[derive(Debug)]
struct Kept {
    tab_id: u64,
    key: String,
    /// The state now, by its count of edits, and since when.
    edits: u64,
    changed_at: f64,
    /// When the oldest change in no record was made.
    waiting_since: Option<f64>,
    /// The state in the record.
    stored: Option<u64>,
    /// States on their way there, oldest first.
    writing: VecDeque<u64>,
    /// Size when last written.
    bytes: usize,
    /// Why the state now is not stored.
    problem: Option<String>,
    retry_at: f64,
}

impl Kept {
    /// The newest state that is stored, or will be.
    fn newest(&self) -> Option<u64> {
        self.writing.back().copied().or(self.stored)
    }

    fn is_stored(&self) -> bool {
        self.stored == Some(self.edits)
    }

    /// When to write the state now.
    fn due(&self) -> f64 {
        let pause = PAUSE_SECS + self.bytes as f64 / BYTES_PER_PAUSE_SEC;
        let latest = self.waiting_since.unwrap_or(self.changed_at) + pause * PAUSES_AT_MOST;
        (self.changed_at + pause).min(latest).max(self.retry_at)
    }
}

/// The unsaved layouts of this page, and those that earlier pages left.
#[derive(Debug)]
pub(crate) struct WebLayoutStore {
    page: String,
    next: u64,
    kept: Vec<Kept>,
    /// Keys to delete once their last write is done, with the writes still under way.
    leaving: Vec<(String, usize)>,
    /// Records of earlier pages still to be opened, and the one being read.
    left: VecDeque<String>,
    reading: Option<String>,
    now: f64,
    /// Largest layout kept, in bytes.
    limit: usize,
}

impl WebLayoutStore {
    pub(crate) const fn new(page: String) -> Self {
        Self {
            page,
            next: 0,
            kept: Vec::new(),
            leaving: Vec::new(),
            left: VecDeque::new(),
            reading: None,
            now: 0.0,
            limit: MAX_KEPT_LAYOUT_BYTES,
        }
    }

    pub(crate) fn page(&self) -> &str {
        &self.page
    }

    /// Pages that are gone left these records, which are this page's from now on.
    pub(crate) fn take_over(&mut self, mut keys: Vec<String>) {
        // In the order of their tabs.
        keys.sort_by_key(|key| {
            let number = key.rsplit(':').next().and_then(|n| n.parse::<u64>().ok());
            (page_of(key).map(str::to_owned), number)
        });
        self.left.extend(keys);
    }

    /// Read the next layout an earlier page left. One at a time, since they can be large.
    pub(crate) fn read_next(
        &mut self,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        if self.reading.is_none()
            && let Some(key) = self.left.pop_front()
        {
            self.reading = Some(key.clone());
            backend.load_key(key, channel.clone());
        }
    }

    /// Open the layout read from `key` in a tab, as unsaved.
    pub(crate) fn open(
        &mut self,
        ui: &mut FerroSchemUi,
        key: String,
        value: Option<&str>,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        if self.reading.as_ref() == Some(&key) {
            self.reading = None;
        }
        // Without a value it could not be read just now, and stays for the next start.
        let Some(raw) = value else {
            return;
        };
        let version = serde_json::from_str::<Version>(raw).map(|v| v.schema_version);
        if version.is_ok_and(|v| v > RECORD_VERSION) {
            ui.report_error(
                "A newer version of FerroSchem kept an unsaved layout here. Reload the page to get \
                 that version",
            );
            return;
        }
        let Ok(record) = decode(raw) else {
            ui.report_error("An unsaved layout kept in the browser is damaged and was removed");
            backend.delete_key(key, channel.clone());
            return;
        };
        let opened = base64::decode(&record.gds_base64).and_then(|gds| {
            ui.recover_layout(&record.name, record.path.as_deref(), None, &gds)?;
            Ok(gds.len())
        });
        let bytes = match opened {
            Ok(bytes) => bytes,
            Err(err) => {
                ui.report_error(format!("Could not recover {}: {err}", record.name));
                return;
            }
        };
        // The newest tab stands last.
        if let Some(layout) = ui.unsaved_layouts().pop() {
            self.kept.push(Kept {
                tab_id: layout.tab_id,
                key,
                edits: layout.edits,
                changed_at: self.now,
                waiting_since: None,
                stored: Some(layout.edits),
                writing: VecDeque::new(),
                bytes,
                problem: None,
                retry_at: 0.0,
            });
        }
    }

    /// Bring the records up to date at the time `now`, or all of them at once without a time.
    /// Returns how long until another look is needed, if one is.
    pub(crate) fn tick(
        &mut self,
        ui: &mut FerroSchemUi,
        now: Option<f64>,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) -> Option<f64> {
        self.now = now.unwrap_or(self.now);
        let unsaved = ui.unsaved_layouts();
        self.drop_settled(&unsaved, backend, channel);
        let mut wait: Option<f64> = None;
        let mut wrote = false;
        for layout in unsaved {
            let index = self.follow(&layout);
            let Some(kept) = self.kept.get(index) else {
                continue;
            };
            if kept.newest() == Some(kept.edits) {
                continue;
            }
            let mut left = kept.due() - self.now;
            if now.is_some() && left <= 0.0 && (wrote || ui.pointer_held()) {
                left = 0.25;
            }
            if now.is_some() && left > 0.0 {
                wait = Some(wait.map_or(left, |w| w.min(left)));
                continue;
            }
            wrote = true;
            self.write(ui, index, layout, backend, channel);
        }
        wait
    }

    /// Delete the records of layouts that were saved, or closed without saving.
    fn drop_settled(
        &mut self,
        unsaved: &[UnsavedLayout],
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        let (kept, gone): (Vec<Kept>, Vec<Kept>) = std::mem::take(&mut self.kept)
            .into_iter()
            .partition(|kept| unsaved.iter().any(|l| l.tab_id == kept.tab_id));
        self.kept = kept;
        for gone in gone {
            if !gone.writing.is_empty() {
                self.leaving.push((gone.key, gone.writing.len()));
            } else if gone.stored.is_some() {
                backend.delete_key(gone.key, channel.clone());
            }
        }
    }

    /// Note the state of `layout` now; returns its place in the list.
    fn follow(&mut self, layout: &UnsavedLayout) -> usize {
        let now = self.now;
        if let Some(index) = self.kept.iter().position(|k| k.tab_id == layout.tab_id) {
            if let Some(kept) = self.kept.get_mut(index)
                && kept.edits != layout.edits
            {
                kept.edits = layout.edits;
                kept.changed_at = now;
                kept.waiting_since.get_or_insert(now);
            }
            return index;
        }
        // Never a key used before: that one may just be on its way out.
        self.next = self.next.saturating_add(1);
        self.kept.push(Kept {
            tab_id: layout.tab_id,
            key: format!("{LAYOUT_PREFIX}{}:{}", self.page, self.next),
            edits: layout.edits,
            changed_at: now,
            waiting_since: Some(now),
            stored: None,
            writing: VecDeque::new(),
            bytes: 0,
            problem: None,
            retry_at: 0.0,
        });
        self.kept.len() - 1
    }

    fn write(
        &mut self,
        ui: &mut FerroSchemUi,
        index: usize,
        layout: UnsavedLayout,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        let limit = self.limit;
        let contents = ui.layout_contents(layout.tab_id);
        let Some(kept) = self.kept.get_mut(index) else {
            return;
        };
        let record = contents.and_then(|gds| {
            kept.bytes = gds.len();
            if gds.len() > limit {
                return Err("it is too large".to_owned());
            }
            let record = Record {
                schema_version: RECORD_VERSION,
                name: layout.name.clone(),
                path: layout.path.clone(),
                gds_base64: base64::encode(&gds),
            };
            serde_json::to_string(&record).map_err(|e| e.to_string())
        });
        match record {
            Ok(json) => {
                kept.writing.push_back(layout.edits);
                kept.waiting_since = None;
                backend.put_json(kept.key.clone(), json, channel.clone());
            }
            Err(reason) => self.not_kept(ui, index, &reason),
        }
    }

    /// The browser wrote the record `key`, or could not (`failed`).
    pub(crate) fn written(
        &mut self,
        ui: &mut FerroSchemUi,
        key: &str,
        failed: Option<&str>,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        if let Some(index) = self.leaving.iter().position(|(k, _)| k == key) {
            if let Some((_, writes)) = self.leaving.get_mut(index) {
                *writes = writes.saturating_sub(1);
                if *writes == 0 {
                    self.leaving.swap_remove(index);
                    backend.delete_key(key.to_owned(), channel.clone());
                }
            }
            return;
        }
        let Some(index) = self.kept.iter().position(|k| k.key == key) else {
            return;
        };
        let Some(kept) = self.kept.get_mut(index) else {
            return;
        };
        let state = kept.writing.pop_front();
        match failed {
            Some(reason) => self.not_kept(ui, index, reason),
            None => {
                kept.stored = state;
                kept.problem = None;
                kept.retry_at = 0.0;
            }
        }
    }

    /// The state now of a layout is in no record. Say so once, not at every try, and not for every
    /// layout when the browser stores nothing. An older record stays: it is better than none.
    fn not_kept(&mut self, ui: &mut FerroSchemUi, index: usize, reason: &str) {
        let known = self
            .kept
            .iter()
            .enumerate()
            .any(|(i, k)| match k.problem.as_deref() {
                Some(problem) => i == index || problem == reason,
                None => false,
            });
        let (now, tab_id) = (self.now, self.kept.get(index).map(|k| k.tab_id));
        if let Some(kept) = self.kept.get_mut(index) {
            kept.problem = Some(reason.to_owned());
            kept.waiting_since.get_or_insert(now);
            kept.retry_at = now + RETRY_SECS;
        }
        if known {
            return;
        }
        let unsaved = ui.unsaved_layouts();
        if let Some(layout) = unsaved.iter().find(|l| Some(l.tab_id) == tab_id) {
            let text = not_kept_text(&layout.name, reason);
            ui.toasts.push(Severity::Warning, text);
        }
    }

    /// Whether every unsaved layout is stored as it is now.
    pub(crate) fn all_stored(&self, ui: &FerroSchemUi) -> bool {
        ui.unsaved_layouts().iter().all(|layout| {
            self.kept
                .iter()
                .any(|kept| kept.tab_id == layout.tab_id && kept.stored == Some(layout.edits))
        })
    }

    /// Whether a change waits to be stored, or a layout to be opened.
    pub(crate) fn is_busy(&self) -> bool {
        self.reading.is_some()
            || !self.left.is_empty()
            || self
                .kept
                .iter()
                .any(|kept| !kept.is_stored() && kept.problem.is_none())
    }

    /// Why a layout is not stored, for the status.
    pub(crate) fn problem(&self) -> Option<&str> {
        self.kept
            .iter()
            .filter(|kept| !kept.is_stored())
            .find_map(|kept| kept.problem.as_deref())
    }
}

fn not_kept_text(name: &str, reason: &str) -> String {
    format!(
        "{name} is not kept in the browser: {reason}. Save it before you close the page, or the \
         changes are lost."
    )
}

fn decode(raw: &str) -> Result<Record, String> {
    if raw.len() > MAX_RECORD_BYTES {
        return Err("too large".to_owned());
    }
    serde_json::from_str(raw).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{WebHosts, handle_web_platform_requests};
    use crate::pwa::{derive_persistence_status, should_warn_before_unload};
    use crate::storage::{MemoryStorageBackend, WebStorageHost};
    use ferroschem_ui_egui::PersistenceStatus;
    use serde_json::json;

    /// One run of the app in a browser tab.
    struct Page {
        ui: FerroSchemUi,
        hosts: WebHosts,
        now: f64,
    }

    impl Page {
        fn open(backend: &MemoryStorageBackend) -> Self {
            let mut hosts = WebHosts::new();
            hosts.storage = WebStorageHost::with_backend(Box::new(backend.clone()));
            let ui = FerroSchemUi::new();
            hosts.storage.request_bootstrap(&ui);
            let mut page = Self {
                ui,
                hosts,
                now: 0.0,
            };
            page.wait(0.0);
            page
        }

        fn wait(&mut self, secs: f64) {
            self.now += secs;
            for _ in 0..4 {
                let _ = egui::Context::default().run(egui::RawInput::default(), |ctx| {
                    self.ui.ui(ctx);
                });
                handle_web_platform_requests(&mut self.ui, &mut self.hosts);
                let WebHosts {
                    storage,
                    file,
                    library,
                    ..
                } = &mut self.hosts;
                storage.pump_events(&mut self.ui, file, library);
                storage.tick(&mut self.ui, file, library, self.now);
            }
        }

        fn draw(&mut self) -> Result<(), String> {
            let params = json!({ "layer": "68/20", "rect": [0, 0, 1, 2] });
            let done = self.ui.session.execute("layout.shape.add", &params);
            self.wait(0.0);
            done.map(|_| ()).map_err(|e| e.to_string())
        }

        fn shapes(&self) -> Option<usize> {
            let editor = &self.ui.session.loaded_layout()?.editor;
            Some(editor.open_cell()?.shapes.len())
        }

        fn warns(&self) -> bool {
            should_warn_before_unload(&self.ui, &self.hosts.storage)
        }

        fn warnings(&self) -> usize {
            let texts = self.ui.toasts.texts();
            texts.filter(|text| text.contains("not kept")).count()
        }
    }

    fn records(backend: &MemoryStorageBackend) -> usize {
        let entries = backend.snapshot();
        entries
            .keys()
            .filter(|key| key.starts_with(LAYOUT_PREFIX))
            .count()
    }

    #[test]
    fn an_unsaved_layout_comes_back_after_a_reload_until_it_is_saved_or_dropped()
    -> Result<(), String> {
        let backend = MemoryStorageBackend::new();
        let mut page = Page::open(&backend);
        page.ui.new_layout();
        page.draw()?;
        assert!(page.warns(), "not stored yet");
        page.wait(5.0);
        assert_eq!(records(&backend), 1);
        assert!(!page.warns());
        let name = page.ui.unsaved_layouts().pop().map(|l| l.name);

        // Another browser tab leaves it alone while this one runs.
        assert!(Page::open(&backend).ui.unsaved_layouts().is_empty());
        assert_eq!(records(&backend), 1);

        backend.close_pages();
        let mut again = Page::open(&backend);
        assert_eq!(again.ui.unsaved_layouts().pop().map(|l| l.name), name);
        assert_eq!(again.shapes(), Some(1));
        backend.refuse_writes(Some("nothing new to store"));
        again.wait(60.0);
        assert!(
            !again.warns() && again.warnings() == 0,
            "it is stored already"
        );
        backend.refuse_writes(None);
        again.draw()?;
        again.wait(5.0);
        assert_eq!(records(&backend), 1);

        backend.close_pages();
        let mut last = Page::open(&backend);
        assert_eq!(last.shapes(), Some(2));
        last.ui.request_save();
        last.wait(0.0);
        assert_eq!(records(&backend), 0, "saved");

        last.draw()?;
        last.wait(5.0);
        assert_eq!(records(&backend), 1);
        let id = last.ui.unsaved_layouts().pop().map(|l| l.tab_id);
        last.ui.close_file_tab(id.ok_or("no layout")?);
        last.wait(0.0);
        assert_eq!(records(&backend), 0, "closed without saving");
        Ok(())
    }

    #[test]
    fn a_layout_that_cannot_be_kept_is_reported_once_and_still_warned_about() -> Result<(), String>
    {
        let backend = MemoryStorageBackend::new();
        let mut page = Page::open(&backend);
        page.ui.new_layout();
        page.draw()?;
        page.wait(5.0);
        // It grows past the limit, and later the browser is full.
        for full in [false, true] {
            page.hosts.storage.layouts.limit = if full { MAX_KEPT_LAYOUT_BYTES } else { 10 };
            backend.refuse_writes(full.then_some("the browser's storage is full"));
            for _ in 0..3 {
                page.draw()?;
                page.wait(RETRY_SECS + 5.0);
            }
            assert!(page.warns());
            assert_eq!(page.warnings(), 1, "said once");
            let status = derive_persistence_status(&page.hosts.storage, true);
            assert!(
                matches!(
                    status,
                    PersistenceStatus::Partly { .. } | PersistenceStatus::Error { .. }
                ),
                "{status:?}"
            );
            assert_eq!(records(&backend), 1, "the older copy stays");
        }
        // Tried again by itself once there is room.
        backend.refuse_writes(None);
        page.wait(RETRY_SECS + 5.0);
        page.wait(0.0);
        assert!(!page.warns());
        let status = derive_persistence_status(&page.hosts.storage, true);
        assert!(
            matches!(status, PersistenceStatus::SavedLocal { .. }),
            "{status:?}"
        );
        backend.close_pages();
        assert_eq!(Page::open(&backend).shapes(), Some(7));
        Ok(())
    }
}
