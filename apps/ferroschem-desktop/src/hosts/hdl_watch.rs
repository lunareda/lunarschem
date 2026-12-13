// SPDX-License-Identifier: GPL-3.0-or-later
//! Notices when a Verilog or VHDL file open in the Digital tab changes on disk,
//! as when it is edited in another editor, and hands the new text to the UI.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use ferroschem_ui_egui::FerroSchemUi;

use crate::platform_io::hdl_files::read_source;

/// How often the open files' times are read.
const POLL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Seen {
    /// Each open file's modification time when last looked at.
    times: BTreeMap<String, SystemTime>,
    last: Option<Instant>,
}

/// Remembers each open file's modification time between frames.
#[derive(Default)]
pub(crate) struct HdlFileWatch {
    seen: Mutex<Seen>,
}

impl HdlFileWatch {
    /// Look at the open files' times at most once a [`POLL`]. Returns how many reloaded.
    pub(crate) fn poll(&self, ui: &mut FerroSchemUi) -> usize {
        let Ok(mut seen) = self.seen.lock() else {
            return 0;
        };
        if seen.last.is_some_and(|last| last.elapsed() < POLL) {
            return 0;
        }
        seen.last = Some(Instant::now());
        let paths: Vec<String> = ui
            .digital
            .files
            .iter()
            .filter_map(|f| f.disk_path.clone())
            .collect();
        seen.times.retain(|path, _| paths.contains(path));
        let mut reloaded = 0usize;
        for path in paths {
            let Ok(modified) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
                continue;
            };
            match seen.times.insert(path.clone(), modified) {
                Some(before) if before != modified => {
                    if let Ok(text) = read_source(Path::new(&path))
                        && ui.digital.changed_on_disk(&path, text)
                    {
                        reloaded = reloaded.saturating_add(1);
                    }
                }
                _ => {}
            }
        }
        reloaded
    }

    /// Forget the last look, so the next poll runs at once (for tests).
    #[cfg(test)]
    pub(crate) fn poll_now(&self, ui: &mut FerroSchemUi) -> usize {
        if let Ok(mut seen) = self.seen.lock() {
            seen.last = None;
        }
        self.poll(ui)
    }
}
