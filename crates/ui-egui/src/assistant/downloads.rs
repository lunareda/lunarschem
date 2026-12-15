// SPDX-License-Identifier: GPL-3.0-or-later
//! Approval cards for model downloads an agent asked for (`model.fetch.*`,
//! engine `library/fetch.rs`; ADR 0031).
//!
//! The assistant, or a coding agent over MCP, can only *ask* for a download.
//! Each request shows here as a card with the site, the full address and the
//! agent's reason. Only a press on Allow fetches anything; a site that is not
//! on the user's list of model sources is added only with "Allow and add site".
//! A chat turn that asked for a download waits until every card is answered
//! (`AssistantSession::resume_after_downloads`).

use egui::RichText;
use ferroschem_engine::HostRequest;
use ferroschem_engine::library::fetch::{
    DEFAULT_MODEL_SOURCES, DownloadState, DownloadedModel, ModelDownload,
};
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::style::theme::UiTheme;
use crate::style::typography::section_heading;

/// What the web app answers when it cannot fetch an allowed download itself.
pub const MODEL_DOWNLOAD_NEEDS_DESKTOP: &str = "this browser cannot fetch files from other \
    sites; download the model in your browser and drop the file in, or use the desktop app";

enum CardAction {
    Allow { id: u64, add_source: bool },
    Refuse { id: u64 },
}

impl FerroSchemUi {
    /// Take the engine's request to fetch an approved download and hand the
    /// job to the app. Called for each [`HostRequest::ModelFetch`].
    pub(crate) fn start_model_download(&mut self, request: HostRequest) {
        let HostRequest::ModelFetch { id } = request else {
            return;
        };
        if let Some(job) = self.session.start_model_download(id) {
            self.platform_requests
                .push(PlatformRequest::ModelFetch { job: Box::new(job) });
        }
    }

    /// The app's answer to [`PlatformRequest::ModelFetch`]: the file is in
    /// quarantine, or the download failed with the given reason.
    pub fn deliver_model_download(&mut self, id: u64, result: Result<DownloadedModel, String>) {
        if let Err(reason) = &result {
            self.report_error(format!("Model download failed: {reason}"));
        }
        self.session.finish_model_download(id, result);
    }

    /// Give the engine the source list saved in Preferences > AI.
    pub(crate) fn apply_model_sources(&mut self) {
        let sources = self
            .assistant
            .settings
            .model_sources
            .clone()
            .unwrap_or_else(|| {
                DEFAULT_MODEL_SOURCES
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect()
            });
        if let Err(err) = self
            .session
            .execute("model.sources.set", &json!({ "sources": sources }))
        {
            self.report_error(format!("The saved model sources could not be used: {err}"));
        }
    }

    /// Set the source list from the Preferences editor and keep it for the next launch.
    ///
    /// # Errors
    /// Says which entry is not a site, and leaves the list as it was.
    pub(crate) fn set_model_sources(&mut self, entries: &[String]) -> Result<(), String> {
        self.session
            .execute("model.sources.set", &json!({ "sources": entries }))
            .map_err(|e| e.to_string())?;
        self.remember_model_sources();
        Ok(())
    }

    /// Save the engine's current source list in the AI settings.
    fn remember_model_sources(&mut self) {
        let current: Vec<String> = self
            .session
            .model_sources()
            .iter()
            .map(ToString::to_string)
            .collect();
        let defaults: Vec<String> = DEFAULT_MODEL_SOURCES
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        self.assistant.settings.model_sources = (current != defaults).then_some(current);
    }

    fn answer_model_download(&mut self, action: CardAction) {
        let outcome = match action {
            CardAction::Allow { id, add_source } => self.session.execute(
                "model.fetch.approve",
                &json!({ "id": id, "add_source": add_source }),
            ),
            CardAction::Refuse { id } => self
                .session
                .execute("model.fetch.reject", &json!({ "id": id })),
        };
        match outcome {
            Ok(_) => self.remember_model_sources(),
            Err(err) => self.report_error(err.to_string()),
        }
    }
}

/// Cards for downloads waiting on the user, and a line for each one under way.
pub(crate) fn show_model_downloads(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let shown: Vec<ModelDownload> = ui_state
        .session
        .model_downloads()
        .iter()
        .filter(|d| d.state.is_pending())
        .cloned()
        .collect();
    if shown.is_empty() {
        return;
    }
    ui.label(section_heading("Model downloads", theme));
    layout.register("ai.model_downloads");
    let mut action = None;
    for download in &shown {
        if download.state == DownloadState::AwaitingApproval {
            if let Some(chosen) = approval_card(ui, download, theme, layout) {
                action = Some(chosen);
            }
        } else {
            ui.label(
                RichText::new(format!("Downloading from {}…", download.host))
                    .small()
                    .color(theme.info),
            );
        }
    }
    ui.separator();
    if let Some(action) = action {
        ui_state.answer_model_download(action);
    }
}

fn approval_card(
    ui: &mut egui::Ui,
    download: &ModelDownload,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> Option<CardAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(theme.surface_elevated)
        .stroke(egui::Stroke::new(1.0_f32, theme.warning))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("Download a model file from {}?", download.host)).strong(),
            );
            layout.register(format!("ai.model_download.card.{}", download.id));
            // The whole address, as plain text, so the user sees exactly what is fetched.
            ui.label(
                RichText::new(&download.url)
                    .small()
                    .monospace()
                    .color(theme.text_primary),
            );
            if !download.reason.is_empty() {
                ui.label(
                    RichText::new(format!("Reason given: {}", download.reason))
                        .small()
                        .color(theme.text_muted),
                );
            }
            if !download.listed {
                ui.label(
                    RichText::new(
                        "This site is not on your list of model sources. Allowing adds it, \
                         and later downloads from it still ask first.",
                    )
                    .small()
                    .color(theme.warning),
                );
            }
            ui.label(
                RichText::new(
                    "The file is kept apart and checked before it can be used. \
                     Only text model files and zip archives are accepted.",
                )
                .small()
                .color(theme.text_muted),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let label = if download.listed {
                    "Allow"
                } else {
                    "Allow and add site"
                };
                let allow = ui.button(label);
                if allow.clicked() {
                    action = Some(CardAction::Allow {
                        id: download.id,
                        add_source: !download.listed,
                    });
                }
                layout.register_rect(
                    format!("ai.model_download.allow.{}", download.id),
                    allow.rect,
                );
                let refuse = ui.button("Refuse");
                if refuse.clicked() {
                    action = Some(CardAction::Refuse { id: download.id });
                }
                layout.register_rect(
                    format!("ai.model_download.refuse.{}", download.id),
                    refuse.rect,
                );
            });
        });
    ui.add_space(6.0);
    action
}
