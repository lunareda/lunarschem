// SPDX-License-Identifier: GPL-3.0-or-later
//! "Local AI tools" block of the Assistant settings: find model runners on
//! this machine and point the assistant at one with a click.
//!
//! Nothing is looked for until the user presses **Detect**, because in the
//! browser a request to `127.0.0.1` can make the browser ask for permission.
//! The look-up itself runs on the host ([`PlatformRequest::AssistantDetectLocal`]);
//! this file only keeps the result and draws it.

use std::collections::BTreeMap;

use egui::RichText;
use ferroschem_assistant::local::{AssistantFound, LocalDetection, RunnerState, RunnerStatus};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::select::Select;
use crate::style::theme::UiTheme;
use crate::style::typography::section_heading;

/// What the last look-up for local tools found.
#[derive(Debug, Default)]
pub struct LocalToolsUiState {
    pub(crate) pending_request_id: Option<u64>,
    pub detection: Option<LocalDetection>,
    pub error: Option<String>,
    /// Model picked in each ready runner's list, by runner id.
    pub(crate) picked_model: BTreeMap<String, String>,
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

    /// Deliver the result of an earlier [`PlatformRequest::AssistantDetectLocal`].
    /// A result for any other request id is ignored.
    pub fn handle_local_detection(
        &mut self,
        request_id: u64,
        result: Result<LocalDetection, String>,
    ) {
        let local = &mut self.assistant.local;
        if local.pending_request_id != Some(request_id) {
            return;
        }
        local.pending_request_id = None;
        match result {
            Ok(detection) => {
                local.picked_model.retain(|id, model| {
                    detection
                        .ready_runners()
                        .any(|r| &r.id == id && r.models.iter().any(|m| &m.id == model))
                });
                for runner in detection.ready_runners() {
                    if let Some(first) = runner.models.iter().find(|m| !m.online) {
                        local
                            .picked_model
                            .entry(runner.id.clone())
                            .or_insert_with(|| first.id.clone());
                    }
                }
                local.detection = Some(detection);
            }
            Err(err) => local.error = Some(err),
        }
    }

    /// Point the assistant at `model` on the found runner `runner_id`, with no
    /// API key. Returns `false` when that runner or model was not found.
    pub fn use_local_runner(&mut self, runner_id: &str, model: &str) -> bool {
        let Some(runner) = self
            .assistant
            .local
            .detection
            .as_ref()
            .and_then(|d| d.ready_runners().find(|r| r.id == runner_id))
        else {
            return false;
        };
        let Some(found) = runner.models.iter().find(|m| m.id == model) else {
            return false;
        };
        let config = runner.config_for(model, &self.assistant.session.config);
        let note = if found.online {
            format!("Using {model} through {} (runs online)", runner.name)
        } else {
            format!("Using {model} on {} (on this computer)", runner.name)
        };
        self.assistant.session.config = config;
        self.assistant.last_error = None;
        self.assistant.status_note = Some(note);
        self.ensure_assistant_secret_requested();
        true
    }
}

