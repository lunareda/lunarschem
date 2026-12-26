// SPDX-License-Identifier: GPL-3.0-or-later
//! Live reload: when the workspace's settings files change on disk (edited in another
//! program, or after `git pull`), the open workspace reads them again.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use lunarschem_ui_egui::{LunarSchemUi, Severity};

use super::workspace_files::list_workspace_entries;

/// How often the files are looked at.
const POLL_EVERY: Duration = Duration::from_secs(2);

/// The settings files a workspace folder can hold, watched whether or not they exist yet.
const WATCHED: [&str; 8] = [
    "lunarschem.toml",
    "lunarschem.yaml",
    "lunarschem.yml",
    "ferroschem.toml",
    "lunarschem.local.toml",
    "lunarschem.local.yaml",
    "lunarschem.local.yml",
    "ferroschem.local.toml",
];

/// Each watched file's last change time, `None` while it does not exist.
type Stamps = Vec<(PathBuf, Option<SystemTime>)>;

/// Watches the window's workspace folder.
#[derive(Debug)]
pub(crate) struct WorkspaceWatch {
    root: Option<String>,
    stamps: Stamps,
    next: Instant,
}

impl Default for WorkspaceWatch {
    fn default() -> Self {
        Self {
            root: None,
            stamps: Vec::new(),
            next: Instant::now(),
        }
    }
}

fn stamps(root: &str) -> Stamps {
    WATCHED
        .iter()
        .map(|name| {
            let path = Path::new(root).join(name);
            let time = fs::metadata(&path).and_then(|m| m.modified()).ok();
            (path, time)
        })
        .collect()
}

impl WorkspaceWatch {
    /// Look at the files when it is time. Returns `true` when the workspace was read again.
    pub(crate) fn poll(&mut self, ui: &mut LunarSchemUi, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + POLL_EVERY;
        let Some(root) = ui.workspace_ui.root.clone() else {
            self.root = None;
            self.stamps.clear();
            return false;
        };
        if self.root.as_deref() != Some(root.as_str()) {
            self.stamps = stamps(&root);
            self.root = Some(root);
            return false;
        }
        let current = stamps(&root);
        if current == self.stamps {
            let (files, dirs) = list_workspace_entries(Path::new(&root));
            if files != ui.workspace_ui.files || dirs != ui.workspace_ui.dirs {
                ui.refresh_workspace_files(&root, files, dirs);
            }
            return false;
        }
        // Only the tab that holds the workspace can take the new settings; another tab
        // waits, and the change is picked up when that tab is shown again.
        if ui.session.workspace().is_none_or(|ws| ws.root != root) {
            return false;
        }
        self.stamps = current;
        reload(ui, &root)
    }
}

/// Read the workspace again into the active tab. Saving a setting from the app already did,
/// so a file that reads the same as what is loaded changes nothing and says nothing.
fn reload(ui: &mut LunarSchemUi, root: &str) -> bool {
    let fresh = match lunarschem_script::load_workspace(root, &lunarschem_script::NativeVfs) {
        Ok(fresh) => fresh,
        Err(err) => {
            ui.report_error(format!("The workspace settings no longer read: {err}"));
            return false;
        }
    };
    if ui.session.workspace() == Some(&fresh) {
        return false;
    }
    if let Err(err) = ui.session.open_workspace(Path::new(root)) {
        ui.report_error(err.to_string());
        return false;
    }
    let (files, dirs) = list_workspace_entries(Path::new(root));
    ui.refresh_workspace_files(root, files, dirs);
    ui.check_workspace_trust();
    if let Some(note) = ui.apply_workspace_ai() {
        ui.toasts.push(Severity::Info, note);
    }
    ui.toasts.push(
        Severity::Info,
        "The workspace settings changed on disk and were read again.",
    );
    true
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::time::UNIX_EPOCH;

    use super::*;

    #[test]
    fn a_changed_settings_file_is_read_again() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("lunarschem_ws_watch_{nanos}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join("lunarschem.toml");
        fs::write(&file, "[pdk]\ncorner = \"tt\"\n").map_err(|e| e.to_string())?;
        let mut ui = LunarSchemUi::new();
        super::super::workspace_files::open_workspace(&mut ui, &dir, &[])?;

        let mut watch = WorkspaceWatch::default();
        let start = Instant::now();
        assert!(
            !watch.poll(&mut ui, start),
            "the first look only takes stamps"
        );
        assert!(!watch.poll(&mut ui, start), "too soon to look again");

        fs::write(&file, "[pdk]\ncorner = \"ss\"\n").map_err(|e| e.to_string())?;
        // Some file systems keep change times in whole seconds: make the change visible.
        if let Some(first) = watch.stamps.first_mut() {
            first.1 = Some(UNIX_EPOCH);
        }
        assert!(watch.poll(&mut ui, start + POLL_EVERY));
        assert_eq!(ui.session.workspace_info()["pdk"]["corner"], "ss");

        // A change that reads the same as what is loaded says nothing.
        if let Some(first) = watch.stamps.first_mut() {
            first.1 = Some(UNIX_EPOCH);
        }
        assert!(!watch.poll(&mut ui, start + POLL_EVERY * 2));
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
