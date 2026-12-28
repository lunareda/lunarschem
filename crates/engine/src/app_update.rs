// SPDX-License-Identifier: GPL-3.0-or-later
//! App updates (`app.update.*`, ADR 0036).
//!
//! The engine has no network, so it only keeps the state of an update and
//! the requests for the host: a command leaves an [`UpdateRequest`], the
//! desktop host checks, downloads and installs on a worker thread
//! (`lunarschem-update`) and reports back here. The state belongs to the app,
//! not to one document, so every tab's session holds the same [`AppUpdates`]
//! handle. A host that does not install updates (the web app, the CLI) leaves
//! the handle unsupported, and a check says why.
//!
//! An AI assistant may check and read the status, but downloading,
//! installing, skipping and the automatic check stay with the user
//! (`is_assistant_allowed_command`).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde_json::{Value, json};

use crate::registry::CommandMeta;
use crate::{EngineError, Session};

/// This program's version.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How an update ends once downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateFinish {
    /// The files are replaced and the app starts again.
    Restart,
    /// The app quits and the system installer runs.
    RunInstaller,
    /// The system's package installer opens the package; the app stays.
    OpenInstaller,
    /// The user installs it from the release page.
    Manual,
}

/// A newer release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateOffer {
    pub version: String,
    pub date: Option<String>,
    /// Markdown release notes.
    pub notes: String,
    pub release_page: Option<String>,
    /// The installer's size in bytes, when there is one for this copy.
    pub size: Option<u64>,
    pub finish: UpdateFinish,
    /// Why this copy has to be updated by hand, when it does.
    pub manual_reason: Option<String>,
}

/// Where an update stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateStatus {
    #[default]
    Idle,
    /// `manual`: asked for by the user, who expects an answer either way.
    Checking {
        manual: bool,
    },
    UpToDate {
        manual: bool,
        latest: String,
    },
    Available {
        offer: UpdateOffer,
    },
    Downloading {
        offer: UpdateOffer,
        received: u64,
        total: u64,
    },
    /// Downloaded, checked and unpacked; waiting for the user to restart.
    Ready {
        offer: UpdateOffer,
    },
    /// Being swapped in; the app quits next.
    Installing {
        offer: UpdateOffer,
    },
    /// The package was handed to the system's installer.
    Handed {
        offer: UpdateOffer,
        opened: bool,
        command: String,
    },
    Failed {
        message: String,
        manual: bool,
        offer: Option<UpdateOffer>,
    },
    /// This program does not install updates.
    Unsupported {
        message: String,
    },
}

impl UpdateStatus {
    /// The release this status is about, if any.
    #[must_use]
    pub fn offer(&self) -> Option<&UpdateOffer> {
        match self {
            Self::Available { offer }
            | Self::Downloading { offer, .. }
            | Self::Ready { offer }
            | Self::Installing { offer }
            | Self::Handed { offer, .. } => Some(offer),
            Self::Failed { offer, .. } => offer.as_ref(),
            _ => None,
        }
    }

    fn busy(&self) -> bool {
        matches!(
            self,
            Self::Checking { .. } | Self::Downloading { .. } | Self::Installing { .. }
        )
    }
}

/// Work for the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateRequest {
    Check { manual: bool },
    Download,
    Cancel,
    Install,
}

/// What a check found, as the host reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckFound {
    UpToDate { latest: String },
    Available(UpdateOffer),
}

/// How a download ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadEnd {
    Ready,
    Cancelled,
    Failed(String),
}

/// How an install step ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallEnd {
    /// The app quits now.
    Quitting,
    /// The user kept the app open: the update stays ready.
    Postponed,
    /// The package went to the system's installer.
    Handed {
        opened: bool,
        command: String,
    },
    Failed(String),
}

#[derive(Debug)]
struct Shared {
    status: UpdateStatus,
    auto_check: bool,
    skipped: Option<String>,
    /// When the last check started (seconds since 1970), set by the host.
    last_checked: Option<u64>,
    /// How the last check since the start ended, as [`AppUpdates::last_answer`] tells it.
    last_answer: Option<Result<Option<String>, String>>,
    /// Why this program does not install updates; `None` when its host does.
    unsupported: Option<String>,
    requests: Vec<UpdateRequest>,
}

/// The app's update state, shared by every tab's session and the host.
#[derive(Clone, Debug)]
pub struct AppUpdates(Arc<Mutex<Shared>>);

impl Default for AppUpdates {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Shared {
            status: UpdateStatus::Idle,
            auto_check: true,
            skipped: None,
            last_checked: None,
            last_answer: None,
            unsupported: Some("This program does not install updates.".to_owned()),
            requests: Vec::new(),
        })))
    }
}

impl AppUpdates {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Both handles share one state.
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Say whether this program's host installs updates, and if not, why.
    pub fn set_unsupported(&self, reason: Option<String>) {
        self.lock().unsupported = reason;
    }