/// Draw the "Local AI tools" block inside the settings section.
pub(crate) fn show_local_tools_section(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(section_heading("Local AI tools", theme));
    ui.horizontal_wrapped(|ui| {
        let busy = ui_state.assistant.local.pending_request_id.is_some();
        let label = if busy { "Looking..." } else { "Detect" };
        if ui
            .add_enabled(!busy, egui::Button::new(label))
            .on_hover_text("Look for model runners and coding assistants on this computer")
            .clicked()
        {
            ui_state.detect_local_ai_tools();
        }
        layout.register("ai.settings.detect_local");
        ui.label(
            RichText::new("Nothing is started or installed.")
                .small()
                .color(theme.text_muted),
        );
    });

    if let Some(err) = ui_state.assistant.local.error.clone() {
        ui.label(RichText::new(err).small().color(theme.danger));
    }
    let Some(detection) = ui_state.assistant.local.detection.clone() else {
        return;
    };
    let mut chosen: Option<(String, String)> = None;
    for runner in &detection.runners {
        if runner.status == RunnerStatus::NotFound {
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&runner.name).strong());
            ui.label(
                RichText::new(runner_status_text(runner))
                    .small()
                    .color(runner_status_colour(runner, theme)),
            );
            if runner.status == RunnerStatus::Ready
                && let Some(pick) = show_model_select(ui_state, ui, runner)
            {
                chosen = Some((runner.id.clone(), pick));
            }
        });
    }
    if let Some((runner_id, model)) = chosen {
        ui_state.use_local_runner(&runner_id, &model);
    }
    if detection
        .runners
        .iter()
        .all(|r| r.status == RunnerStatus::NotFound)
    {
        ui.label(
            RichText::new("No model runner found on this computer.")
                .small()
                .color(theme.text_muted),
        );
    }
    let can_start = ui_state.assistant.agent.supported;
    let mut start: Option<String> = None;
    for assistant in &detection.assistants {
        let (text, colour) = match &assistant.found {
            AssistantFound::Ready { .. } => ("found", theme.success),
            AssistantFound::NeedsAdapter { .. } => ("needs its connector", theme.warning),
            AssistantFound::NotFound => continue,
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&assistant.name).strong());
            ui.label(RichText::new(text).small().color(colour));
            ui.label(
                RichText::new(format!("coding assistant, {}", assistant.runs.label()))
                    .small()
                    .color(theme.text_muted),
            );
            if can_start && matches!(assistant.found, AssistantFound::Ready { .. }) {
                let open = ui_state
                    .assistant
                    .agent
                    .session
                    .as_ref()
                    .is_some_and(|s| s.assistant_id == assistant.id && s.ended.is_none());
                let label = if open { "Open" } else { "Start" };
                if ui
                    .add_enabled(!open, egui::Button::new(label))
                    .on_hover_text("Talk to it in this panel. Its edits wait for your review.")
                    .clicked()
                {
                    start = Some(assistant.id.clone());
                }
                layout.register(format!("ai.settings.agent_start.{}", assistant.id));
            }
        });
        if let AssistantFound::NeedsAdapter { install_hint } = &assistant.found
            && !install_hint.is_empty()
        {
            ui.label(
                RichText::new(format!("To connect it: {install_hint}"))
                    .small()
                    .color(theme.text_muted),
            );
        }
    }
    if can_start
        && detection
            .assistants
            .iter()
            .any(|a| matches!(a.found, AssistantFound::Ready { .. }))
    {
        ui.label(
            RichText::new(
                "A coding assistant runs with your rights. Its edits to this schematic wait for your review, but it can also use its own tools on your files.",
            )
            .small()
            .color(theme.text_muted),
        );
    }
    if let Some(id) = start {
        ui_state.start_coding_assistant(&id);
    }
}

/// Model list and **Use** button for a ready runner. Returns the model to use
/// when the button was pressed.
fn show_model_select(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    runner: &RunnerState,
) -> Option<String> {
    let picked = ui_state
        .assistant
        .local
        .picked_model
        .entry(runner.id.clone())
        .or_default();
    Select::new(("ai_local_model", runner.id.as_str()), picked)
        .options(runner.models.iter().map(|m| {
            let label = if m.online {
                format!("{} (online)", m.id)
            } else {
                m.id.clone()
            };
            (m.id.clone(), label)
        }))
        .fallback_text("Pick a model")
        .width(160.0)
        .show(ui);
    let pick = picked.clone();
    let in_use = ui_state.assistant.session.config.endpoint_url == runner.endpoint
        && ui_state.assistant.session.config.model == pick;
    let label = if in_use { "In use" } else { "Use" };
    ui.add_enabled(!pick.is_empty() && !in_use, egui::Button::new(label))
        .clicked()
        .then_some(pick)
}

fn runner_status_text(runner: &RunnerState) -> String {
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

fn runner_status_colour(runner: &RunnerState, theme: &UiTheme) -> egui::Color32 {
    match runner.status {
        RunnerStatus::Ready => theme.success,
        RunnerStatus::NoModels | RunnerStatus::NeedsKey | RunnerStatus::NotRunning => theme.warning,
        RunnerStatus::Unrecognized | RunnerStatus::NotFound => theme.text_muted,
    }
}
