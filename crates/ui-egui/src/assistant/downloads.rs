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
//!
//! A finished download shows what the engine's check found (models, license,
//! whether ngspice can read it) and an Import button that opens the Import
//! Model File dialog on it, so the user tests and imports it there.

use egui::RichText;
use ferroschem_engine::HostRequest;
use ferroschem_engine::library::fetch::{
    DownloadState, FetchedModel, ModelDownload, default_model_source_entries,
};
use serde_json::{Value, json};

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
    Import { id: u64 },
    Dismiss { id: u64 },
}

/// The built-in source list, as the engine reads it.
fn default_sources() -> Vec<String> {
    default_model_source_entries()
        .into_iter()
        .map(str::to_owned)
        .collect()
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

    /// The app's answer to [`PlatformRequest::ModelFetch`]: the file (saved in
    /// quarantine on desktop) and its bytes, or why the download failed.
    pub fn deliver_model_download(&mut self, id: u64, result: Result<FetchedModel, String>) {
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
            .unwrap_or_else(default_sources);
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
        self.assistant.settings.model_sources = (current != default_sources()).then_some(current);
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
            CardAction::Import { id } => {
                self.import_model_download(id);
                return;
            }
            CardAction::Dismiss { id } => {
                self.assistant.dismissed_model_downloads.insert(id);
                return;
            }
        };
        match outcome {
            Ok(_) => self.remember_model_sources(),
            Err(err) => self.report_error(err.to_string()),
        }
    }

    /// Open the Import Model File dialog on a finished download, recording
    /// where it came from.
    pub fn import_model_download(&mut self, id: u64) {
        let Some(download) = self
            .session
            .model_downloads()
            .iter()
            .find(|d| d.id == id)
            .cloned()
        else {
            return;
        };
        let DownloadState::Done(file) = &download.state else {
            return;
        };
        let Some(bytes) = self.session.model_download_content(id).map(<[u8]>::to_vec) else {
            self.report_error(format!(
                "The file of {} is no longer kept; ask for the download again",
                file.file_name
            ));
            return;
        };
        let source = json!({
            "url": download.url,
            "final_url": file.final_url,
            "requested_by": "assistant",
        });
        self.open_model_import(&file.file_name, bytes, None, Some(source));
        self.assistant.dismissed_model_downloads.insert(id);
    }
}

/// Cards for downloads waiting on the user, and a line for each one under way.
pub(crate) fn show_model_downloads(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let dismissed = &ui_state.assistant.dismissed_model_downloads;
    let shown: Vec<ModelDownload> = ui_state
        .session
        .model_downloads()
        .iter()
        .filter(|d| {
            d.state.is_pending()
                || (matches!(d.state, DownloadState::Done(_) | DownloadState::Failed(_))
                    && !dismissed.contains(&d.id))
        })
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
        } else if !download.state.is_pending() {
            if let Some(chosen) = result_card(ui, download, theme, layout) {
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

/// A finished or failed download: what the check found, with Import and Close.
fn result_card(
    ui: &mut egui::Ui,
    download: &ModelDownload,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> Option<CardAction> {
    let mut action = None;
    let failed = matches!(download.state, DownloadState::Failed(_));
    egui::Frame::NONE
        .fill(theme.surface_elevated)
        .stroke(egui::Stroke::new(
            1.0_f32,
            if failed {
                theme.danger
            } else {
                theme.border_subtle
            },
        ))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            layout.register(format!("ai.model_download.result.{}", download.id));
            match &download.state {
                DownloadState::Done(file) => {
                    ui.label(
                        RichText::new(format!(
                            "Downloaded {} from {}",
                            file.file_name, download.host
                        ))
                        .strong(),
                    );
                    let files = download
                        .summary
                        .as_ref()
                        .and_then(|s| s.get("files"))
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    for line in summary_lines(files) {
                        ui.label(RichText::new(line.text).small().color(if line.warn {
                            theme.warning
                        } else {
                            theme.text_muted
                        }));
                    }
                }
                DownloadState::Failed(error) => {
                    ui.label(
                        RichText::new(format!("The download from {} failed", download.host))
                            .strong(),
                    );
                    ui.label(RichText::new(error).small().color(theme.danger));
                }
                _ => {}
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if !failed {
                    let import = ui.button("Import…");
                    if import.clicked() {
                        action = Some(CardAction::Import { id: download.id });
                    }
                    layout.register_rect(
                        format!("ai.model_download.import.{}", download.id),
                        import.rect,
                    );
                }
                let close = ui.button("Close");
                if close.clicked() {
                    action = Some(CardAction::Dismiss { id: download.id });
                }
                layout.register_rect(
                    format!("ai.model_download.close.{}", download.id),
                    close.rect,
                );
            });
        });
    ui.add_space(6.0);
    action
}

/// One line of a finished download's card.
struct SummaryLine {
    text: String,
    warn: bool,
}

/// The check's findings in words, one line per file: license, models, and
/// what stops or slows using it.
fn summary_lines(files: &[Value]) -> Vec<SummaryLine> {
    let mut lines = Vec::new();
    for file in files {
        let name = file
            .get("file_name")
            .and_then(Value::as_str)
            .unwrap_or("file");
        if let Some(error) = file.get("error").and_then(Value::as_str) {
            lines.push(SummaryLine {
                text: format!("{name}: could not be read ({error})"),
                warn: true,
            });
            continue;
        }
        let count = file.get("entry_count").and_then(Value::as_u64).unwrap_or(0);
        let names: Vec<&str> = file
            .get("entries")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|e| e.get("name").and_then(Value::as_str))
            .take(4)
            .collect();
        let more = if count > 4 { ", …" } else { "" };
        lines.push(SummaryLine {
            text: format!("{name}: {count} model(s): {}{more}", names.join(", ")),
            warn: count == 0,
        });
        lines.push(license_line(file.get("license")));
        if file.get("encrypted").and_then(Value::as_bool) == Some(true) {
            lines.push(SummaryLine {
                text: "Encrypted: ngspice cannot read this file. Ask the maker for an \
                       unencrypted model."
                    .to_owned(),
                warn: true,
            });
        } else if file.get("usable").and_then(Value::as_bool) == Some(false) {
            lines.push(SummaryLine {
                text: "Holds lines FerroSchem refuses to run; the import shows which.".to_owned(),
                warn: true,
            });
        } else if file.get("needs_approval").and_then(Value::as_bool) == Some(true) {
            lines.push(SummaryLine {
                text: "Some lines need an approximate conversion, which you approve on import."
                    .to_owned(),
                warn: false,
            });
        }
    }
    lines
}

fn license_line(license: Option<&Value>) -> SummaryLine {
    let class = license.and_then(|l| l.get("class")).and_then(Value::as_str);
    match class {
        Some("open") => {
            let id = license
                .and_then(|l| l.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("open license");
            SummaryLine {
                text: format!("License: {id}. It may be shared and committed."),
                warn: false,
            }
        }
        Some("vendor_terms") => SummaryLine {
            text: "License: the maker's own terms. Use it on this computer; it stays out of \
                   git and is not shared."
                .to_owned(),
            warn: true,
        },
        _ => SummaryLine {
            text: "License: none found. It is treated like the maker's own terms and is \
                   not shared."
                .to_owned(),
            warn: true,
        },
    }
}
