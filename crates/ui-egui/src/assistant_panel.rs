// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in BYOA AI Assistant floating panel (ADR 0007).
//!
//! Strictly gated by [`FerroSchemUi::show_ai_features`]: when `false`, no widgets,
//! controls, HTTP requests, or secret lookups are rendered or emitted.
//!
//! All network I/O and secret storage stay platform-agnostic via [`PlatformRequest`],
//! keeping `L4 ferroschem-ui-egui` 100% `wasm32`-clean and headlessly testable while
//! embedding `L3 ferroschem-assistant`'s Sans-I/O [`AssistantSession`] directly.

use egui::{Align, Area, Id, Layout, Order, Pos2, Rect, RichText, TextEdit};
use ferroschem_assistant::{
    AssistantConfig, AssistantSession, HttpResponse, MemorySecretStore, ProviderKind, Role,
    SecretStore, SecretString, StepState,
};
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::icons::{IconId, icon_button};
use crate::proposal_diff::show_pending_proposals;
use crate::tabs::PlatformRequest;
use crate::theme::UiTheme;
use crate::types::ShellLayoutSnapshot;

const ASSISTANT_PANEL_WIDTH: f32 = 320.0;
const CARD_FRAME_HORIZONTAL_PAD: f32 = 22.0;
const FLOATING_MARGIN: f32 = 12.0;

/// UI state and Sans-I/O controller for the built-in BYOA Assistant Panel.
pub struct AssistantUiState {
    pub panel_open: bool,
    pub show_settings: bool,
    pub session: AssistantSession,
    pub secrets: MemorySecretStore,
    pub api_key_draft: String,
    pub prompt_draft: String,
    pub status_note: Option<String>,
    pub last_error: Option<String>,
    pub(crate) secret_loaded_slot: Option<String>,
    pub(crate) in_flight_request_id: Option<u64>,
    pub(crate) next_request_id: u64,
}

impl Default for AssistantUiState {
    fn default() -> Self {
        Self {
            panel_open: false,
            show_settings: false,
            session: AssistantSession::new(AssistantConfig::default()),
            secrets: MemorySecretStore::new(),
            api_key_draft: String::new(),
            prompt_draft: String::new(),
            status_note: None,
            last_error: None,
            secret_loaded_slot: None,
            in_flight_request_id: None,
            next_request_id: 1,
        }
    }
}

impl AssistantUiState {
    /// True while an outgoing assistant HTTP request is awaiting a host response.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.in_flight_request_id.is_some() || self.session.is_turn_in_flight()
    }

    /// True when the local in-memory secret cache holds a non-blank key for the active slot.
    #[must_use]
    pub fn has_api_key(&self) -> bool {
        self.secrets
            .has_secret(&self.session.config.api_key_slot)
            .unwrap_or(false)
    }

    fn allocate_request_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id = self.next_request_id.saturating_add(1);
        id
    }
}

impl FerroSchemUi {
    /// Master "Show AI features" switch. Disabling immediately closes the panel,
    /// cancels any in-flight turn, and clears transient key drafts.
    pub fn set_show_ai_features(&mut self, enabled: bool) {
        self.show_ai_features = enabled;
        if !enabled {
            self.assistant.panel_open = false;
            self.assistant.api_key_draft.clear();
            self.stop_assistant_turn();
        }
    }

    /// Toggle the floating Assistant Panel. No-op when `show_ai_features` is `false`.
    pub fn toggle_assistant_panel(&mut self) {
        if !self.show_ai_features {
            self.assistant.panel_open = false;
            return;
        }
        self.assistant.panel_open = !self.assistant.panel_open;
        if self.assistant.panel_open {
            self.ensure_assistant_secret_requested();
        }
    }

    /// Emit [`PlatformRequest::AssistantSecretLoad`] at most once per secret slot while
    /// AI features are enabled.
    fn ensure_assistant_secret_requested(&mut self) {
        if !self.show_ai_features {
            return;
        }
        let slot = self.assistant.session.config.api_key_slot.clone();
        if self.assistant.secret_loaded_slot.as_deref() == Some(slot.as_str()) {
            return;
        }
        self.assistant.secret_loaded_slot = Some(slot.clone());
        self.platform_requests
            .push(PlatformRequest::AssistantSecretLoad { slot });
    }

