// SPDX-License-Identifier: GPL-3.0-or-later
//! One file dialog: the system's, or LunarSchem's own question for a path where the system has none.
//!
//! macOS and Windows always have one. On Linux the desktop offers it through its portal, or `zenity`
//! draws it. A bare window manager may have neither, and then `rfd` answers as if the user had
//! cancelled. [`Asker`] steps in there, so that opening and saving still work.

use std::path::{Path, PathBuf, absolute};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use lunarschem_ui_egui::{LunarSchemUi, PathQuestion};

use super::save_name::{Endings, pick_with_ending};

/// Shown under the field, so that the user knows why no dialog came.
const NO_DIALOG: &str = "This system offers no file dialog. To get one, install zenity, or \
                         xdg-desktop-portal with the part for your desktop. Until then, type the path here.";

const REPLACE_TITLE: &str = "Replace File";

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Carries a question from the thread that waits for a dialog to the app's window, and the answer
/// back.
#[derive(Default)]
pub(crate) struct Asker {
    state: Mutex<AskerState>,
}

#[derive(Default)]
struct AskerState {
    wake: Option<Wake>,
    /// Asked, but not on the screen yet.
    new: Option<(PathQuestion, Sender<Option<String>>)>,
    /// On the screen.
    shown: Option<Sender<Option<String>>>,
}

impl Asker {
    fn state(&self) -> std::sync::MutexGuard<'_, AskerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wakes the app when there is a question.
    pub(crate) fn set_wake(&self, wake: Wake) {
        self.state().wake = Some(wake);
    }

    /// Ask, and wait for the answer: the text typed, or `None` for Cancel. Never on the thread that
    /// draws, which has to show the question.
    fn ask(&self, question: PathQuestion) -> Option<String> {
        let (tx, rx) = mpsc::channel();
        let wake = {
            let mut state = self.state();
            state.new = Some((question, tx));
            state.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
        rx.recv().ok().flatten()
    }

    /// Once a frame: put a new question on the screen, and hand an answer to who asked.
    pub(crate) fn pump(&self, ui: &mut LunarSchemUi) {
        let mut state = self.state();
        if let Some(answer) = ui.take_path_answer()
            && let Some(asked) = state.shown.take()
        {
            let _ = asked.send(answer);
        }
        if let Some((question, answer)) = state.new.take() {
            ui.ask_for_path(question);
            state.shown = Some(answer);
        }
    }
}

/// What a typed path has to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    File,
    Folder,
    /// A file to write, which may not be there yet.
    Save,
}

impl Wanted {
    const fn confirm(self) -> &'static str {
        match self {
            Self::File => "Open",
            Self::Folder => "Use Folder",
            Self::Save => "Save",
        }
    }

    /// Why `path` cannot be used, if so.
    fn problem(self, path: &Path) -> Option<String> {
        let shown = path.display();
        match self {
            Self::File if path.is_dir() => Some(format!("{shown} is a folder")),
            Self::File if !path.exists() => Some(format!("{shown} is not there")),
            Self::Folder if !path.is_dir() => Some(format!("{shown} is not a folder")),
            Self::Save if path.is_dir() => Some(format!(
                "{shown} is a folder; add a name for the file after it"
            )),
            Self::Save => {
                let folder = path.parent()?;
                (!folder.is_dir()).then(|| format!("The folder {} is not there", folder.display()))
            }
            Self::File | Self::Folder => None,
        }
    }
}

/// The path that `typed` means: `~` is the home folder, and a relative one starts in `folder`.
fn typed_path(typed: &str, folder: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let in_home = typed
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    if let (Some(rest), Some(home)) = (in_home, home) {
        return Some(home.join(rest.trim_start_matches('/')));
    }
    Some(folder.join(typed))
}

/// A file dialog with its title, filters and folder.
#[derive(Clone)]
pub(super) struct FileDialog {
    title: String,
    filters: Vec<(String, Vec<String>)>,
    folder: Option<PathBuf>,
    asker: Arc<Asker>,
}