    #[must_use]
    pub fn supported(&self) -> bool {
        self.lock().unsupported.is_none()
    }

    #[must_use]
    pub fn status(&self) -> UpdateStatus {
        self.lock().status.clone()
    }

    #[must_use]
    pub fn auto_check(&self) -> bool {
        self.lock().auto_check
    }

    pub fn set_auto_check(&self, enabled: bool) {
        self.lock().auto_check = enabled;
    }

    /// The version the user chose to skip.
    #[must_use]
    pub fn skipped(&self) -> Option<String> {
        self.lock().skipped.clone()
    }

    pub fn set_skipped(&self, version: Option<String>) {
        self.lock().skipped = version;
    }

    /// When the last check started, in seconds since 1970.
    #[must_use]
    pub fn last_checked(&self) -> Option<u64> {
        self.lock().last_checked
    }

    pub fn set_last_checked(&self, unix: Option<u64>) {
        self.lock().last_checked = unix;
    }

    /// How the last check since the start ended: the newer version, if there is one, or why it failed. It
    /// outlives the notice that said it.
    #[must_use]
    pub fn last_answer(&self) -> Option<Result<Option<String>, String>> {
        self.lock().last_answer.clone()
    }

    /// The requests left since the last call, oldest first.
    #[must_use]
    pub fn take_requests(&self) -> Vec<UpdateRequest> {
        std::mem::take(&mut self.lock().requests)
    }

    /// Start a check, unless one is under way or something is being
    /// downloaded or installed. Returns whether a check was asked for.
    pub fn request_check(&self, manual: bool) -> bool {
        let mut shared = self.lock();
        if let Some(message) = shared.unsupported.clone() {
            if manual {
                shared.status = UpdateStatus::Unsupported { message };
            }
            return false;
        }
        let keep = shared.status.busy()
            || (!manual
                && matches!(
                    shared.status,
                    UpdateStatus::Ready { .. } | UpdateStatus::Handed { .. }
                ));
        if keep {
            return false;
        }
        shared.status = UpdateStatus::Checking { manual };
        shared.requests.push(UpdateRequest::Check { manual });
        true
    }

    /// Record what a check found. A skipped version is only offered when the
    /// user asked; an automatic check that fails says nothing.
    pub fn check_finished(&self, result: Result<CheckFound, String>) {
        let mut shared = self.lock();
        let manual = matches!(shared.status, UpdateStatus::Checking { manual: true });
        shared.last_answer = Some(match &result {
            Ok(CheckFound::UpToDate { .. }) => Ok(None),
            Ok(CheckFound::Available(offer)) => Ok(Some(offer.version.clone())),
            Err(message) => Err(message.clone()),
        });
        shared.status = match result {
            Ok(CheckFound::UpToDate { latest }) => UpdateStatus::UpToDate { manual, latest },
            Ok(CheckFound::Available(offer)) => {
                if !manual && shared.skipped.as_deref() == Some(offer.version.as_str()) {
                    UpdateStatus::Idle
                } else {
                    UpdateStatus::Available { offer }
                }
            }
            Err(message) if manual => UpdateStatus::Failed {
                message,
                manual,
                offer: None,
            },
            Err(_) => UpdateStatus::Idle,
        };
    }

    /// Bytes received so far.
    pub fn set_progress(&self, received: u64, total: u64) {
        if let UpdateStatus::Downloading {
            received: r,
            total: t,
            ..
        } = &mut self.lock().status
        {
            *r = received;
            *t = total;
        }
    }

    pub fn download_finished(&self, end: DownloadEnd) {
        let mut shared = self.lock();
        let UpdateStatus::Downloading { offer, .. } = &shared.status else {
            return;
        };
        let offer = offer.clone();
        shared.status = match end {
            DownloadEnd::Ready => UpdateStatus::Ready { offer },
            DownloadEnd::Cancelled => UpdateStatus::Available { offer },
            DownloadEnd::Failed(message) => UpdateStatus::Failed {
                message,
                manual: true,
                offer: Some(offer),
            },
        };
    }

    pub fn install_finished(&self, end: InstallEnd) {
        let mut shared = self.lock();
        let UpdateStatus::Installing { offer } = &shared.status else {
            return;
        };
        let offer = offer.clone();
        shared.status = match end {
            InstallEnd::Quitting => UpdateStatus::Installing { offer },
            InstallEnd::Postponed => UpdateStatus::Ready { offer },
            InstallEnd::Handed { opened, command } => UpdateStatus::Handed {
                offer,
                opened,
                command,
            },
            InstallEnd::Failed(message) => UpdateStatus::Failed {
                message,
                manual: true,
                offer: Some(offer),
            },
        };
    }