    /// Toggle `ai.review_before_apply` through `Session::execute("ai.config.set", ...)`.
    pub fn set_ai_review_before_apply(&mut self, enabled: bool) -> Result<(), String> {
        self.session
            .execute("ai.config.set", &json!({ "review_before_apply": enabled }))
            .map_err(|e| {
                let msg = e.to_string();
                self.assistant.last_error = Some(msg.clone());
                msg
            })?;
        self.sync_from_revision();
        Ok(())
    }

    /// Store a secret returned by the host runner (keychain / browser session storage).
    pub fn set_assistant_secret_loaded(&mut self, slot: &str, secret: Option<SecretString>) {
        self.assistant.secret_loaded_slot = Some(slot.to_owned());
        match secret {
            Some(sec) if !sec.is_blank() => {
                let _ = self.assistant.secrets.set_secret(slot, &sec);
            }
            _ => {
                let _ = self.assistant.secrets.delete_secret(slot);
            }
        }
    }

    /// Cache a user-supplied API key in memory and request host keychain persistence.
    pub fn save_assistant_api_key(&mut self, secret: SecretString) {
        if !self.show_ai_features || secret.is_blank() {
            return;
        }
        let slot = self.assistant.session.config.api_key_slot.clone();
        if let Err(err) = self.assistant.secrets.set_secret(&slot, &secret) {
            self.assistant.last_error = Some(err.to_string());
            return;
        }
        self.assistant.secret_loaded_slot = Some(slot.clone());
        self.assistant.api_key_draft.clear();
        self.assistant.last_error = None;
        self.assistant.status_note = Some("API key saved".to_owned());
        self.platform_requests
            .push(PlatformRequest::AssistantSecretSave { slot, secret });
    }

    /// Remove the active API key from memory and request host keychain deletion.
    pub fn delete_assistant_api_key(&mut self) {
        if !self.show_ai_features {
            return;
        }
        let slot = self.assistant.session.config.api_key_slot.clone();
        let _ = self.assistant.secrets.delete_secret(&slot);
        self.assistant.api_key_draft.clear();
        self.assistant.status_note = Some("API key cleared".to_owned());
        self.platform_requests
            .push(PlatformRequest::AssistantSecretDelete { slot });
    }

    /// Start a new Sans-I/O assistant turn from `assistant.prompt_draft` and enqueue
    /// [`PlatformRequest::AssistantHttp`]. Returns the assigned `request_id`.
    pub fn send_assistant_prompt(&mut self) -> Result<u64, String> {
        if !self.show_ai_features {
            return Err("AI features are disabled".to_owned());
        }
        if self.assistant.is_busy() {
            return Err("assistant turn is already in progress".to_owned());
        }
        let prompt = self.assistant.prompt_draft.trim().to_owned();
        if prompt.is_empty() {
            return Err("prompt must not be empty".to_owned());
        }

        let request = self
            .assistant
            .session
            .begin_user_turn(prompt, &self.assistant.secrets)
            .map_err(|e| {
                let msg = e.to_string();
                self.assistant.last_error = Some(msg.clone());
                msg
            })?;

        let request_id = self.assistant.allocate_request_id();
        self.assistant.in_flight_request_id = Some(request_id);
        self.assistant.prompt_draft.clear();
        self.assistant.last_error = None;
        self.assistant.status_note = Some("Waiting for model response...".to_owned());
        self.platform_requests.push(PlatformRequest::AssistantHttp {
            request_id,
            request,
        });
        Ok(request_id)
    }

    /// Cancel any in-flight assistant turn so late HTTP replies are ignored safely.
    pub fn stop_assistant_turn(&mut self) {
        self.assistant.session.cancel_active_turn();
        self.assistant.in_flight_request_id = None;
        self.assistant.status_note = None;
    }

    /// Clear conversation messages while preserving BYOA endpoint configuration and proposals.
    pub fn clear_assistant_chat(&mut self) {
        self.assistant.session.clear();
        self.assistant.in_flight_request_id = None;
        self.assistant.last_error = None;
        self.assistant.status_note = None;
    }

