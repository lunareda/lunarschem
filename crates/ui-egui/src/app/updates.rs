// SPDX-License-Identifier: GPL-3.0-or-later
//! App updates in the UI (ADR 0036): the one update state that every tab's
//! session shares, and what the update notice remembers.

use lunarschem_engine::app_update::{AppUpdates, UpdateStatus};
use serde_json::json;

use crate::app::LunarSchemUi;
use crate::components::toast::Severity;

/// What the update notice remembers between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct UpdateNoticeState {
    /// The notice the user put away with Later (`state:version`), shown again
    /// only when the state or the version changes.
    pub(crate) hidden: Option<String>,
    /// The release notes are unfolded.
    pub(crate) notes_open: bool,
}

/// The key [`UpdateNoticeState::hidden`] compares with.
pub(crate) fn notice_key(status: &UpdateStatus) -> String {
    let state = match status {
        UpdateStatus::Available { .. } => "available",
        UpdateStatus::Ready { .. } => "ready",
        UpdateStatus::Failed { .. } => "failed",
        UpdateStatus::Handed { .. } => "handed",
        _ => "other",
    };
    let version = status.offer().map_or("", |o| o.version.as_str());
    format!("{state}:{version}")
}

impl LunarSchemUi {
    /// The app's update state. The desktop host answers its requests; a host
    /// that does not install updates leaves it unsupported, with its reason.
    #[must_use]
    pub fn app_updates(&self) -> &AppUpdates {
        &self.updates
    }

    /// Give the active tab's session the app's update state, so commands
    /// from any tab, an agent or a script see the same update.
    pub(crate) fn share_app_updates(&mut self) {
        if !self.session.app_updates().same(&self.updates) {
            self.session.set_app_updates(self.updates.clone());
        }
    }

    /// Help > Check for Updates: ask the host, and show the answer even if
    /// an earlier notice was put away.
    pub fn check_for_updates(&mut self) {
        self.update_notice.hidden = None;
        self.run_update_command("app.update.check", &json!({}));
    }

    /// Run an `app.update.*` command, reporting a refusal as a message.
    pub(crate) fn run_update_command(&mut self, id: &str, params: &serde_json::Value) {
        self.share_app_updates();
        if let Err(err) = self.session.execute(id, params) {
            self.toasts.push(Severity::Warning, err.to_string());
        }
    }
}
