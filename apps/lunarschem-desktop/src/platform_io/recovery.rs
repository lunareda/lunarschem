// SPDX-License-Identifier: GPL-3.0-or-later
//! Unsaved work kept for when the app stops before it is saved (ADR 0035).
//!
//! Each running app writes the tabs that have unsaved edits into its own file in
//! `recovery/`, a few seconds after a change, and holds a lock on a companion
//! `.lock` file for as long as it runs. The file goes once nothing is unsaved;
//! on quit it stays while something is, unless the user gave that up. At
//! start-up, a file whose lock can be taken belongs to an app that is gone, and
//! its tabs are offered back.
//!
//! Layouts are GDSII files of their own beside it (`<stem>-layout-<n>.gds`), written less often and
//! only when they changed: a chip can be large.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lunarschem_engine::FileStamp;
use lunarschem_files::write_file;
use lunarschem_ui_egui::{
    LunarSchemUi, RecoveryAnswer, SheetFile, UnsavedLayout, UnsavedSource, infer_export_format,
    recovered_name,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::design_files::{read_bounded_bytes, sheet_file_path};

/// Folder of recovery files, next to the preferences file.
const RECOVERY_DIR: &str = "recovery";
/// Seconds after the last change before the recovery file is written.
const DEBOUNCE_SECS: f64 = 2.0;
/// Seconds between two copies of a layout that is being edited.
const LAYOUT_SECS: f64 = 10.0;
/// Largest recovery file read back.
const MAX_RECOVERY_BYTES: usize = 256 * 1024 * 1024;
/// Largest copy of a layout read back; the layout reader takes no larger file.
const MAX_LAYOUT_BYTES: usize = 1024 * 1024 * 1024;
/// Version of the recovery file layout.
const RECORD_VERSION: u32 = 1;

/// The folder recovery files live in, for the preferences at `prefs_path`.
pub(crate) fn recovery_dir(prefs_path: &Path) -> Option<PathBuf> {
    prefs_path.parent().map(|dir| dir.join(RECOVERY_DIR))
}

#[derive(Debug, Serialize, Deserialize)]
struct RecoveryRecord {
    version: u32,
    tabs: Vec<RecoveredTab>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    layouts: Vec<RecoveredLayout>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sources: Vec<UnsavedSource>,
}

/// One layout with unsaved changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RecoveredLayout {
    name: String,
    path: Option<String>,
    /// The file at `path` as this layout knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_disk: Option<FileStamp>,
    /// Its file in the recovery folder.
    file: String,
}

/// One tab with unsaved edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RecoveredTab {
    pub(crate) title: String,
    pub(crate) source_path: Option<String>,
    /// The file at `source_path` as this tab knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_disk: Option<FileStamp>,
    /// The top sheet in the format of its file.
    pub(crate) text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) unsaved_sheets: Vec<RecoveredSheet>,
    /// The tab's history, exported against `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) history: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RecoveredSheet {
    name: String,
    format: String,
    text: String,
    /// Its own file as this tab knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_disk: Option<FileStamp>,
}

/// Recovery files left by an app that is gone, with their locks held until the
/// user answers, so no other app starting now offers them too.
pub(crate) struct Orphans {
    files: Vec<(PathBuf, PathBuf, Lock)>,
    tabs: Vec<RecoveredTab>,
    layouts: Vec<RecoveredLayout>,
    sources: Vec<UnsavedSource>,
}

/// A lock on a file, let go when dropped. Closing the file is not enough: a tool that starts at that
/// moment holds a copy of every open file until its own program runs, and the lock with it.
struct Lock(File);

