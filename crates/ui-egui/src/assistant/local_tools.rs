// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding local AI tools: model runners and coding assistants on this machine.
//! What is found joins the provider list in Preferences > AI.
//!
//! Nothing is looked for until the user presses **Detect**, because in the
//! browser a request to `127.0.0.1` can make the browser ask for permission.
//! The one exception: a runner the user already added and picked for chat,
//! whose model list is empty, is looked at once per launch when the chat
//! panel shows it, so its models appear without a trip to Preferences.
//! The look-up itself runs on the host ([`PlatformRequest::AssistantDetectLocal`]);
//! this file only keeps the result and draws it.

use ferroschem_assistant::AiProviderKind;
use ferroschem_assistant::local::{AssistantFound, LocalDetection, RunnerState, RunnerStatus};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::style::theme::UiTheme;

/// What the last look-up for local tools found.
#[derive(Debug, Default)]
pub struct LocalToolsUiState {
    pub(crate) pending_request_id: Option<u64>,
    pub detection: Option<LocalDetection>,
    pub error: Option<String>,
    /// The chat panel already looked once for the active runner's models.
    pub(crate) looked_for_models: bool,
}

impl FerroSchemUi {
    /// Ask the host to look for local model runners and coding assistants.
    /// Returns the request id, or `None` while a look-up is already running.
    pub fn detect_local_ai_tools(&mut self) -> Option<u64> {
        if !self.show_ai_features || self.assistant.local.pending_request_id.is_some() {
            return None;
        }
        let request_id = self.assistant.allocate_request_id();
        self.assistant.local.pending_request_id = Some(request_id);
        self.assistant.local.error = None;
        self.platform_requests
            .push(PlatformRequest::AssistantDetectLocal { request_id });
        Some(request_id)
    }

    /// When the active chat provider is a local runner with no models (an
    /// empty list saved from an earlier launch, or one that asked for its key),
    /// look for them once, as **Detect** would. Called by the chat panel.
    pub fn ensure_runner_models_requested(&mut self) {
        let local = &self.assistant.local;
        if local.looked_for_models
            || local.detection.is_some()
            || local.pending_request_id.is_some()
        {
            return;
        }
        let empty_runner = self.assistant.settings.active_provider().is_some_and(|p| {
            matches!(p.kind, AiProviderKind::LocalRunner { .. }) && p.model_choices().is_empty()
        });
        if empty_runner && self.detect_local_ai_tools().is_some() {
            self.assistant.local.looked_for_models = true;
        }
    }

    /// Deliver the result of an earlier [`PlatformRequest::AssistantDetectLocal`].
    /// A result for any other request id is ignored.
    pub fn handle_local_detection(
        &mut self,
        request_id: u64,
        result: Result<LocalDetection, String>,
    ) {
        if self.assistant.local.pending_request_id != Some(request_id) {
            return;
        }
        self.assistant.local.pending_request_id = None;
        match result {
            Ok(detection) => {
                let active_before = self.assistant.settings.active.clone();
                self.assistant.settings.merge_detection(&detection);
                self.assistant.local.detection = Some(detection);
                if self.assistant.settings.active != active_before {
                    self.apply_active_ai_provider();
                }
            }
            Err(err) => self.assistant.local.error = Some(err),
        }
    }

    /// One line on the last look-up, shown next to the Detect button.
    #[must_use]
    pub fn local_detection_summary(&self) -> String {
        let local = &self.assistant.local;
        if local.pending_request_id.is_some() {
            return "Looking on this computer...".to_owned();
        }
        if local.error.is_some() {
            return "The last look failed.".to_owned();
        }
        let Some(detection) = local.detection.as_ref() else {
            return "Looks for model runners and coding assistants. Nothing is started or installed."
                .to_owned();
        };
        let runners = detection
            .runners
            .iter()
            .filter(|r| r.status != RunnerStatus::NotFound)
            .count();
        let assistants = detection
            .assistants
            .iter()
            .filter(|a| !matches!(a.found, AssistantFound::NotFound))
            .count();
        match (runners, assistants) {
            (0, 0) => "Found nothing on this computer.".to_owned(),
            (r, a) => format!(
                "Found {} and {}. Nothing was started or installed.",
                count_words(r, "model runner"),
                count_words(a, "coding assistant")
            ),
        }
    }
}

fn count_words(count: usize, noun: &str) -> String {
    match count {
        0 => format!("no {noun}"),
        1 => format!("1 {noun}"),
        n => format!("{n} {noun}s"),
    }
}

pub(crate) fn runner_status_text(runner: &RunnerState) -> String {
    match runner.status {
        RunnerStatus::Ready => {
            let count = runner.models.len();
            if count == 1 {
                "running, 1 model".to_owned()
            } else {
                format!("running, {count} models")
            }
        }
        RunnerStatus::NoModels => "running, but no model is downloaded".to_owned(),
        RunnerStatus::NeedsKey => "running, but asks for its own API key".to_owned(),
        RunnerStatus::Unrecognized => {
            "installed, but another program answers on its port".to_owned()
        }
        RunnerStatus::NotRunning => match &runner.start_hint {
            Some(hint) => format!("installed, not running. {hint}"),
            None => "installed, not running".to_owned(),
        },
        RunnerStatus::NotFound => "not found".to_owned(),
    }
}

pub(crate) fn runner_status_colour(runner: &RunnerState, theme: &UiTheme) -> egui::Color32 {
    match runner.status {
        RunnerStatus::Ready => theme.success,
        RunnerStatus::NoModels | RunnerStatus::NeedsKey | RunnerStatus::NotRunning => theme.warning,
        RunnerStatus::Unrecognized | RunnerStatus::NotFound => theme.text_muted,
    }
}
