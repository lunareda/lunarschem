// SPDX-License-Identifier: GPL-3.0-or-later
//! Unsaved work kept for when the app stops before it is saved (ADR 0035).
//!
//! Each running app writes the tabs that have unsaved edits into its own file in
//! `recovery/`, a few seconds after a change, and holds a lock on a companion
//! `.lock` file for as long as it runs. The file goes once nothing is unsaved;
//! on quit it stays while something is, so quitting never loses edits. At
//! start-up, a file whose lock can be taken belongs to an app that is gone, and
//! its tabs are offered back.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ferroschem_files::write_file;
use ferroschem_ui_egui::{FerroSchemUi, RecoveryAnswer, SheetFile, infer_export_format};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::design_files::read_bounded_bytes;

/// Folder of recovery files, next to the preferences file.
const RECOVERY_DIR: &str = "recovery";
/// Seconds after the last change before the recovery file is written.
const DEBOUNCE_SECS: f64 = 2.0;
/// Largest recovery file read back.
const MAX_RECOVERY_BYTES: usize = 256 * 1024 * 1024;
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
}

/// One tab with unsaved edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RecoveredTab {
    pub(crate) title: String,
    pub(crate) source_path: Option<String>,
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
}

/// Recovery files left by an app that is gone, with their locks held until the
/// user answers, so no other app starting now offers them too.
pub(crate) struct Orphans {
    files: Vec<(PathBuf, PathBuf, File)>,
    tabs: Vec<RecoveredTab>,
}