    /// Deliver an [`HttpResponse`] (or transport error) for an earlier
    /// [`PlatformRequest::AssistantHttp`]. Stale or cancelled `request_id`s are ignored.
    pub fn handle_assistant_http_response(
        &mut self,
        request_id: u64,
        result: Result<HttpResponse, String>,
    ) {
        if !self.show_ai_features || self.assistant.in_flight_request_id != Some(request_id) {
            return;
        }
        self.assistant.in_flight_request_id = None;

        let response = match result {
            Ok(resp) => resp,
            Err(err) => {
                self.assistant.session.cancel_active_turn();
                self.assistant.status_note = None;
                self.assistant.last_error = Some(err);
                return;
            }
        };

        let step = self.assistant.session.handle_http_response(
            &response,
            &mut self.session,
            &self.assistant.secrets,
        );
        self.sync_from_revision();

        match step {
            Ok(StepState::NeedsHttpRequest { request, round, .. }) => {
                let next_id = self.assistant.allocate_request_id();
                self.assistant.in_flight_request_id = Some(next_id);
                self.assistant.last_error = None;
                self.assistant.status_note =
                    Some(format!("Tool round {round} — awaiting reply..."));
                self.platform_requests.push(PlatformRequest::AssistantHttp {
                    request_id: next_id,
                    request,
                });
            }
            Ok(StepState::Complete(outcome)) => {
                self.assistant.last_error = None;
                self.assistant.status_note = if outcome.staged_proposal_ids.is_empty() {
                    None
                } else {
                    Some(format!(
                        "Staged {} proposal(s) for review",
                        outcome.staged_proposal_ids.len()
                    ))
                };
            }
            Err(err) => {
                self.assistant.session.cancel_active_turn();
                self.assistant.status_note = None;
                self.assistant.last_error = Some(err.to_string());
            }
        }
    }

    /// Approve a staged AI proposal via `Session::execute("ai.proposal.approve", ...)`.
    pub fn approve_proposal(&mut self, id: u64, force: bool) -> Result<(), String> {
        self.session
            .execute("ai.proposal.approve", &json!({ "id": id, "force": force }))
            .map_err(|e| {
                let msg = e.to_string();
                self.assistant.last_error = Some(msg.clone());
                self.last_command_error = Some(msg.clone());
                msg
            })?;
        self.assistant.last_error = None;
        self.assistant.status_note = Some(format!("Applied proposal #{id} (1 undo step)"));
        self.sync_from_revision();
        Ok(())
    }

    /// Reject and discard a staged AI proposal via `Session::execute("ai.proposal.reject", ...)`.
    pub fn reject_proposal(&mut self, id: u64) -> Result<(), String> {
        self.session
            .execute("ai.proposal.reject", &json!({ "id": id }))
            .map_err(|e| {
                let msg = e.to_string();
                self.assistant.last_error = Some(msg.clone());
                self.last_command_error = Some(msg.clone());
                msg
            })?;
        self.assistant.last_error = None;
        self.assistant.status_note = Some(format!("Rejected proposal #{id}"));
        self.sync_from_revision();
        Ok(())
    }
}