impl Lock {
    /// `None` when the file cannot be opened or another app holds it.
    fn take(path: &Path) -> Option<Self> {
        let file = open_lock(path)?;
        file.try_lock().ok()?;
        Some(Self(file))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// This app's recovery file.
pub(crate) struct RecoveryJournal {
    file: PathBuf,
    lock_path: PathBuf,
    lock: Option<Lock>,
    /// Tab ids, revisions and unsaved state seen last with the unsaved sources, and since when.
    last_key: Option<ChangeKey>,
    pending_since: Option<f64>,
    /// The file exists on disk.
    written: bool,
    /// The layouts kept in files of their own.
    layouts: Vec<KeptLayout>,
    /// Copies of layouts saved or closed since, deleted once the record no longer names them.
    unused: Vec<String>,
    /// Why the last copy could not be written, until the user was told.
    failed: Option<String>,
    /// The user was told, and nothing was kept since.
    told: bool,
    orphans: Option<Orphans>,
}

/// See [`RecoveryJournal::last_key`].
type ChangeKey = (Vec<(u64, u64, bool)>, Vec<(u64, String)>);

/// An unsaved layout and its copy.
struct KeptLayout {
    unsaved: UnsavedLayout,
    /// When it was last written, or could not be, on the clock of [`RecoveryJournal::tick`].
    at: Option<f64>,
    file: Option<String>,
    /// The edits that `file` holds: an older copy is better than none.
    written: Option<u64>,
}

impl KeptLayout {
    fn is_current(&self) -> bool {
        self.written == Some(self.unsaved.edits)
    }
}

impl RecoveryJournal {
    /// Take a file of our own in `dir` and look for files of apps that are gone.
    /// Returns `None` when the folder cannot be used; the app then runs without.
    pub(crate) fn start(dir: &Path) -> Option<Self> {
        fs::create_dir_all(dir).ok()?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let stem = format!("app-{}-{nanos}", std::process::id());
        let lock_path = dir.join(format!("{stem}.lock"));
        let lock = Lock::take(&lock_path)?;
        let orphans = find_orphans(dir, &stem);
        Some(Self {
            file: dir.join(format!("{stem}.json")),
            lock_path,
            lock: Some(lock),
            last_key: None,
            pending_since: None,
            written: false,
            layouts: Vec::new(),
            unused: Vec::new(),
            failed: None,
            told: false,
            orphans,
        })
    }

    /// The documents found at start-up, by name, for the question to the user.
    pub(crate) fn orphan_names(&self) -> Vec<String> {
        self.orphans
            .as_ref()
            .map(|o| {
                let tabs = o.tabs.iter().map(|t| t.title.clone());
                let sources = o.sources.iter().map(|s| s.path.clone());
                tabs.chain(o.layouts.iter().map(|l| l.name.clone()))
                    .chain(sources)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Act on the user's answer about the files found at start-up. Recovered tabs
    /// open in `ui`; the files go only once their work is in this app's own file,
    /// and a tab that does not open stays in one for the next start. Returns the
    /// errors met.
    pub(crate) fn settle_orphans(
        &mut self,
        answer: RecoveryAnswer,
        ui: &mut LunarSchemUi,
        lib_dirs: &[PathBuf],
    ) -> Vec<String> {
        let Some(orphans) = self.orphans.take() else {
            return Vec::new();
        };
        match answer {
            // Dropping the locks leaves the files for the next start.
            RecoveryAnswer::Later => Vec::new(),
            RecoveryAnswer::Discard => {
                remove_orphans(orphans.files);
                self.remove_layouts(&orphans.layouts);
                Vec::new()
            }
            RecoveryAnswer::Recover => {
                let (mut errors, unopened) = open_recovered(ui, orphans.tabs, lib_dirs);
                let (opened, unread) = self.open_layouts(ui, orphans.layouts, &mut errors);
                let refused = open_sources(ui, orphans.sources, &mut errors);
                let mut files = orphans.files;
                let copies = self.keep_layouts(ui, None).map(|_| ());
                let kept = copies.and_then(|()| self.write(ui)).and_then(|()| {
                    if unopened.is_empty() && unread.is_empty() && refused.is_empty() {
                        return Ok(());
                    }
                    let Some((path, ..)) = files.first() else {
                        return Ok(());
                    };
                    write_record(path, unopened, unread, refused)?;
                    files.remove(0);
                    Ok(())
                });
                match kept {
                    Ok(()) => {
                        remove_orphans(files);
                        self.remove_layouts(&opened);
                    }
                    Err(err) => errors.push(err),
                }
                errors
            }
        }
    }

    /// Look at the tabs of one frame and write the file once changes settle.
    /// Returns how long until another look is needed, if one is.
    pub(crate) fn tick(&mut self, ui: &mut LunarSchemUi, now: f64) -> Option<f64> {
        let unsaved = ui.unsaved_layouts();
        let key: Vec<(u64, u64, bool)> = ui
            .tab_summaries()
            .iter()
            .map(|t| (t.id, t.revision, t.dirty))
            .chain(unsaved.iter().map(|l| (l.tab_id, l.edits, true)))
            .collect();
        let key = (key, ui.unsaved_sources_key());
        if self.last_key.as_ref() != Some(&key) {
            self.last_key = Some(key);
            self.pending_since = Some(now);
        }
        let since = self.pending_since?;
        let elapsed = (now - since).max(0.0);
        if elapsed < DEBOUNCE_SECS || ui.pointer_held() {
            return Some((DEBOUNCE_SECS - elapsed).max(0.1));
        }
        let layouts = self.keep_layouts(ui, Some(now));
        let written = self.write(ui);
        let wait = match (layouts, written) {
            (Ok(wait), Ok(())) => {
                self.told = false;
                wait
            }
            // Tried again, and also at exit.
            (Err(why), _) | (_, Err(why)) => {
                if !std::mem::replace(&mut self.told, true) {
                    self.failed = Some(why);
                }
                Some(LAYOUT_SECS)
            }
        };
        self.pending_since = wait.map(|_| since);
        wait
    }

    /// Why unsaved work is not kept, once each time that starts to fail.
    pub(crate) fn take_failure(&mut self) -> Option<String> {
        self.failed.take()
    }

    /// Bring the copies of the unsaved layouts up to date, each at most every [`LAYOUT_SECS`], or
    /// all of them without a time. Returns how long until the next one is due, or why one of them
    /// could not be written.
    fn keep_layouts(&mut self, ui: &LunarSchemUi, now: Option<f64>) -> Result<Option<f64>, String> {
        let mut old = std::mem::take(&mut self.layouts);
        let mut due: Option<f64> = None;
        let mut failed = None;
        for unsaved in ui.unsaved_layouts() {
            let last = old
                .iter()
                .position(|kept| kept.unsaved.tab_id == unsaved.tab_id)
                .map(|i| old.swap_remove(i));
            let mut kept = match last {
                Some(kept) => KeptLayout { unsaved, ..kept },
                None => KeptLayout {
                    unsaved,
                    at: None,
                    file: None,
                    written: None,
                },
            };
            let wait = match (now, kept.at) {
                (Some(now), Some(at)) => LAYOUT_SECS - (now - at),
                _ => 0.0,
            };
            if kept.is_current() {
                self.layouts.push(kept);
                continue;
            }
            if wait > 0.0 {
                due = Some(due.map_or(wait, |d| d.min(wait)));
                self.layouts.push(kept);
                continue;
            }
            let name = self.file.file_stem().unwrap_or_default().to_string_lossy();
            let copy = format!("{name}-layout-{}.gds", kept.unsaved.tab_id);
            let written = ui.layout_contents(kept.unsaved.tab_id).and_then(|gds| {
                write_file(&self.file.with_file_name(&copy), &gds).map_err(|e| e.to_string())
            });
            match written {
                Ok(()) => {
                    kept.file = Some(copy);
                    kept.written = Some(kept.unsaved.edits);
                }
                Err(why) => {
                    failed = Some(format!("failed to keep {}: {why}", kept.unsaved.name));
                }
            }
            kept.at = now;
            self.layouts.push(kept);
        }
        // Saved or closed since.
        self.unused
            .extend(old.into_iter().filter_map(|kept| kept.file));
        failed.map_or(Ok(due), Err)
    }

    /// Open layouts of an app that is gone: those that did, and those that could not be read.
    fn open_layouts(
        &self,
        ui: &mut LunarSchemUi,
        layouts: Vec<RecoveredLayout>,
        errors: &mut Vec<String>,
    ) -> (Vec<RecoveredLayout>, Vec<RecoveredLayout>) {
        layouts.into_iter().partition(|layout| {
            let opened = self
                .layout_file(layout)
                .ok_or_else(|| "its copy has no proper name".to_owned())
                .and_then(|file| read_bounded_bytes(&file, MAX_LAYOUT_BYTES))
                .and_then(|gds| {
                    ui.recover_layout(&layout.name, layout.path.as_deref(), layout.on_disk, &gds)
                });
            if let Err(err) = &opened {
                errors.push(format!("could not recover {}: {err}", layout.name));
            }
            opened.is_ok()
        })
    }

    fn remove_layouts(&self, layouts: &[RecoveredLayout]) {
        for file in layouts.iter().filter_map(|layout| self.layout_file(layout)) {
            let _ = fs::remove_file(file);
        }
    }

    /// The copy of `layout`; a record names only files of the recovery folder.
    fn layout_file(&self, layout: &RecoveredLayout) -> Option<PathBuf> {
        let plain = layout.file.starts_with("app-") && !layout.file.contains(['/', '\\']);
        plain.then(|| self.file.with_file_name(&layout.file))
    }

    /// The app is closing: write what is unsaved (or remove the file when
    /// nothing is), then let go of the lock.
    pub(crate) fn finish(&mut self, ui: &mut LunarSchemUi) {
        let _ = self.keep_layouts(ui, None);
        let _ = self.write(ui);
        self.lock = None;
        let _ = fs::remove_file(&self.lock_path);
    }

    /// The app is closing and the user gave up what is unsaved: nothing of it is kept.
    pub(crate) fn give_up(&mut self) {
        self.unused
            .extend(self.layouts.drain(..).filter_map(|kept| kept.file));
        self.remove_unused();
        if std::mem::take(&mut self.written) {
            let _ = fs::remove_file(&self.file);
        }
        self.lock = None;
        let _ = fs::remove_file(&self.lock_path);
    }

    /// Write the unsaved tabs, or remove the file when there are none.
    fn write(&mut self, ui: &mut LunarSchemUi) -> Result<(), String> {
        let tabs = unsaved_tabs(ui);
        let layouts: Vec<RecoveredLayout> = self
            .layouts
            .iter()
            .filter_map(|kept| {
                Some(RecoveredLayout {
                    name: kept.unsaved.name.clone(),
                    path: kept.unsaved.path.clone(),
                    on_disk: kept.unsaved.on_disk,
                    file: kept.file.clone()?,
                })
            })
            .collect();
        let sources = ui.unsaved_sources();
        if tabs.is_empty() && layouts.is_empty() && sources.is_empty() {
            if self.written {
                fs::remove_file(&self.file)
                    .map_err(|e| format!("failed to remove {}: {e}", self.file.display()))?;
                self.written = false;
            }
            self.remove_unused();
            return Ok(());
        }
        write_record(&self.file, tabs, layouts, sources)?;
        self.written = true;
        self.remove_unused();
        Ok(())
    }

    fn remove_unused(&mut self) {
        for file in self.unused.drain(..) {
            // A tab may have been saved and changed again.
            if !self.layouts.iter().any(|l| l.file.as_ref() == Some(&file)) {
                let _ = fs::remove_file(self.file.with_file_name(file));
            }
        }
    }
}

impl RecoveredTab {
    /// The unsaved subcircuit sheets, as the UI takes them.
    pub(crate) fn sheets(&self) -> Vec<SheetFile> {
        self.unsaved_sheets
            .iter()
            .map(|s| SheetFile {
                name: s.name.clone(),
                format: s.format.clone(),
                text: s.text.clone(),
            })
            .collect()
    }
}

fn write_record(
    path: &Path,
    tabs: Vec<RecoveredTab>,
    layouts: Vec<RecoveredLayout>,
    sources: Vec<UnsavedSource>,
) -> Result<(), String> {
    let record = RecoveryRecord {
        version: RECORD_VERSION,
        tabs,
        layouts,
        sources,
    };
    let text = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    write_file(path, text.as_bytes())
        .map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn remove_orphans(files: Vec<(PathBuf, PathBuf, Lock)>) {
    for (json, lock_path, lock) in files {
        // Unlocked and closed first: some systems refuse to remove an open file.
        drop(lock);
        let _ = fs::remove_file(json);
        let _ = fs::remove_file(lock_path);
    }
}

/// Every tab with unsaved edits, as it would be saved.
fn unsaved_tabs(ui: &mut LunarSchemUi) -> Vec<RecoveredTab> {
    let mut out = Vec::new();
    for summary in ui.tab_summaries() {
        if !summary.dirty {
            continue;
        }
        let format = infer_export_format(
            summary
                .source_path
                .as_deref()
                .unwrap_or(&summary.file_title),
        );
        let Ok(text) = ui.export_tab_text(summary.id, format) else {
            continue;
        };
        let path = summary.source_path.as_deref();
        let on_disk = path.and_then(|path| ui.known_file(summary.id, path));
        let unsaved_sheets = ui
            .unsaved_sheets(summary.id)
            .unwrap_or_default()
            .into_iter()
            .map(|s| RecoveredSheet {
                on_disk: sheet_path(ui, summary.id, path, &s.name)
                    .and_then(|path| ui.known_file(summary.id, &path)),
                name: s.name,
                format: s.format,
                text: s.text,
            })
            .collect();
        let history = ui.tab_history_for_text(summary.id, &text);
        out.push(RecoveredTab {
            title: summary.file_title,
            source_path: summary.source_path,
            on_disk,
            text,
            unsaved_sheets,
            history,
        });
    }
    out
}

/// The file of the subcircuit sheet `name` of `tab_id`, a design in the file `top`.
fn sheet_path(ui: &LunarSchemUi, tab_id: u64, top: Option<&str>, name: &str) -> Option<String> {
    let path = sheet_file_path(ui, tab_id, Path::new(top?), name).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn open_lock(path: &Path) -> Option<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()
}

/// Recovery files in `dir` other than `own_stem` whose app is gone.
fn find_orphans(dir: &Path, own_stem: &str) -> Option<Orphans> {
    let mut found = Orphans {
        files: Vec::new(),
        tabs: Vec::new(),
        layouts: Vec::new(),
        sources: Vec::new(),
    };
    for path in fs::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem == own_stem || path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let lock_path = dir.join(format!("{stem}.lock"));
        // Held by an app that still runs: its file is not ours to offer.
        let Some(lock) = Lock::take(&lock_path) else {
            continue;
        };
        let record = read_bounded_bytes(&path, MAX_RECOVERY_BYTES)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<RecoveryRecord>(&bytes).ok())
            .filter(|r| r.version == RECORD_VERSION);
        // A file that does not read (a newer layout, a damaged disk) stays where
        // it is, so nothing in it is deleted unseen.
        let Some(record) = record else {
            continue;
        };
        found.tabs.extend(record.tabs);
        found.layouts.extend(record.layouts);
        found.sources.extend(record.sources);
        found.files.push((path, lock_path, lock));
    }
    (!found.files.is_empty()).then_some(found)
}

/// Open the sources of an app that is gone, as unsaved. Returns those that did not.
fn open_sources(
    ui: &mut LunarSchemUi,
    sources: Vec<UnsavedSource>,
    errors: &mut Vec<String>,
) -> Vec<UnsavedSource> {
    let mut refused = sources;
    refused.retain(|source| {
        let on_disk = source.disk_path.as_deref().map(Path::new);
        let saved = on_disk.and_then(|path| super::hdl_files::read_source(path).ok());
        let opened = ui.recover_source(source.clone(), saved);
        if let Err(err) = &opened {
            errors.push(format!("could not recover {}: {err}", source.path));
        }
        opened.is_err()
    });
    refused
}

/// Open the recovered tabs, each through the same path as a file read from
/// disk (so its symbols and subcircuits load from its folder), as unsaved.
/// Returns the errors met and the tabs they kept closed; the others still open.
fn open_recovered(
    ui: &mut LunarSchemUi,
    tabs: Vec<RecoveredTab>,
    lib_dirs: &[PathBuf],
) -> (Vec<String>, Vec<RecoveredTab>) {
    let mut errors = Vec::new();
    let mut unopened = Vec::new();
    for tab in tabs {
        let opened = match tab.source_path.as_deref() {
            Some(path) => {
                let path = Path::new(path);
                let open = super::find_open_file(ui, path);
                let open = open.and_then(|index| ui.tab_summaries().into_iter().nth(index));
                match open {
                    // It has other unsaved work, of now or of another app that stopped.
                    Some(open) if open.dirty => {
                        let title = recovered_name(&tab.title, 1);
                        super::load_design_copy(ui, path, &title, &tab.text, lib_dirs)
                    }
                    open => {
                        // A clean copy opened from the file at start-up gives way.
                        if let Some(open) = open {
                            ui.close_tab(open.index);
                        }
                        super::load_design_text(ui, path, &tab.text, tab.on_disk, lib_dirs, true)
                    }
                }
            }
            None => ui.open_document(&tab.title, &tab.text, None).map(|_| ()),
        };
        match opened {
            Ok(()) => {
                ui.finish_recovered_tab(&tab.text, &tab.sheets(), tab.history.as_ref());
                // The kept sheets were drawn on what their files were then, not on what was just
                // read from them.
                let id = ui.active_tab_id();
                for sheet in &tab.unsaved_sheets {
                    if let Some(path) = sheet_path(ui, id, tab.source_path.as_deref(), &sheet.name)
                    {
                        ui.note_file(id, &path, sheet.on_disk);
                    }
                }
            }
            Err(err) => {
                errors.push(format!("could not recover {}: {err}", tab.title));
                unopened.push(tab);
            }
        }
    }
    (errors, unopened)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_let_go_is_free_while_a_starting_tool_has_a_copy() -> Result<(), String> {
        let path = std::env::temp_dir().join(format!("lunarschem_lock_{}", std::process::id()));
        let lock = Lock::take(&path).ok_or("not taken")?;
        let copy = lock.0.try_clone().map_err(|e| e.to_string())?;
        assert!(Lock::take(&path).is_none(), "another app holds it");
        drop(lock);
        assert!(Lock::take(&path).is_some());
        drop(copy);
        let _ = fs::remove_file(&path);
        Ok(())
    }
}
