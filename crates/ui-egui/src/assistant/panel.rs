// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in BYOA AI Assistant: controller and panel content (ADR 0007).
//!
//! Strictly gated by [`FerroSchemUi::show_ai_features`]: when `false`, no widgets,
//! controls, HTTP requests, or secret lookups are rendered or emitted.
//!
//! All network I/O and secret storage stay platform-agnostic via [`PlatformRequest`],
//! keeping `L4 ferroschem-ui-egui` 100% `wasm32`-clean and headlessly testable while
//! embedding `L3 ferroschem-assistant`'s Sans-I/O [`AssistantSession`] directly.

use egui::{Align, Layout, RichText, TextEdit, Ui, UiBuilder, Vec2};
use ferroschem_assistant::{
    AssistantConfig, AssistantSession, HttpResponse, MemorySecretStore, ProviderKind, Role,
    SecretStore, SecretString, StepState,
};
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::assistant::agent::{AgentUiState, show_agent_conversation};
use crate::assistant::local_tools::{LocalToolsUiState, show_local_tools_section};
use crate::assistant::proposal_diff::show_pending_proposals;
use crate::components::panel::{PanelFrame, PanelId, PanelView, SlotRoom, slots_fit_header};
use crate::components::select::Select;
use crate::style::theme::UiTheme;
use crate::style::typography::section_heading;

/// UI state and Sans-I/O controller for the built-in BYOA Assistant Panel.
pub struct AssistantUiState {
    pub show_settings: bool,
    pub session: AssistantSession,
    pub secrets: MemorySecretStore,
    pub api_key_draft: String,
    pub prompt_draft: String,
    pub status_note: Option<String>,
    pub last_error: Option<String>,
    pub(crate) secret_loaded_slot: Option<String>,
    /// Set for a panel a saved layout opened, until the user turns to it.
    pub(crate) defer_secret: bool,
    pub(crate) in_flight_request_id: Option<u64>,
    pub(crate) next_request_id: u64,
    /// Local model runners and coding assistants found on this computer.
    pub local: LocalToolsUiState,
    /// Conversation with a coding assistant found on this computer, if one is open.
    pub agent: AgentUiState,
}

impl Default for AssistantUiState {
    fn default() -> Self {
        Self {
            show_settings: false,
            session: AssistantSession::new(AssistantConfig::default()),
            secrets: MemorySecretStore::new(),
            api_key_draft: String::new(),
            prompt_draft: String::new(),
            status_note: None,
            last_error: None,
            secret_loaded_slot: None,
            defer_secret: false,
            in_flight_request_id: None,
            next_request_id: 1,
            local: LocalToolsUiState::default(),
            agent: AgentUiState::default(),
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

    pub(crate) fn allocate_request_id(&mut self) -> u64 {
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
            self.close_panel(PanelId::Assistant);
            self.assistant.api_key_draft.clear();
            self.stop_assistant_turn();
            self.end_coding_assistant();
        }
    }

    /// Show or close the Assistant Panel. No-op when `show_ai_features` is `false`.
    pub fn toggle_assistant_panel(&mut self) {
        self.toggle_panel(PanelId::Assistant);
    }

    /// Emit [`PlatformRequest::AssistantSecretLoad`] at most once per secret slot while
    /// AI features are enabled.
    pub(crate) fn ensure_assistant_secret_requested(&mut self) {
        if !self.show_ai_features || self.assistant.defer_secret {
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
        self.assistant.defer_secret = false;
        self.ensure_assistant_secret_requested();
        if self.assistant.is_busy() {
            return Err("assistant turn is already in progress".to_owned());
        }
        let prompt = self.assistant.prompt_draft.trim().to_owned();
        if prompt.is_empty() {
            return Err("prompt must not be empty".to_owned());
        }
        // A read the host has not answered yet would send this without the key.
        let slot = &self.assistant.session.config.api_key_slot;
        if !self.assistant.has_api_key()
            && self
                .platform_requests
                .iter()
                .any(|r| matches!(r, PlatformRequest::AssistantSecretLoad { slot: s } if s == slot))
        {
            let msg = "API key is still loading; send again".to_owned();
            self.assistant.last_error = Some(msg.clone());
            return Err(msg);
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
        if let Some(agent) = self.assistant.agent.session.as_mut() {
            agent.transcript.clear();
        }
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
                self.report_error(msg.clone());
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
                self.report_error(msg.clone());
                msg
            })?;
        self.assistant.last_error = None;
        self.assistant.status_note = Some(format!("Rejected proposal #{id}"));
        self.sync_from_revision();
        Ok(())
    }
}

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: FerroSchemUi::active_document_title,
    caption,
    header_lead,
    header_actions,
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    match ui_state.session.proposals().len() {
        0 => "Ready".to_owned(),
        pending => format!("{pending} pending"),
    }
}