/// Render the floating Assistant Panel when `show_ai_features && assistant.panel_open`.
///
/// Positioned cleanly to the left of the floating Inspector card so panels never overlap.
/// Returns the extra horizontal right-side inset consumed by this panel (`0.0` when hidden).
pub fn show_assistant_panel(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) -> f32 {
    if !ui_state.show_ai_features || !ui_state.assistant.panel_open {
        return 0.0;
    }
    ui_state.ensure_assistant_secret_requested();

    let top_y = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 48.0, |r| r.bottom() + 8.0);
    let max_h = (canvas_rect.bottom() - top_y - 64.0).max(160.0);
    let right_edge = layout
        .inspector_rect
        .map_or(canvas_rect.right() - FLOATING_MARGIN, |r| {
            r.left() - FLOATING_MARGIN
        });
    let avail_inner_w =
        (right_edge - canvas_rect.left() - FLOATING_MARGIN - CARD_FRAME_HORIZONTAL_PAD).max(200.0);
    let inner_w = avail_inner_w.min(ASSISTANT_PANEL_WIDTH);
    let outer_w = inner_w + CARD_FRAME_HORIZONTAL_PAD;
    let pos = Pos2::new(
        (right_edge - outer_w).max(canvas_rect.left() + FLOATING_MARGIN),
        top_y,
    );

    let area = Area::new(Id::new("floating_assistant_panel"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            theme.card_frame().show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_max_height(max_h);

                show_panel_header(ui_state, ui, theme, layout);
                ui.separator();
                show_review_toggle_row(ui_state, ui, theme, layout);

                if ui_state.assistant.show_settings {
                    ui.separator();
                    show_settings_section(ui_state, ui, theme, layout);
                }

                if let Some(err) = ui_state.assistant.last_error.clone() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).small().color(theme.danger));
                } else if let Some(note) = ui_state.assistant.status_note.clone() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(note).small().color(theme.accent));
                }

                if !ui_state.session.proposals().is_empty() {
                    ui.separator();
                    let prop_h = (max_h * 0.42).clamp(110.0, 240.0);
                    egui::ScrollArea::vertical()
                        .id_salt("assistant_proposals_scroll")
                        .max_height(prop_h)
                        .show(ui, |ui| {
                            show_pending_proposals(ui_state, ui, theme, layout);
                        });
                }

                ui.separator();
                let chat_h = if ui_state.session.proposals().is_empty() {
                    (max_h - 170.0).max(96.0)
                } else {
                    (max_h * 0.28).max(72.0)
                };
                egui::ScrollArea::vertical()
                    .id_salt("assistant_panel_scroll")
                    .max_height(chat_h)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        show_chat_messages(ui_state, ui, theme, layout);
                    });

                ui.separator();
                show_prompt_composer(ui_state, ui, theme, layout);
            });
        });

    layout.assistant_panel_rect = Some(area.response.rect);
    layout.register("ai.panel");
    area.response.rect.width() + FLOATING_MARGIN
}

fn show_panel_header(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let pending_count = ui_state.session.proposals().len();
    ui.horizontal(|ui| {
        ui.label(RichText::new("AI Assistant").strong().color(theme.accent));
        if pending_count > 0 {
            ui.label(
                RichText::new(format!("{pending_count} pending"))
                    .small()
                    .strong()
                    .color(theme.accent),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(
                ui,
                IconId::Close,
                "Close Assistant Panel",
                theme.text_muted,
                true,
            )
            .clicked()
            {
                ui_state.assistant.panel_open = false;
            }
            layout.register("ai.panel.close");

            let settings_label = if ui_state.assistant.show_settings {
                "Hide Setup"
            } else {
                "Setup"
            };
            if ui
                .selectable_label(ui_state.assistant.show_settings, settings_label)
                .clicked()
            {
                ui_state.assistant.show_settings = !ui_state.assistant.show_settings;
            }
            layout.register("ai.settings.toggle");
        });
    });
}

fn show_review_toggle_row(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let mut review = ui_state.session.ai_review_before_apply();
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut review, "Review before apply")
            .on_hover_text("Stage AI edits as a diff card requiring approval before mutating")
            .changed()
        {
            let _ = ui_state.set_ai_review_before_apply(review);
        }
        layout.register("ai.review_before_apply");

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let key_label = if ui_state.assistant.has_api_key() {
                "Key set"
            } else {
                "No key"
            };
            ui.label(RichText::new(key_label).small().color(theme.text_muted));
        });
    });
}