/// This app's recovery file.
pub(crate) struct RecoveryJournal {
    file: PathBuf,
    lock_path: PathBuf,
    lock: Option<File>,
    /// Tab ids, revisions and unsaved state seen last, and since when.
    last_key: Option<Vec<(u64, u64, bool)>>,
    pending_since: Option<f64>,
    /// The file exists on disk.
    written: bool,
    orphans: Option<Orphans>,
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
        let lock = open_lock(&lock_path)?;
        lock.try_lock().ok()?;
        let orphans = find_orphans(dir, &stem);
        Some(Self {
            file: dir.join(format!("{stem}.json")),
            lock_path,
            lock: Some(lock),
            last_key: None,
            pending_since: None,
            written: false,
            orphans,
        })
    }

    /// The documents found at start-up, by name, for the question to the user.
    pub(crate) fn orphan_names(&self) -> Vec<String> {
        self.orphans
            .as_ref()
            .map(|o| o.tabs.iter().map(|t| t.title.clone()).collect())
            .unwrap_or_default()
    }

    /// Act on the user's answer about the files found at start-up. Recovered tabs
    /// open in `ui`; the files go only once their work is in this app's own file,
    /// and a tab that does not open stays in one for the next start. Returns the
    /// errors met.
    pub(crate) fn settle_orphans(
        &mut self,
        answer: RecoveryAnswer,
        ui: &mut FerroSchemUi,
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
                Vec::new()
            }
            RecoveryAnswer::Recover => {
                let (mut errors, unopened) = open_recovered(ui, orphans.tabs, lib_dirs);
                let mut files = orphans.files;
                let kept = self.write(ui).and_then(|()| {
                    if unopened.is_empty() {
                        return Ok(());
                    }
                    let Some((path, ..)) = files.first() else {
                        return Ok(());
                    };
                    write_record(path, unopened)?;
                    files.remove(0);
                    Ok(())
                });
                match kept {
                    Ok(()) => remove_orphans(files),
                    Err(err) => errors.push(err),
                }
                errors
            }
        }
    }

    /// Look at the tabs of one frame and write the file once changes settle.
    /// Returns how long until another look is needed, if one is.
    pub(crate) fn tick(&mut self, ui: &mut FerroSchemUi, now: f64) -> Option<f64> {
        let key: Vec<(u64, u64, bool)> = ui
            .tab_summaries()
            .iter()
            .map(|t| (t.id, t.revision, t.dirty))
            .collect();
        if self.last_key.as_ref() != Some(&key) {
            self.last_key = Some(key);
            self.pending_since = Some(now);
        }
        let since = self.pending_since?;
        let elapsed = (now - since).max(0.0);
        if elapsed < DEBOUNCE_SECS || ui.pointer_held() {
            return Some((DEBOUNCE_SECS - elapsed).max(0.1));
        }
        self.pending_since = None;
        // A failed write is tried again at the next change or at exit.
        let _ = self.write(ui);
        None
    }

    /// The app is closing: write what is unsaved (or remove the file when
    /// nothing is), then let go of the lock.
    pub(crate) fn finish(&mut self, ui: &mut FerroSchemUi) {
        let _ = self.write(ui);
        self.lock = None;
        let _ = fs::remove_file(&self.lock_path);
    }

    /// Write the unsaved tabs, or remove the file when there are none.
    fn write(&mut self, ui: &mut FerroSchemUi) -> Result<(), String> {
        let tabs = unsaved_tabs(ui);
        if tabs.is_empty() {
            if self.written {
                fs::remove_file(&self.file)
                    .map_err(|e| format!("failed to remove {}: {e}", self.file.display()))?;
                self.written = false;
            }
            return Ok(());
        }
        write_record(&self.file, tabs)?;
        self.written = true;
        Ok(())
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

fn write_record(path: &Path, tabs: Vec<RecoveredTab>) -> Result<(), String> {
    let record = RecoveryRecord {
        version: RECORD_VERSION,
        tabs,
    };
    let text = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    write_file(path, text.as_bytes())
        .map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn remove_orphans(files: Vec<(PathBuf, PathBuf, File)>) {
    for (json, lock_path, lock) in files {
        // Unlocked and closed first: some systems refuse to remove an open file.
        drop(lock);
        let _ = fs::remove_file(json);
        let _ = fs::remove_file(lock_path);
    }
}

/// Every tab with unsaved edits, as it would be saved.
fn unsaved_tabs(ui: &mut FerroSchemUi) -> Vec<RecoveredTab> {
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
        let unsaved_sheets = ui
            .unsaved_sheets(summary.id)
            .unwrap_or_default()
            .into_iter()
            .map(|s| RecoveredSheet {
                name: s.name,
                format: s.format,
                text: s.text,
            })
            .collect();
        let history = ui.tab_history_for_text(summary.id, &text);
        out.push(RecoveredTab {
            title: summary.file_title,
            source_path: summary.source_path,
            text,
            unsaved_sheets,
            history,
        });
    }
    out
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
    };
    for path in fs::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem == own_stem || path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let lock_path = dir.join(format!("{stem}.lock"));
        let Some(lock) = open_lock(&lock_path) else {
            continue;
        };
        // Held by an app that still runs: its file is not ours to offer.
        if lock.try_lock().is_err() {
            continue;
        }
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
        found.files.push((path, lock_path, lock));
    }
    (!found.files.is_empty()).then_some(found)
}

/// Open the recovered tabs, each through the same path as a file read from
/// disk (so its symbols and subcircuits load from its folder), as unsaved.
/// Returns the errors met and the tabs they kept closed; the others still open.
fn open_recovered(
    ui: &mut FerroSchemUi,
    tabs: Vec<RecoveredTab>,
    lib_dirs: &[PathBuf],
) -> (Vec<String>, Vec<RecoveredTab>) {
    let mut errors = Vec::new();
    let mut unopened = Vec::new();
    for tab in tabs {
        let opened = match tab.source_path.as_deref() {
            Some(path) => {
                // A clean copy opened from the file at start-up gives way.
                if let Some(index) = super::find_open_file(ui, Path::new(path))
                    && !ui.tab_summaries().get(index).is_some_and(|t| t.dirty)
                {
                    ui.close_tab(index);
                }
                super::load_design_text(ui, Path::new(path), &tab.text, lib_dirs, true)
            }
            None => ui.open_document(&tab.title, &tab.text, None).map(|_| ()),
        };
        match opened {
            Ok(()) => ui.finish_recovered_tab(&tab.text, &tab.sheets(), tab.history.as_ref()),
            Err(err) => {
                errors.push(format!("could not recover {}: {err}", tab.title));
                unopened.push(tab);
            }
        }
    }
    (errors, unopened)
}