/// Room the header needs before it can take this panel's slots.
const SLOT_ROOM: SlotRoom = SlotRoom {
    ems: 22.0,
    points: 60.0,
};

fn header_lead(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        pending_badge(ui_state, ui, frame.theme);
    }
}

fn header_actions(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        setup_toggle(ui_state, ui, frame);
    }
}

fn pending_badge(ui_state: &FerroSchemUi, ui: &mut Ui, theme: &UiTheme) {
    let pending = ui_state.session.proposals().len();
    if pending > 0 {
        ui.label(
            RichText::new(format!("{pending} pending"))
                .strong()
                .color(theme.accent),
        );
    }
}

fn setup_toggle(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let label = if ui_state.assistant.show_settings {
        "Hide Setup"
    } else {
        "Setup"
    };
    let resp = ui.selectable_label(ui_state.assistant.show_settings, label);
    frame.layout.register_rect("ai.settings.toggle", resp.rect);
    if resp.clicked() {
        ui_state.assistant.show_settings = !ui_state.assistant.show_settings;
    }
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    ui_state.ensure_assistant_secret_requested();
    let theme = frame.theme;
    // Bottom up, so the composer always keeps its place and the rest gets what
    // height is left.
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        show_prompt_composer(ui_state, ui, theme, frame.layout);
        ui.separator();
        let rest = ui.available_rect_before_wrap();
        let mut top = ui.new_child(
            UiBuilder::new()
                .max_rect(rest)
                .layout(Layout::top_down(Align::Min)),
        );
        top.set_clip_rect(rest.intersect(ui.clip_rect()));
        show_conversation(ui_state, &mut top, frame);
    });
}

