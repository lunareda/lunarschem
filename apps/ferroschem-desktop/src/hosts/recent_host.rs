// SPDX-License-Identifier: GPL-3.0-or-later
//! Recent files on the Start page: the missing-file check and card previews read
//! from disk off the UI thread (phase 6).

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use ferroschem_ui_egui::FerroSchemUi;

/// Files larger than this get no preview.
const MAX_PREVIEW_BYTES: u64 = 4 * 1024 * 1024;

/// The desktop's clock for when a recent file was opened.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Reads recent files for their previews on worker threads.
pub struct RecentHost {
    tx: Sender<(String, String, String)>,
    rx: Receiver<(String, String, String)>,
}

impl RecentHost {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx }
    }

    /// Answer the Start page's requests and hand over finished previews.
    pub fn poll(&self, ui: &mut FerroSchemUi, ctx: &egui::Context) {
        if ui.take_recent_missing_check() {
            ui.mark_missing_recents(|id| Path::new(id).is_file());
        }
        for (id, name) in ui.take_recent_preview_requests() {
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            thread::spawn(move || {
                if let Some(text) = read_capped(Path::new(&id)) {
                    let _ = tx.send((id, name, text));
                    ctx.request_repaint();
                }
            });
        }
        while let Ok((id, name, text)) = self.rx.try_recv() {
            ui.provide_recent_preview(&id, &name, &text);
        }
    }
}

fn read_capped(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(MAX_PREVIEW_BYTES + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > MAX_PREVIEW_BYTES {
        return None;
    }
    String::from_utf8(buf).ok()
}