impl FileDialog {
    pub(super) fn new(asker: &Arc<Asker>, title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            filters: Vec::new(),
            folder: None,
            asker: Arc::clone(asker),
        }
    }

    pub(super) fn add_filter(mut self, name: &str, endings: &[&str]) -> Self {
        let endings = endings.iter().map(|&e| e.to_owned()).collect();
        self.filters.push((name.to_owned(), endings));
        self
    }

    /// Start in `folder`, if it is there.
    pub(super) fn folder(mut self, folder: Option<&Path>) -> Self {
        if let Some(folder) = folder.filter(|f| f.is_dir()) {
            self.folder = Some(folder.to_path_buf());
        }
        self
    }

    fn native(&self) -> rfd::AsyncFileDialog {
        let mut dialog = rfd::AsyncFileDialog::new().set_title(&self.title);
        for (name, endings) in &self.filters {
            dialog = dialog.add_filter(name, endings);
        }
        match &self.folder {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        }
    }

    pub(super) fn wait_for_file(self) -> Option<PathBuf> {
        if !system::has_file_dialog() {
            return self.typed(Wanted::File, "");
        }
        let dialog = self.native();
        path_of(start_and_wait(move || dialog.pick_file()))
    }

    /// Several files; typed, it is one.
    pub(super) fn wait_for_files(self) -> Vec<PathBuf> {
        if !system::has_file_dialog() {
            return self.typed(Wanted::File, "").into_iter().collect();
        }
        let dialog = self.native();
        start_and_wait(move || dialog.pick_files())
            .unwrap_or_default()
            .iter()
            .map(|h| h.path().to_path_buf())
            .collect()
    }

    pub(super) fn wait_for_folder(self) -> Option<PathBuf> {
        if !system::has_file_dialog() {
            return self.typed(Wanted::Folder, "");
        }
        let dialog = self.native();
        path_of(start_and_wait(move || dialog.pick_folder()))
    }

    /// `suggested` is the name to start with. See [`super::save_name`] for the ending.
    pub(super) fn wait_for_save(self, suggested: &str, endings: Endings) -> Option<PathBuf> {
        let native = system::has_file_dialog();
        let pick = |name: &str, folder: Option<&Path>| {
            let dialog = self.clone().folder(folder);
            if !native {
                return dialog.typed_to_save(name);
            }
            let dialog = dialog.native().set_file_name(name);
            path_of(start_and_wait(move || dialog.save_file()))
        };
        pick_with_ending(endings, suggested, pick, |path| self.may_replace(path))
    }

    /// Ask for the path until it can be used.
    fn typed(&self, wanted: Wanted, name: &str) -> Option<PathBuf> {
        let home = std::env::home_dir();
        let folder = self
            .folder
            .clone()
            .or_else(|| home.clone())
            .and_then(|folder| absolute(folder).ok())
            .unwrap_or_else(|| PathBuf::from("/"));
        // Joined with an empty name, a folder ends with its slash, ready for one.
        let mut text = folder.join(name).display().to_string();
        let mut error = None;
        loop {
            text = self.asker.ask(PathQuestion {
                title: self.title.clone(),
                confirm: wanted.confirm().to_owned(),
                path: Some(text),
                note: NO_DIALOG.to_owned(),
                error: error.take(),
            })?;
            let Some(path) = typed_path(&text, &folder, home.as_deref()) else {
                error = Some("Type a path".to_owned());
                continue;
            };
            match wanted.problem(&path) {
                Some(problem) => error = Some(problem),
                None => return Some(path),
            }
        }
    }

    /// Like the system's dialog, ask before a file is replaced. A No leads back to the path.
    fn typed_to_save(&self, name: &str) -> Option<PathBuf> {
        let mut dialog = self.clone();
        let mut name = name.to_owned();
        loop {
            let path = dialog.typed(Wanted::Save, &name)?;
            if !path.exists() || self.typed_replace(&path) {
                return Some(path);
            }
            name = file_name(&path);
            dialog = dialog.folder(path.parent());
        }
    }

    /// [`Self::may_replace`], asked in the app's window.
    fn typed_replace(&self, path: &Path) -> bool {
        let question = PathQuestion {
            title: REPLACE_TITLE.to_owned(),
            confirm: "Replace".to_owned(),
            note: format!("\"{}\" is there already. Replace it?", file_name(path)),
            ..PathQuestion::default()
        };
        self.asker.ask(question).is_some()
    }

    /// Whether the user lets the file at `path` be replaced.
    fn may_replace(&self, path: &Path) -> bool {
        if !system::has_message_dialog() {
            return self.typed_replace(path);
        }
        let mut name = file_name(path);
        if cfg!(target_os = "linux") {
            // The text is markup there.
            name = name.replace('&', "&amp;").replace('<', "&lt;");
        }
        let question = rfd::AsyncMessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title(REPLACE_TITLE)
            .set_description(format!("\"{name}\" is there already. Replace it?"))
            .set_buttons(rfd::MessageButtons::YesNo);
        start_and_wait(move || question.show()) == rfd::MessageDialogResult::Yes
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn path_of(picked: Option<rfd::FileHandle>) -> Option<PathBuf> {
    picked.map(|h| h.path().to_path_buf())
}

/// Starts a dialog and waits for its answer (on the worker thread running it).
///
/// macOS looks up the app's windows while a dialog starts, which only the main thread may do.
/// The start goes through the main queue, so it runs between events and never inside an event
/// handler.
fn start_and_wait<F: std::future::Future + Send>(start: impl FnOnce() -> F + Send) -> F::Output {
    #[cfg(target_os = "macos")]
    let answer = dispatch2::run_on_main(move |_| start());
    #[cfg(not(target_os = "macos"))]
    let answer = start();
    pollster::block_on(answer)
}

/// What the system can show. Asked each time, since a missing program can be installed meanwhile.
mod system {
    #[cfg(not(target_os = "linux"))]
    pub(super) const fn has_file_dialog() -> bool {
        true
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) const fn has_message_dialog() -> bool {
        true
    }

    #[cfg(target_os = "linux")]
    pub(super) fn has_file_dialog() -> bool {
        has_message_dialog() || portal_has_file_dialog().is_ok()
    }

    /// The portal has no plain question, so `rfd` needs `zenity` for one.
    #[cfg(target_os = "linux")]
    pub(super) fn has_message_dialog() -> bool {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).any(|dir| dir.join("zenity").is_file())
    }

    /// Reads the version of the portal's file dialog, which is there only with a part that draws it.
    #[cfg(target_os = "linux")]
    fn portal_has_file_dialog() -> zbus::Result<()> {
        let bus = zbus::blocking::Connection::session()?;
        let portal = zbus::blocking::Proxy::new(
            &bus,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.FileChooser",
        )?;
        portal.get_property::<u32>("version").map(|_| ())
    }
}

#[cfg(test)]
mod tests;