fn show_conversation(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
        ui.horizontal_wrapped(|ui| {
            setup_toggle(ui_state, ui, frame);
            pending_badge(ui_state, ui, theme);
        });
    }
    let layout = &mut *frame.layout;
    show_review_toggle_row(ui_state, ui, theme, layout);
    ui.separator();

    // Setup, status, proposals and chat share one scroll area, so whatever the
    // panel's height, everything above the composer can be reached.
    let chat_only = !ui_state.assistant.show_settings && ui_state.session.proposals().is_empty();
    egui::ScrollArea::vertical()
        .id_salt("assistant_panel_scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(chat_only)
        .show(ui, |ui| {
            if ui_state.assistant.show_settings {
                show_settings_section(ui_state, ui, theme, layout);
                ui.separator();
            }
            if let Some(err) = ui_state.assistant.last_error.clone() {
                ui.label(RichText::new(err).small().color(theme.danger));
            } else if let Some(note) = ui_state.assistant.status_note.clone() {
                ui.label(RichText::new(note).small().color(theme.accent));
            }
            if !ui_state.session.proposals().is_empty() {
                show_pending_proposals(ui_state, ui, theme, layout);
                ui.separator();
            }
            if ui_state.assistant.agent.session.is_some() {
                show_agent_conversation(ui_state, ui, theme, layout);
            } else {
                show_chat_messages(ui_state, ui, theme, layout);
            }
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
    ui.label(section_heading("BYOA Endpoint", theme));
    ui.horizontal(|ui| {
        ui.label(RichText::new("Provider:").color(theme.text_muted));
        let mut provider = ui_state.assistant.session.config.provider;
        Select::new("ai_provider_combo", &mut provider)
            .options(
                [ProviderKind::OpenAiCompatible, ProviderKind::Anthropic]
                    .map(|kind| (kind, provider_label(kind))),
            )
            .show(ui);
        ui_state.assistant.session.config.provider = provider;
        layout.register("ai.settings.provider");
    });

    ui.horizontal(|ui| {
        ui.label(RichText::new("URL:").color(theme.text_muted));
        ui.add(
            TextEdit::singleline(&mut ui_state.assistant.session.config.endpoint_url)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(f32::INFINITY)
                .hint_text("http://localhost:11434/v1/chat/completions"),
        );
        layout.register("ai.settings.endpoint");
    });

    ui.horizontal(|ui| {
        ui.label(RichText::new("Model:").color(theme.text_muted));
        ui.add(
            TextEdit::singleline(&mut ui_state.assistant.session.config.model)
                .margin(crate::style::INPUT_MARGIN)
                .desired_width(f32::INFINITY)
                .hint_text("model name"),
        );
        layout.register("ai.settings.model");
    });

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Key:").color(theme.text_muted));
        ui.add(
            TextEdit::singleline(&mut ui_state.assistant.api_key_draft)
                .margin(crate::style::INPUT_MARGIN)
                .password(true)
                .desired_width((ui.available_width() - 130.0).clamp(60.0, 140.0))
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

    ui.separator();
    show_local_tools_section(ui_state, ui, theme, layout);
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
                ui.label(RichText::new("You").strong().color(theme.text_muted));
                ui.label(RichText::new(&msg.text).color(theme.text_primary));
            }
            Role::Assistant => {
                ui.label(RichText::new("Assistant").strong().color(theme.accent));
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
    let agent_open = ui_state
        .assistant
        .agent
        .session
        .as_ref()
        .is_some_and(|s| s.ended.is_none());
    let busy = if agent_open {
        ui_state.assistant.agent.turn_active()
    } else {
        ui_state.assistant.is_busy()
    };
    ui.horizontal(|ui| {
        if busy {
            let stop_resp = ui.button(RichText::new("Stop").color(theme.danger));
            if stop_resp.clicked() {
                if agent_open {
                    ui_state.cancel_agent_turn();
                } else {
                    ui_state.stop_assistant_turn();
                }
            }
            layout.register_rect("ai.composer.stop", stop_resp.rect);
        } else {
            let can_send = !ui_state.assistant.prompt_draft.trim().is_empty();
            let send_resp = ui.add_enabled(can_send, egui::Button::new("Send"));
            if send_resp.clicked() {
                if agent_open {
                    if let Err(err) = ui_state.send_agent_prompt() {
                        ui_state.assistant.last_error = Some(err);
                    }
                } else {
                    let _ = ui_state.send_assistant_prompt();
                }
            }
            layout.register_rect("ai.composer.send", send_resp.rect);
        }

        let has_agent_lines = ui_state
            .assistant
            .agent
            .session
            .as_ref()
            .is_some_and(|s| !s.transcript.is_empty());
        let can_clear =
            !ui_state.assistant.session.messages().is_empty() || has_agent_lines || busy;
        if ui
            .add_enabled(can_clear, egui::Button::new("Clear"))
            .clicked()
        {
            ui_state.clear_assistant_chat();
        }
        layout.register("ai.composer.clear");
    });
    ui.add_space(4.0);
    show_prompt_input(ui_state, ui, !busy, layout);
}

/// Rows the prompt grows to before it scrolls.
const MAX_PROMPT_ROWS: f32 = 6.0;

fn show_prompt_input(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    enabled: bool,
    layout: &mut ShellLayoutSnapshot,
) {
    // `TextEdit` puts 4 points beside its text and 2 above and below.
    let margin = Vec2::new(8.0, 4.0);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let row = ui.fonts(|f| f.row_height(&font));
    let text = ui.fonts(|f| {
        f.layout(
            ui_state.assistant.prompt_draft.clone(),
            font.clone(),
            egui::Color32::WHITE, // ui-components: allow: measures height only, never painted
            (ui.available_width() - margin.x).max(1.0),
        )
    });
    let min = row * 2.0 + margin.y;
    // A short panel gives the prompt no more than its share.
    let max = (row * MAX_PROMPT_ROWS + margin.y)
        .min(ui.available_height() * 0.45)
        .max(min);
    let height = (text.size().y + margin.y).clamp(min, max);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), height),
        Layout::top_down(Align::Min),
        |ui| {
            let scroll = egui::ScrollArea::vertical()
                .id_salt("assistant_composer_scroll")
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_enabled(
                        enabled,
                        TextEdit::multiline(&mut ui_state.assistant.prompt_draft)
                            .margin(crate::style::INPUT_MARGIN)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .hint_text("Ask the assistant to inspect or edit this schematic..."),
                    )
                });
            layout.register_rect(
                "ai.composer.input",
                scroll.inner.rect.intersect(scroll.inner_rect),
            );
        },
    );
}

const fn provider_label(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAiCompatible => "OpenAI-compatible",
        ProviderKind::Anthropic => "Anthropic",
    }
}
