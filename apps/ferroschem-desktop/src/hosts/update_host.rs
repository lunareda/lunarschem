// SPDX-License-Identifier: GPL-3.0-or-later
//! App updates on the desktop (ADR 0036): answers the engine's
//! `app.update.*` requests with `ferroschem-update`, and checks once a day by
//! itself while the user allows it.
//!
//! Checking, downloading and unpacking run on a worker thread; swapping the
//! files in is a few renames, done on the UI thread right before the app
//! quits, once the user has answered about unsaved work (ADR 0040).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ferroschem_engine::app_update::{
    AppUpdates, CURRENT_VERSION, CheckFound, DownloadEnd, InstallEnd, UpdateFinish, UpdateOffer,
    UpdateRequest,
};
use ferroschem_ui_egui::FerroSchemUi;
use ferroschem_update::{
    CheckOutcome, FinishAction, InstallOutcome, Offer, Prepared, UpdateConfig,
};

type Wake = Arc<Mutex<Box<dyn Fn() + Send + Sync>>>;

/// Wait this long after start-up before the automatic check, so it never
/// slows the start.
const STARTUP_DELAY: Duration = Duration::from_secs(20);
/// Check at most this often by itself.
const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

enum Done {
    Check(Result<CheckOutcome, String>),
    Download(Result<Prepared, String>),
}

pub(crate) struct DesktopUpdateHost {
    config: UpdateConfig,
    /// `<preferences folder>/updates`, one folder per version.
    downloads: Option<PathBuf>,
    started: Instant,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    /// The release the last check found.
    offer: Option<Offer>,
    /// The downloaded and unpacked update, waiting for Restart.
    prepared: Option<Prepared>,
    cancel: Arc<AtomicBool>,
    wake: Wake,
}

impl DesktopUpdateHost {
    /// Take over `ui`'s update requests and clear what an earlier update left.
    pub(crate) fn new(ui: &FerroSchemUi, prefs_path: Option<&Path>) -> Self {
        ui.app_updates().set_unsupported(None);
        let config = UpdateConfig::for_this_app(CURRENT_VERSION);
        let downloads = prefs_path
            .and_then(Path::parent)
            .map(|dir| dir.join("updates"));
        if let Some(dir) = downloads.clone() {
            let installation = config.installation.clone();
            let current = config.current.clone();
            thread::spawn(move || {
                ferroschem_update::cleanup_leftovers(&installation, &dir, &current);
            });
        }
        let (tx, rx) = mpsc::channel();
        Self {
            config,
            downloads,
            started: Instant::now(),
            tx,
            rx,
            offer: None,
            prepared: None,
            cancel: Arc::new(AtomicBool::new(false)),
            wake: Arc::new(Mutex::new(Box::new(|| {}))),
        }
    }