fn show_settings_section(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(RichText::new("BYOA Endpoint").small().strong());
    ui.horizontal(|ui| {
        ui.label(RichText::new("Provider:").small().color(theme.text_muted));
        let mut provider = ui_state.assistant.session.config.provider;
        egui::ComboBox::from_id_salt("ai_provider_combo")
            .selected_text(provider_label(provider))
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut provider,
                    ProviderKind::OpenAiCompatible,
                    provider_label(ProviderKind::OpenAiCompatible),
                );
                ui.selectable_value(
                    &mut provider,
                    ProviderKind::Anthropic,
                    provider_label(ProviderKind::Anthropic),
                );
            });
        ui_state.assistant.session.config.provider = provider;
        layout.register("ai.settings.provider");
    });

    ui.horizontal(|ui| {
        ui.label(RichText::new("URL:").small().color(theme.text_muted));
        ui.add(
            TextEdit::singleline(&mut ui_state.assistant.session.config.endpoint_url)
                .desired_width(f32::INFINITY)
                .hint_text("http://localhost:11434/v1/chat/completions"),
        );
        layout.register("ai.settings.endpoint");
    });

    ui.horizontal(|ui| {
        ui.label(RichText::new("Model:").small().color(theme.text_muted));
        ui.add(
            TextEdit::singleline(&mut ui_state.assistant.session.config.model)
                .desired_width(f32::INFINITY)
                .hint_text("model name"),
        );
        layout.register("ai.settings.model");
    });

    ui.horizontal(|ui| {
        ui.label(RichText::new("Key:").small().color(theme.text_muted));
        ui.add(
            TextEdit::singleline(&mut ui_state.assistant.api_key_draft)
                .password(true)
                .desired_width(140.0)
                .hint_text("Stored in OS keychain"),
        );
        let can_save = !ui_state.assistant.api_key_draft.trim().is_empty();
        if ui
            .add_enabled(can_save, egui::Button::new("Save"))
            .clicked()
        {
            let draft = std::mem::take(&mut ui_state.assistant.api_key_draft);
            ui_state.save_assistant_api_key(SecretString::new(draft));
        }
        layout.register("ai.settings.key_save");

        if ui
            .add_enabled(ui_state.assistant.has_api_key(), egui::Button::new("Clear"))
            .clicked()
        {
            ui_state.delete_assistant_api_key();
        }
        layout.register("ai.settings.key_clear");
    });
}

fn show_chat_messages(
    ui_state: &FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let messages = ui_state.assistant.session.messages();
    if messages.is_empty() {
        ui.label(
            RichText::new(
                "Configure a BYOA endpoint in Setup, then ask the assistant to inspect nets, check SPICE, or propose schematic edits.",
            )
            .small()
            .color(theme.text_muted),
        );
        return;
    }

    layout.register("ai.chat.messages");
    for msg in messages {
        match msg.role {
            Role::User => {
                ui.label(
                    RichText::new("You")
                        .small()
                        .strong()
                        .color(theme.text_muted),
                );
                ui.label(RichText::new(&msg.text).color(theme.text_primary));
            }
            Role::Assistant => {
                ui.label(
                    RichText::new("Assistant")
                        .small()
                        .strong()
                        .color(theme.accent),
                );
                if !msg.text.is_empty() {
                    ui.label(RichText::new(&msg.text).color(theme.text_primary));
                }
                for call in &msg.tool_calls {
                    ui.label(
                        RichText::new(format!("-> tool: {}", call.name))
                            .monospace()
                            .small()
                            .color(theme.text_muted),
                    );
                }
            }
            Role::Tool => {
                for tr in &msg.tool_results {
                    let color = if tr.is_error {
                        theme.danger
                    } else {
                        theme.text_muted
                    };
                    let tag = if tr.is_error { "error" } else { "ok" };
                    ui.label(
                        RichText::new(format!("<- {} ({tag})", tr.name))
                            .monospace()
                            .small()
                            .color(color),
                    );
                }
            }
        }
        ui.add_space(4.0);
    }
}

fn show_prompt_composer(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let busy = ui_state.assistant.is_busy();
    let input_resp = ui.add_enabled(
        !busy,
        TextEdit::multiline(&mut ui_state.assistant.prompt_draft)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text("Ask the assistant to inspect or edit this schematic..."),
    );
    layout.register_rect("ai.composer.input", input_resp.rect);

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if busy {
            let stop_resp = ui.button(RichText::new("Stop").color(theme.danger));
            if stop_resp.clicked() {
                ui_state.stop_assistant_turn();
            }
            layout.register_rect("ai.composer.stop", stop_resp.rect);
        } else {
            let can_send = !ui_state.assistant.prompt_draft.trim().is_empty();
            let send_resp = ui.add_enabled(can_send, egui::Button::new("Send"));
            if send_resp.clicked() {
                let _ = ui_state.send_assistant_prompt();
            }
            layout.register_rect("ai.composer.send", send_resp.rect);
        }

        let can_clear = !ui_state.assistant.session.messages().is_empty() || busy;
        if ui
            .add_enabled(can_clear, egui::Button::new("Clear"))
            .clicked()
        {
            ui_state.clear_assistant_chat();
        }
        layout.register("ai.composer.clear");
    });
}

const fn provider_label(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAiCompatible => "OpenAI-compatible",
        ProviderKind::Anthropic => "Anthropic",
    }
}