    /// Forget a finished check or a failure, as when its notice is closed.
    pub fn dismiss(&self) {
        let mut shared = self.lock();
        if matches!(
            shared.status,
            UpdateStatus::UpToDate { .. }
                | UpdateStatus::Failed { .. }
                | UpdateStatus::Unsupported { .. }
                | UpdateStatus::Handed { .. }
        ) {
            shared.status = UpdateStatus::Idle;
        }
    }
}

/// Command metadata for `app.update.*`.
pub(crate) fn catalog() -> Vec<CommandMeta> {
    let none = || json!({ "type": "object", "properties": {} });
    let meta = |id, label, params_schema| CommandMeta {
        id,
        label,
        category: "app",
        mutates_document: false,
        params_schema,
    };
    vec![
        meta("app.update.check", "Check for Updates", none()),
        meta("app.update.status", "Update Status", none()),
        meta("app.update.download", "Download Update", none()),
        meta("app.update.cancel", "Cancel Update Download", none()),
        meta("app.update.install", "Install Update and Restart", none()),
        meta("app.update.skip", "Skip This Update", none()),
        meta(
            "app.update.auto_check",
            "Check for Updates Automatically",
            json!({
                "type": "object",
                "properties": { "enabled": { "type": "boolean" } },
                "required": ["enabled"],
            }),
        ),
    ]
}

impl Session {
    /// Share the app's update state with this session (every tab gets the
    /// same handle).
    pub fn set_app_updates(&mut self, updates: AppUpdates) {
        self.app_updates = updates;
    }

    #[must_use]
    pub fn app_updates(&self) -> &AppUpdates {
        &self.app_updates
    }

    pub(crate) fn execute_app_update(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let updates = self.app_updates.clone();
        let refuse = |what: &str| Err(EngineError::InvalidParams(format!("no update {what}")));
        match id {
            "app.update.check" => {
                updates.request_check(true);
            }
            "app.update.status" => {}
            "app.update.download" => {
                let mut shared = updates.lock();
                let UpdateStatus::Available { offer } = &shared.status else {
                    return refuse("to download");
                };
                if offer.finish == UpdateFinish::Manual {
                    return Err(EngineError::InvalidParams(
                        offer
                            .manual_reason
                            .clone()
                            .unwrap_or_else(|| "this update is installed by hand".to_owned()),
                    ));
                }
                let total = offer.size.unwrap_or(0);
                shared.status = UpdateStatus::Downloading {
                    offer: offer.clone(),
                    received: 0,
                    total,
                };
                shared.requests.push(UpdateRequest::Download);
            }
            "app.update.cancel" => {
                let mut shared = updates.lock();
                if !matches!(shared.status, UpdateStatus::Downloading { .. }) {
                    return refuse("download to cancel");
                }
                shared.requests.push(UpdateRequest::Cancel);
            }
            "app.update.install" => {
                let mut shared = updates.lock();
                let UpdateStatus::Ready { offer } = &shared.status else {
                    return refuse("is ready to install");
                };
                shared.status = UpdateStatus::Installing {
                    offer: offer.clone(),
                };
                shared.requests.push(UpdateRequest::Install);
            }
            "app.update.skip" => {
                let mut shared = updates.lock();
                let Some(version) = shared.status.offer().map(|o| o.version.clone()) else {
                    return refuse("to skip");
                };
                if shared.status.busy() {
                    return refuse("can be skipped while it is being downloaded");
                }
                shared.skipped = Some(version);
                shared.status = UpdateStatus::Idle;
            }
            "app.update.auto_check" => {
                let enabled = params
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`enabled` must be true or false".to_owned())
                    })?;
                updates.set_auto_check(enabled);
            }
            other => return Err(EngineError::UnknownCommand(other.to_owned())),
        }
        Ok(status_json(&updates))
    }

    pub(crate) fn is_app_update_enabled(&self, id: &str) -> bool {
        let updates = &self.app_updates;
        let status = updates.status();
        match id {
            "app.update.check" => !status.busy(),
            "app.update.download" => matches!(
                &status,
                UpdateStatus::Available { offer } if offer.finish != UpdateFinish::Manual
            ),
            "app.update.cancel" => matches!(status, UpdateStatus::Downloading { .. }),
            "app.update.install" => matches!(status, UpdateStatus::Ready { .. }),
            "app.update.skip" => status.offer().is_some() && !status.busy(),
            "app.update.status" | "app.update.auto_check" => true,
            _ => false,
        }
    }
}

fn status_json(updates: &AppUpdates) -> Value {
    let shared = updates.lock();
    let mut value = serde_json::to_value(&shared.status).unwrap_or(Value::Null);
    if let Some(map) = value.as_object_mut() {
        map.insert("current_version".to_owned(), CURRENT_VERSION.into());
        map.insert("auto_check".to_owned(), shared.auto_check.into());
        map.insert("skipped".to_owned(), json!(shared.skipped));
        map.insert("supported".to_owned(), shared.unsupported.is_none().into());
    }
    value
}

#[cfg(test)]
mod tests;
