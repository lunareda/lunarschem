// SPDX-License-Identifier: GPL-3.0-or-later
//! Decides when changed preferences are written: once they have been still for
//! a moment and no pointer is dragging, and in any case on exit.

use std::path::Path;

use crate::prefs::DesktopPreferences;

const DEBOUNCE_SECS: f64 = 0.75;

#[derive(Debug)]
pub struct PrefsSaver {
    saved: DesktopPreferences,
    /// The changed preferences and since when they have been so.
    pending: Option<(DesktopPreferences, f64)>,
    /// A write of these failed; only a further change or exit tries again.
    failed: Option<DesktopPreferences>,
}

impl PrefsSaver {
    /// Start with `saved` being what is on disk.
    pub fn new(saved: DesktopPreferences) -> Self {
        Self {
            saved,
            pending: None,
            failed: None,
        }
    }

    /// Look at the preferences of one frame. Returns how long until another
    /// look is needed, if one is.
    pub fn tick(
        &mut self,
        path: &Path,
        current: DesktopPreferences,
        now: f64,
        pointer_held: bool,
    ) -> Option<f64> {
        if current == self.saved || self.failed.as_ref() == Some(&current) {
            self.pending = None;
            return None;
        }
        let since = match &self.pending {
            Some((pending, since)) if *pending == current => *since,
            _ => now,
        };
        let elapsed = (now - since).max(0.0);
        if elapsed >= DEBOUNCE_SECS && !pointer_held {
            self.flush(path, current);
            return None;
        }
        self.pending = Some((current, since));
        let wait = DEBOUNCE_SECS - elapsed;
        Some(if wait > 0.0 { wait } else { DEBOUNCE_SECS })
    }

    /// Write `current` now if it differs from the file.
    pub fn flush(&mut self, path: &Path, current: DesktopPreferences) {
        self.pending = None;
        if current == self.saved {
            return;
        }
        if current.save_to_path(path).is_ok() {
            self.saved = current;
            self.failed = None;
        } else {
            self.failed = Some(current);
        }
    }
}

#[cfg(test)]
mod tests;