    pub(crate) fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Box::new(wake);
        }
    }

    /// When to look again for the daily check while the window is idle.
    pub(crate) fn next_wake(&self, ui: &FerroSchemUi) -> Option<Duration> {
        if !ui.app_updates().auto_check() {
            return None;
        }
        let waited = self.started.elapsed();
        Some(if waited < STARTUP_DELAY {
            STARTUP_DELAY.saturating_sub(waited)
        } else {
            Duration::from_secs(60 * 60)
        })
    }

    /// Start the daily check when due, answer requests and take finished
    /// work. Returns `true` when the app has to quit to finish an update: ask about
    /// unsaved work, then call [`Self::install`].
    pub(crate) fn poll(&mut self, ui: &FerroSchemUi, now_unix: u64) -> bool {
        let updates = ui.app_updates().clone();
        self.take_finished(&updates);
        if updates.auto_check() && self.started.elapsed() >= STARTUP_DELAY {
            let due = updates.last_checked().is_none_or(|last| {
                now_unix < last || now_unix.saturating_sub(last) >= CHECK_INTERVAL_SECS
            });
            if due && updates.request_check(false) {
                updates.set_last_checked(Some(now_unix));
            }
        }
        let mut quit = false;
        for request in updates.take_requests() {
            match request {
                UpdateRequest::Check { manual } => {
                    if manual {
                        updates.set_last_checked(Some(now_unix));
                    }
                    self.start_check();
                }
                UpdateRequest::Download => self.start_download(&updates),
                UpdateRequest::Cancel => self.cancel.store(true, Ordering::Relaxed),
                UpdateRequest::Install if self.installs_after_quitting() => quit = true,
                UpdateRequest::Install => {
                    self.install(&updates);
                }
            }
        }
        quit
    }

    fn take_finished(&mut self, updates: &AppUpdates) {
        while let Ok(done) = self.rx.try_recv() {
            match done {
                Done::Check(Ok(CheckOutcome::UpToDate { latest })) => {
                    self.offer = None;
                    updates.check_finished(Ok(CheckFound::UpToDate {
                        latest: latest.to_string(),
                    }));
                }
                Done::Check(Ok(CheckOutcome::Available(offer))) => {
                    let shown = self.describe(&offer);
                    self.offer = Some(*offer);
                    updates.check_finished(Ok(CheckFound::Available(shown)));
                }
                Done::Check(Err(message)) => updates.check_finished(Err(message)),
                Done::Download(result) => {
                    let cancelled = self.cancel.swap(false, Ordering::Relaxed);
                    let end = match result {
                        Ok(prepared) => {
                            self.prepared = Some(prepared);
                            DownloadEnd::Ready
                        }
                        Err(_) if cancelled => DownloadEnd::Cancelled,
                        Err(message) => DownloadEnd::Failed(message),
                    };
                    updates.download_finished(end);
                }
            }
        }
    }

    /// The offer as the UI shows it.
    fn describe(&self, offer: &Offer) -> UpdateOffer {
        let finish = if offer.manual_reason.is_some() {
            UpdateFinish::Manual
        } else {
            match self.config.installation.finish_action() {
                FinishAction::Restart => UpdateFinish::Restart,
                FinishAction::RunInstaller => UpdateFinish::RunInstaller,
                FinishAction::OpenInstaller => UpdateFinish::OpenInstaller,
                FinishAction::Manual => UpdateFinish::Manual,
            }
        };
        UpdateOffer {
            version: offer.version.to_string(),
            date: offer.manifest.date.clone(),
            notes: offer.manifest.notes.clone(),
            release_page: offer.manifest.release_page.clone(),
            size: offer.file.as_ref().map(|f| f.size),
            finish,
            manual_reason: offer.manual_reason.clone(),
        }
    }

    fn send_when_done(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let _ = tx.send(work());
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    fn start_check(&self) {
        let config = self.config.clone();
        self.send_when_done(move || Done::Check(ferroschem_update::check(&config)));
    }

    fn start_download(&mut self, updates: &AppUpdates) {
        let Some((offer, file)) = self
            .offer
            .as_ref()
            .and_then(|o| o.file.clone().map(|f| (o.clone(), f)))
        else {
            updates.download_finished(DownloadEnd::Failed(
                "check for updates again first".to_owned(),
            ));
            return;
        };
        let Some(dir) = self
            .downloads
            .as_ref()
            .map(|d| d.join(offer.version.to_string()))
        else {
            updates.download_finished(DownloadEnd::Failed(
                "no folder for downloads was found on this computer".to_owned(),
            ));
            return;
        };
        self.prepared = None;
        self.cancel.store(false, Ordering::Relaxed);
        let config = self.config.clone();
        let cancel = Arc::clone(&self.cancel);
        let progress_updates = updates.clone();
        let wake = Arc::clone(&self.wake);
        self.send_when_done(move || {
            let progress = move |received: u64, total: u64| {
                progress_updates.set_progress(received, total);
                if let Ok(cb) = wake.lock() {
                    cb();
                }
            };
            let result = ferroschem_update::download(&config, &file, &dir, &progress, &cancel)
                .and_then(|downloaded| {
                    ferroschem_update::prepare(&config.installation, &downloaded)
                });
            Done::Download(result)
        });
    }

    /// Whether an update is ready that this app has to quit for.
    fn installs_after_quitting(&self) -> bool {
        self.prepared.is_some()
            && matches!(
                self.config.installation.finish_action(),
                FinishAction::Restart | FinishAction::RunInstaller
            )
    }

    /// Swap the update in. Returns `true` when the app must quit now.
    pub(crate) fn install(&mut self, updates: &AppUpdates) -> bool {
        let Some(prepared) = self.prepared.as_ref() else {
            updates.install_finished(InstallEnd::Failed(
                "the update is no longer ready; download it again".to_owned(),
            ));
            return false;
        };
        match ferroschem_update::install(prepared, std::process::id()) {
            Ok(InstallOutcome::Restarting | InstallOutcome::InstallerRunning) => {
                updates.install_finished(InstallEnd::Quitting);
                true
            }
            Ok(InstallOutcome::InstallerOpened { opened, command }) => {
                updates.install_finished(InstallEnd::Handed { opened, command });
                false
            }
            Err(message) => {
                self.prepared = None;
                updates.install_finished(InstallEnd::Failed(message));
                false
            }
        }
    }
}
