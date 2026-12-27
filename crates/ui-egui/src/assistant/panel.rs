// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in BYOA AI Assistant: controller and panel content (ADR 0007).
//!
//! Strictly gated by [`LunarSchemUi::show_ai_features`]: when `false`, no widgets,
//! controls, HTTP requests, or secret lookups are rendered or emitted, except the
//! edits of a connected agent that wait for approval.
//!
//! All network I/O and secret storage stay platform-agnostic via [`PlatformRequest`],
//! keeping `L4 lunarschem-ui-egui` 100% `wasm32`-clean and headlessly testable while
//! embedding `L3 lunarschem-assistant`'s Sans-I/O [`AssistantSession`] directly.

use std::collections::{BTreeMap, BTreeSet};

use egui::{Align, Layout, RichText, TextEdit, Ui, UiBuilder, Vec2};
use lunarschem_assistant::{
    AiSettings, AssistantConfig, AssistantSession, HttpResponse, MemorySecretStore, Role,
    SecretStore, SecretString, StepState,
};
use serde_json::json;

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::assistant::agent::{AgentUiState, show_agent_conversation, show_agent_model_picker};
use crate::assistant::bubbles::{
    BubbleStyle, answer_bubble, footer_button, tool_line, user_bubble,
};
use crate::assistant::downloads::show_model_downloads;
use crate::assistant::history::ChatHistoryUiState;
use crate::assistant::history_view::{show_history, show_saved_transcript};
use crate::assistant::local_tools::LocalToolsUiState;
use crate::assistant::proposal_diff::show_pending_proposals;
use crate::components::panel::{PanelFrame, PanelId, PanelView, SlotRoom, slots_fit_header};
use crate::components::segmented::{Segment, Segmented};
use crate::components::select::Select;
use crate::components::status::{Tone, badge, inline_message};
use crate::components::text_access::AcceptSetValue;
use crate::style::theme::UiTheme;

/// UI state and Sans-I/O controller for the built-in BYOA Assistant Panel.
pub struct AssistantUiState {
    pub session: AssistantSession,
    pub secrets: MemorySecretStore,
    pub api_key_draft: String,
    pub prompt_draft: String,
    pub status_note: Option<String>,
    pub last_error: Option<String>,
    pub(crate) secret_loaded_slot: Option<String>,
    /// Set for a panel a saved layout opened, until the user turns to it.
    pub(crate) defer_secret: bool,
    /// The key slot a prompt waits for; it goes out once the host has read the key.
    pub(crate) send_after_key: Option<String>,
    pub(crate) in_flight_request_id: Option<u64>,
    /// The document the turn under way is about: the one that was open when it was asked.
    pub(crate) turn_tab: Option<u64>,
    pub(crate) next_request_id: u64,
    /// Local model runners and coding assistants found on this computer.
    pub local: LocalToolsUiState,
    /// Conversation with a coding assistant found on this computer, if one is open.
    pub agent: AgentUiState,
    /// Providers from Preferences > AI, saved between launches.
    pub settings: AiSettings,
    /// Provider whose details are open in Preferences > AI.
    pub editing_provider: Option<String>,
    /// Keys typed into Preferences > AI but not saved yet, by provider id.
    pub(crate) key_drafts: BTreeMap<String, String>,
    /// Model lists being typed in Preferences > AI, by provider id.
    pub(crate) models_drafts: BTreeMap<String, String>,
    /// Keychain slots already asked for, so each is read once.
    pub(crate) loaded_slots: BTreeSet<String>,
    /// Last prompt sent to a model, for Retry.
    pub last_prompt: Option<String>,
    /// The model sources being edited in Preferences > AI, one per line.
    pub(crate) model_sources_draft: Option<String>,
    /// Finished downloads the user closed the card of.
    pub(crate) dismissed_model_downloads: std::collections::BTreeSet<u64>,
    /// Why the last edit of the model sources was refused.
    pub(crate) model_sources_error: Option<String>,
    /// Saved chats and the History view.
    pub history: ChatHistoryUiState,
}

impl Default for AssistantUiState {
    fn default() -> Self {
        Self {
            session: AssistantSession::new(AssistantConfig::default()),
            secrets: MemorySecretStore::new(),
            api_key_draft: String::new(),
            prompt_draft: String::new(),
            status_note: None,
            last_error: None,
            secret_loaded_slot: None,
            defer_secret: false,
            send_after_key: None,
            in_flight_request_id: None,
            turn_tab: None,
            next_request_id: 1,
            local: LocalToolsUiState::default(),
            agent: AgentUiState::default(),
            settings: AiSettings::default(),
            editing_provider: None,
            key_drafts: BTreeMap::new(),
            models_drafts: BTreeMap::new(),
            loaded_slots: BTreeSet::new(),
            last_prompt: None,
            model_sources_draft: None,
            dismissed_model_downloads: std::collections::BTreeSet::new(),
            model_sources_error: None,
            history: ChatHistoryUiState::default(),
        }
    }
}

impl AssistantUiState {
    /// True while the assistant's turn waits for the model, or for a program that it started.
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

impl LunarSchemUi {
    /// Master "Show AI features" switch. Disabling immediately closes the panel,
    /// cancels any in-flight turn, and clears transient key drafts.
    pub fn set_show_ai_features(&mut self, enabled: bool) {
        self.show_ai_features = enabled;
        if !enabled {
            self.close_panel(PanelId::Assistant);
            self.assistant.api_key_draft.clear();
            self.assistant.key_drafts.clear();
            self.stop_assistant_turn();
            self.end_coding_assistant();
        }
    }

    /// Whether the Assistant Panel exists. With AI features off it does only while edits wait for a yes: an
    /// agent connected from outside can still propose them, and nothing else would show that.
    pub(crate) fn offers_assistant(&self) -> bool {
        self.show_ai_features || !self.session.proposals().is_empty()
    }

    /// The name of the button that opens the panel, with the number of edits that wait.
    pub(crate) fn assistant_button_name(&self) -> String {
        let name = if self.show_ai_features {
            "AI Assistant"
        } else {
            "Edits to approve"
        };
        match self.session.proposals().len() {
            0 => name.to_owned(),
            pending => format!("{name} ({pending})"),
        }
    }

    /// Show or close the Assistant Panel. No-op while [`Self::offers_assistant`] is `false`.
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
        self.request_secret_slot(slot);
    }

    /// Ask the host to read one keychain slot, once per slot.
    pub(crate) fn request_secret_slot(&mut self, slot: String) {
        if self.assistant.defer_secret || !self.assistant.loaded_slots.insert(slot.clone()) {
            return;
        }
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
        self.assistant.loaded_slots.insert(slot.to_owned());
        if slot == self.assistant.session.config.api_key_slot {
            self.assistant.secret_loaded_slot = Some(slot.to_owned());
        }
        match secret {
            Some(sec) if !sec.is_blank() => {
                let _ = self.assistant.secrets.set_secret(slot, &sec);
            }
            _ => {
                let _ = self.assistant.secrets.delete_secret(slot);
            }
        }
        if self.assistant.send_after_key.take().as_deref() == Some(slot)
            && slot == self.assistant.session.config.api_key_slot
        {
            self.assistant.status_note = None;
            if let Err(err) = self.send_assistant_prompt() {
                self.assistant.last_error = Some(err);
            }
        }
    }

    /// The host could not read a stored key, for example without a keychain on this computer.
    /// That matters only for a provider that takes a key; a prompt for another goes out anyway.
    pub fn set_assistant_secret_failed(&mut self, slot: &str, err: String) {
        let takes_key = self
            .assistant
            .settings
            .active_provider()
            .is_none_or(|p| p.key_slot.is_some());
        if takes_key && slot == self.assistant.session.config.api_key_slot {
            // The prompt stays in the composer.
            self.assistant.send_after_key = None;
            self.assistant.status_note = None;
            self.assistant.last_error = Some(err);
        }
        self.set_assistant_secret_loaded(slot, None);
    }

    /// Send the prompt, or have it go out by itself once the stored key has been read.
    pub fn submit_assistant_prompt(&mut self) -> Result<(), String> {
        self.assistant.defer_secret = false;
        self.ensure_assistant_secret_requested();
        if self.assistant_key_is_loading() {
            self.assistant.send_after_key =
                Some(self.assistant.session.config.api_key_slot.clone());
            self.assistant.last_error = None;
            self.assistant.status_note = Some("Reading the API key...".to_owned());
            return Ok(());
        }
        self.send_assistant_prompt().map(|_| ())
    }

    /// Whether the host was asked for the key in use and has not answered yet.
    fn assistant_key_is_loading(&self) -> bool {
        let slot = &self.assistant.session.config.api_key_slot;
        !self.assistant.has_api_key()
            && self
                .platform_requests
                .iter()
                .any(|r| matches!(r, PlatformRequest::AssistantSecretLoad { slot: s } if s == slot))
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
        self.assistant.loaded_slots.insert(slot.clone());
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
        if self.assistant_key_is_loading() {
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
        self.assistant.turn_tab = Some(self.active_tab_id);
        self.assistant.last_prompt = Some(self.assistant.prompt_draft.trim().to_owned());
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
        self.stop_assistant_run();
        self.assistant.session.cancel_active_turn();
        self.assistant.send_after_key = None;
        self.assistant.in_flight_request_id = None;
        self.assistant.status_note = None;
    }

    /// Clear conversation messages while preserving BYOA endpoint configuration and proposals.
    ///
    /// A coding assistant keeps the whole conversation in its own session, so
    /// clearing the panel's copy is not enough: an open one is started afresh,
    /// in the folder of the schematic open now, so the new chat shares nothing
    /// with the old one.
    pub fn clear_assistant_chat(&mut self) {
        self.stop_assistant_run();
        self.assistant.session.clear();
        self.assistant.in_flight_request_id = None;
        self.assistant.last_error = None;
        self.assistant.status_note = None;
        let running = self
            .assistant
            .agent
            .session
            .as_ref()
            .filter(|s| s.ended.is_none())
            .map(|s| s.assistant_id.clone());
        if let Some(assistant_id) = running {
            // Starting ends the old session and opens a new saved chat.
            if self.start_coding_assistant(&assistant_id) {
                return;
            }
            self.end_coding_assistant();
        } else if let Some(agent) = self.assistant.agent.session.as_mut() {
            agent.transcript.clear();
        }
        self.start_new_saved_chat();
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

        let step = self.on_turn_document(|ui| {
            let step = ui.assistant.session.handle_http_response(
                &response,
                &mut ui.session,
                &ui.assistant.secrets,
            );
            ui.sync_from_revision();
            step
        });
        if let Some(step) = step {
            self.apply_assistant_step(step);
        }
    }

    /// Run `act`, a part of the turn under way, with the document it was asked about as the live one,
    /// whichever is in front. Without that document the turn ends.
    pub(super) fn on_turn_document<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let home = self.active_tab_index();
        let place = match self.assistant.turn_tab {
            Some(tab) => self.find_tab_index_by_id(tab),
            None => Some(home),
        };
        let Some(place) = place else {
            self.assistant.session.cancel_active_turn();
            self.assistant.status_note = None;
            self.assistant.last_error =
                Some("The document this was about was closed, so the answer was dropped".into());
            return None;
        };
        if !self.swap_tabs(place) {
            return Some(act(self));
        }
        self.lend_sources();
        let out = act(self);
        let edited = self.session.take_source_edits();
        self.swap_tabs(home);
        self.put_source_edits(&edited);
        Some(out)
    }

    /// Continue a chat turn paused on model downloads once the user has
    /// answered every card and the downloads have ended. Called every frame.
    pub(crate) fn poll_assistant_downloads(&mut self) {
        if !self.show_ai_features
            || self.assistant.in_flight_request_id.is_some()
            || !self.assistant.session.is_awaiting_downloads()
        {
            return;
        }
        let resumed = self.on_turn_document(|ui| {
            ui.assistant.session.resume_after_downloads(
                &mut ui.session,
                &ui.assistant.secrets,
                false,
            )
        });
        match resumed {
            None | Some(Ok(None)) => {}
            Some(Ok(Some(step))) => self.apply_assistant_step(Ok(step)),
            Some(Err(err)) => self.apply_assistant_step(Err(err)),
        }
    }

    pub(super) fn apply_assistant_step(
        &mut self,
        step: Result<StepState, lunarschem_assistant::AssistantError>,
    ) {
        match step {
            Ok(StepState::AwaitingDownloads { download_ids }) => {
                self.assistant.last_error = None;
                self.assistant.status_note = Some(if download_ids.len() == 1 {
                    "Waiting for you to allow or refuse the model download".to_owned()
                } else {
                    format!(
                        "Waiting for you to allow or refuse {} model downloads",
                        download_ids.len()
                    )
                });
            }
            Ok(StepState::NeedsRun { command_id, run }) => {
                self.start_assistant_run(command_id, run);
            }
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
                let count = outcome.staged_proposal_ids.len();
                let elsewhere = self.assistant.turn_tab.filter(|&t| t != self.active_tab_id);
                let tabs = self.tab_summaries();
                let of = elsewhere.and_then(|id| tabs.iter().find(|tab| tab.id == id));
                let of = of.map_or_else(String::new, |tab| format!(" in {}", tab.title));
                self.assistant.status_note =
                    (count > 0).then(|| format!("Staged {count} proposal(s) for review{of}"));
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

    /// Auto mode: the AI's schematic edits apply straight away, one undo step
    /// each, instead of waiting as proposals. It is the review setting turned off,
    /// so it also covers a coding assistant's edits to the schematic.
    #[must_use]
    pub fn ai_auto_mode(&self) -> bool {
        !self.session.ai_review_before_apply()
    }

    /// Switch auto mode on or off.
    pub fn set_ai_auto_mode(&mut self, on: bool) -> Result<(), String> {
        self.set_ai_review_before_apply(!on)?;
        self.assistant.status_note = Some(if on {
            "Auto: AI edits apply straight away. Undo takes each one back.".to_owned()
        } else {
            "Review: AI edits wait for your approval.".to_owned()
        });
        Ok(())
    }

    /// Send the last prompt again, for an answer that went wrong.
    pub fn retry_assistant_prompt(&mut self) -> Result<(), String> {
        let Some(prompt) = self.assistant.last_prompt.clone() else {
            return Err("there is nothing to retry".to_owned());
        };
        self.assistant.prompt_draft = prompt;
        self.submit_assistant_prompt()
    }

    /// Fill the composer with a starter prompt and send it to the open chat.
    pub fn send_starter_prompt(&mut self, prompt: &str) {
        prompt.clone_into(&mut self.assistant.prompt_draft);
        self.send_prompt_draft();
    }

    /// Send the composer's text to the provider picked in the panel. A coding
    /// assistant picked in an earlier launch has not been started yet, so its
    /// first message starts it.
    pub fn send_prompt_draft(&mut self) {
        let picked = self
            .assistant
            .settings
            .active_provider()
            .filter(|p| p.is_coding_assistant())
            .map(|p| p.id.clone());
        if let Some(id) = picked
            && !self.coding_assistant_open()
        {
            self.select_ai_provider(&id);
            if !self.coding_assistant_open() {
                return; // `last_error` says why it did not start.
            }
        }
        let result = if self.coding_assistant_open() {
            self.send_agent_prompt()
        } else {
            self.submit_assistant_prompt()
        };
        if let Err(err) = result {
            self.assistant.last_error = Some(err);
        }
    }

    /// A coding assistant session is open and has not ended.
    #[must_use]
    pub fn coding_assistant_open(&self) -> bool {
        self.assistant
            .agent
            .session
            .as_ref()
            .is_some_and(|s| s.ended.is_none())
    }
}

/// Ready-made first questions shown in an empty chat.
pub const STARTER_PROMPTS: [&str; 4] = [
    "Explain what this circuit does",
    "Check for unconnected pins and floating nets",
    "Review the SPICE netlist for problems",
    "Add a 10k pull-up resistor next to the selected part and wire it",
];

pub(crate) const VIEW: PanelView<LunarSchemUi> = PanelView {
    document: LunarSchemUi::active_document_title,
    caption,
    header_lead,
    header_actions,
    body,
};

fn caption(ui_state: &LunarSchemUi) -> String {
    match ui_state.session.proposals().len() {
        0 if ui_state.ai_auto_mode() => "Auto".to_owned(),
        0 => "Ready".to_owned(),
        pending => format!("{pending} pending"),
    }
}

/// Room the header needs before it can take this panel's slots.
const SLOT_ROOM: SlotRoom = SlotRoom {
    ems: 30.0,
    points: 60.0,
};

fn header_lead(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        pending_badge(ui_state, ui, frame.theme);
    }
}

fn header_actions(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if ui_state.show_ai_features && slots_fit_header(ui, frame.width, SLOT_ROOM) {
        panel_actions(ui_state, ui, frame);
    }
}

fn pending_badge(ui_state: &LunarSchemUi, ui: &mut Ui, theme: &UiTheme) {
    let pending = ui_state.session.proposals().len();
    if pending > 0 {
        badge(ui, &format!("{pending} pending"), Tone::Warning, theme);
    }
}

/// New chat and Settings. In the header when it has room, else above the chat.
fn panel_actions(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let settings = ui
        .button("Settings")
        .on_hover_text("Providers, keys and models live in Preferences > AI");
    frame
        .layout
        .register_rect("ai.settings.open", settings.rect);
    if settings.clicked() {
        ui_state.open_ai_preferences();
    }
    let busy = ui_state.assistant.is_busy() || ui_state.assistant.agent.turn_active();
    let has_chat = !ui_state.assistant.session.messages().is_empty()
        || ui_state
            .assistant
            .agent
            .session
            .as_ref()
            .is_some_and(|s| !s.transcript.is_empty());
    let history = ui
        .selectable_label(ui_state.assistant.history.open, "History")
        .on_hover_text("Saved chats: open, search, export or delete them");
    frame.layout.register_rect("ai.chat.history", history.rect);
    if history.clicked() {
        ui_state.toggle_chat_history();
    }
    let has_chat = has_chat || ui_state.assistant.history.viewing.is_some();
    let new_chat = ui
        .add_enabled(has_chat || busy, egui::Button::new("New chat"))
        .on_hover_text("Start over with an empty conversation");
    frame.layout.register_rect("ai.chat.new", new_chat.rect);
    if new_chat.clicked() {
        ui_state.clear_assistant_chat();
    }
}

fn body(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if !ui_state.show_ai_features {
        show_waiting_edits(ui_state, ui, frame);
        return;
    }
    ui_state.ensure_assistant_secret_requested();
    ui_state.ensure_runner_models_requested();
    let theme = frame.theme;
    // Bottom up, so the composer always keeps its place and the rest gets what
    // height is left.
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        show_prompt_composer(ui_state, ui, theme, frame.layout);
        ui.add_space(4.0);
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

/// All that the panel has with AI features off.
fn show_waiting_edits(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    ui.label(
        RichText::new(
            "An agent connected to LunarSchem proposes this. Nothing changes until you approve it.",
        )
        .small()
        .color(theme.text_muted),
    );
    ui.add_space(6.0);
    egui::ScrollArea::vertical()
        .id_salt("waiting_edits_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            show_pending_proposals(ui_state, ui, theme, frame.layout);
        });
    if !ui_state.offers_assistant() {
        ui_state.close_panel(PanelId::Assistant);
    }
}

fn show_conversation(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
        ui.horizontal_wrapped(|ui| {
            panel_actions(ui_state, ui, frame);
            pending_badge(ui_state, ui, theme);
        });
    }
    let layout = &mut *frame.layout;
    show_picker_row(ui_state, ui, theme, layout);
    show_mode_row(ui_state, ui, theme, layout);
    ui.separator();

    // Status, proposals and chat share one scroll area, so whatever the
    // panel's height, everything above the composer can be reached.
    let waiting = ui_state.session.proposals().len();
    let chat_only = waiting == 0;
    let busy = ui_state.assistant.is_busy() || ui_state.assistant.agent.turn_active();
    // The list follows the chat only while it is at its end, and a proposal, drawn
    // at the top, takes it away from there. So a new proposal is brought into view,
    // and a new turn or the last decision goes back to the newest message.
    let seen_id = ui.id().with("assistant_seen");
    let (seen_waiting, seen_busy) = ui
        .data(|d| d.get_temp::<(usize, bool)>(seen_id))
        .unwrap_or((waiting, busy));
    ui.data_mut(|d| d.insert_temp(seen_id, (waiting, busy)));
    let to_proposal = waiting > seen_waiting;
    let to_newest = chat_only && (seen_waiting > 0 || (busy && !seen_busy));
    egui::ScrollArea::vertical()
        .id_salt("assistant_panel_scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(chat_only)
        .show(ui, |ui| {
            if to_proposal {
                ui.scroll_to_cursor(Some(Align::TOP));
            }
            if let Some(err) = ui_state.assistant.last_error.clone() {
                inline_message(ui, &err, Tone::Danger, theme);
            } else if let Some(note) = ui_state.assistant.status_note.clone() {
                inline_message(ui, &note, Tone::Info, theme);
            }
            if !ui_state.session.proposals().is_empty() {
                show_pending_proposals(ui_state, ui, theme, layout);
                ui.separator();
            }
            show_model_downloads(ui_state, ui, theme, layout);
            if ui_state.assistant.history.open {
                show_history(ui_state, ui, theme, layout);
            } else if ui_state.assistant.history.viewing.is_some() {
                show_saved_transcript(ui_state, ui, theme, layout);
            } else if ui_state.assistant.agent.session.is_some() {
                show_agent_conversation(ui_state, ui, theme, layout);
            } else {
                show_chat_messages(ui_state, ui, theme, layout);
            }
            if to_newest {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
        });
}

/// Provider and model pickers: the only setup the panel shows. Everything
/// else is in Preferences > AI.
fn show_picker_row(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let providers: Vec<(String, String)> = ui_state
        .assistant
        .settings
        .chat_providers()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();
    if providers.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("No provider is switched on for chat.")
                    .small()
                    .color(theme.text_muted),
            );
            let setup = ui.button("Set up AI");
            layout.register_rect("ai.setup", setup.rect);
            if setup.clicked() {
                ui_state.open_ai_preferences();
            }
        });
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let mut active = ui_state
            .assistant
            .settings
            .active
            .clone()
            .unwrap_or_default();
        let picked = Select::new("ai_chat_provider", &mut active)
            .options(providers)
            .fallback_text("Pick a provider")
            .width(140.0)
            .show(ui);
        layout.register_rect("ai.chat.provider", picked.response.rect);
        if picked.changed {
            ui_state.select_ai_provider(&active);
        }

        let Some(provider) = ui_state.assistant.settings.active_provider().cloned() else {
            return;
        };
        if provider.is_coding_assistant() {
            show_agent_model_picker(ui_state, ui, theme, layout, &provider);
            return;
        }
        let choices = provider.model_choices();
        if choices.is_empty() && ui_state.assistant.local.pending_request_id.is_some() {
            let note = ui.label(
                RichText::new("Looking for models...")
                    .small()
                    .color(theme.text_muted),
            );
            layout.register_rect("ai.chat.model", note.rect);
            return;
        }
        if choices.is_empty() {
            let add = ui.button("Add a model");
            layout.register_rect("ai.chat.model", add.rect);
            if add.clicked() {
                ui_state.assistant.editing_provider = Some(provider.id.clone());
                ui_state.open_ai_preferences();
            }
            return;
        }
        let mut model = provider.model.clone();
        let picked = Select::new(("ai_chat_model", provider.id.as_str()), &mut model)
            .options(choices.into_iter().map(|m| (m.clone(), m)))
            .fallback_text("Pick a model")
            .width(160.0)
            .show(ui);
        layout.register_rect("ai.chat.model", picked.response.rect);
        if picked.changed {
            ui_state.select_ai_model(&model);
        }
    });
}

/// Review or Auto, and the Compact switch.
fn show_mode_row(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.horizontal(|ui| {
        let auto = ui_state.ai_auto_mode();
        let modes = Segmented::new(Some(auto))
            .segment(
                Segment::new(false, "Review")
                    .tooltip("AI edits wait as proposals until you approve them"),
            )
            .segment(
                Segment::new(true, "Auto")
                    .tooltip("AI edits apply straight away; each one is a single undo step"),
            )
            .single_line()
            .show(ui, theme);
        if let Some(rect) = modes
            .options
            .iter()
            .map(|(_, r)| r.rect)
            .reduce(|a, b| a.union(b))
        {
            layout.register_rect("ai.mode", rect);
        }
        if let Some(&on) = modes.changed_from(&auto) {
            let _ = ui_state.set_ai_auto_mode(on);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let compact = ui
                .selectable_label(
                    ui_state.assistant.settings.compact,
                    RichText::new("Compact").small(),
                )
                .on_hover_text("Smaller bubbles and less space");
            layout.register_rect("ai.compact", compact.rect);
            if compact.clicked() {
                ui_state.assistant.settings.compact = !ui_state.assistant.settings.compact;
            }
        });
    });
}

fn bubble_style(ui_state: &LunarSchemUi) -> BubbleStyle {
    BubbleStyle {
        compact: ui_state.assistant.settings.compact,
    }
}

fn show_chat_messages(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let style = bubble_style(ui_state);
    if ui_state.assistant.session.messages().is_empty() {
        show_starters(ui_state, ui, theme, layout);
        return;
    }

    layout.register("ai.chat.messages");
    let messages = ui_state.assistant.session.messages().to_vec();
    let last_answer = messages
        .iter()
        .rposition(|m| m.role == Role::Assistant && !m.text.is_empty());
    let busy = ui_state.assistant.is_busy();
    let mut retry = false;
    for (idx, msg) in messages.iter().enumerate() {
        match msg.role {
            Role::User => user_bubble(ui, &msg.text, theme, style),
            Role::Assistant => {
                if !msg.text.is_empty() {
                    answer_bubble(ui, &msg.text, theme, style, |ui| {
                        let copy = footer_button(ui, "Copy", theme);
                        if copy.clicked() {
                            ui.ctx().copy_text(msg.text.clone());
                        }
                        layout.register_rect(format!("ai.chat.copy.{idx}"), copy.rect);
                        if Some(idx) == last_answer && !busy {
                            let again = footer_button(ui, "Retry", theme);
                            layout.register_rect("ai.chat.retry", again.rect);
                            retry |= again.clicked();
                        }
                    });
                }
                for call in &msg.tool_calls {
                    tool_line(ui, &format!("Used {}", call.name), false, theme);
                }
            }
            Role::Tool => {
                for tr in msg.tool_results.iter().filter(|tr| tr.is_error) {
                    tool_line(ui, &format!("{} failed", tr.name), true, theme);
                }
            }
        }
        ui.add_space(style.gap());
    }
    if busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new("Thinking...").small().color(theme.text_muted));
        });
    }
    if retry && let Err(err) = ui_state.retry_assistant_prompt() {
        ui_state.assistant.last_error = Some(err);
    }
}

/// Empty chat: a few ready-made first questions.
fn show_starters(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let ready = ui_state.assistant.settings.active_provider().is_some()
        || !ui_state
            .assistant
            .session
            .config
            .endpoint_url
            .trim()
            .is_empty();
    ui.add_space(8.0);
    ui.label(
        RichText::new("Ask about this schematic")
            .strong()
            .color(theme.text_primary),
    );
    ui.label(
        RichText::new("It can read nets and the netlist, and propose edits you review.")
            .small()
            .color(theme.text_muted),
    );
    ui.add_space(6.0);
    let mut send = None;
    for (idx, prompt) in STARTER_PROMPTS.iter().enumerate() {
        let resp = ui.add_enabled(
            ready,
            egui::Button::new(RichText::new(*prompt).small()).wrap(),
        );
        layout.register_rect(format!("ai.starter.{idx}"), resp.rect);
        if resp.clicked() {
            send = Some(*prompt);
        }
    }
    if let Some(prompt) = send {
        ui_state.send_starter_prompt(prompt);
    }
}

fn show_prompt_composer(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let agent_open = ui_state.coding_assistant_open();
    let busy = if agent_open {
        ui_state.assistant.agent.turn_active()
    } else {
        ui_state.assistant.is_busy()
    };
    ui.label(
        RichText::new("Enter sends. Shift+Enter starts a new line.")
            .small()
            .color(theme.text_muted),
    );
    // The button column is laid out first (right to left), so the prompt takes
    // whatever width is left beside it.
    ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
        let send_clicked = if busy {
            let stop_resp = ui.button(RichText::new("Stop").color(theme.danger));
            layout.register_rect("ai.composer.stop", stop_resp.rect);
            if stop_resp.clicked() {
                if agent_open {
                    ui_state.cancel_agent_turn();
                } else {
                    ui_state.stop_assistant_turn();
                }
            }
            false
        } else {
            let can_send = !ui_state.assistant.prompt_draft.trim().is_empty();
            let send_resp = ui.add_enabled(can_send, egui::Button::new("Send"));
            layout.register_rect("ai.composer.send", send_resp.rect);
            send_resp.clicked()
        };
        let enter = show_prompt_input(ui_state, ui, send_clicked, layout);
        if (send_clicked || enter) && !busy && !ui_state.assistant.prompt_draft.trim().is_empty() {
            ui_state.send_prompt_draft();
        }
    });
}

/// Rows the prompt grows to before it scrolls.
const MAX_PROMPT_ROWS: f32 = 6.0;

/// Room between the prompt's border and its text, beside it and above and below.
const PROMPT_PADDING: Vec2 = Vec2::new(8.0, 6.0);

/// Draw the prompt. Returns `true` when Enter (without Shift) was pressed in it.
///
/// It stays editable while an answer is on its way. Disabling it would drop the
/// keyboard focus, and the next words typed would reach the canvas as shortcuts.
///
/// The box and its border are drawn here, inside the room the prompt takes, and
/// a frameless field scrolls within them. A framed field inside the scroll area
/// had its border clipped by it.
fn show_prompt_input(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    keep_focus: bool,
    layout: &mut ShellLayoutSnapshot,
) -> bool {
    let input_id = ui.make_persistent_id("assistant_prompt_input");
    if keep_focus {
        ui.memory_mut(|m| m.request_focus(input_id));
    }
    // Take a plain Enter before the text field sees it, so it sends instead of
    // adding a new line. `consume_key` ignores Shift, so Shift+Enter is left for
    // the field by hand.
    let enter = ui.memory(|m| m.has_focus(input_id))
        && ui.input_mut(|i| {
            let with_shift = i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key: egui::Key::Enter, modifiers, .. } if modifiers.shift)
            });
            !with_shift && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
        });
    let widgets = &ui.visuals().widgets;
    let (idle, hovered) = (widgets.inactive.bg_stroke, widgets.hovered.bg_stroke);
    let corner_radius = widgets.inactive.corner_radius;
    let focused = ui.visuals().selection.stroke;
    // The text keeps clear of the widest border, whichever state is drawn.
    let border = idle.width.max(hovered.width).max(focused.width);
    let pad = PROMPT_PADDING + Vec2::splat(border);
    let width = ui.available_width();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let row = ui.fonts(|f| f.row_height(&font));
    let text = ui.fonts(|f| {
        f.layout(
            ui_state.assistant.prompt_draft.clone(),
            font.clone(),
            egui::Color32::WHITE, // ui-components: allow: measures height only, never painted
            (width - pad.x * 2.0).max(1.0),
        )
    });
    let min = row * 2.0;
    // A short panel gives the prompt no more than its share.
    let max = (row * MAX_PROMPT_ROWS)
        .min(ui.available_height() * 0.45 - pad.y * 2.0)
        .max(min);
    let height = text.size().y.clamp(min, max) + pad.y * 2.0;
    // Not focusable: the field inside takes the keyboard focus.
    let (rect, area) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::CLICK);
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = rect.shrink2(pad);
    let mut field = ui.new_child(
        UiBuilder::new()
            .id_salt("assistant_composer_field")
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    // Text scrolled out of view never covers the border.
    field.set_clip_rect(rect.shrink(border).intersect(ui.clip_rect()));
    let input = egui::ScrollArea::vertical()
        .id_salt("assistant_composer_scroll")
        .max_height(inner.height())
        .min_scrolled_height(inner.height())
        .auto_shrink([false, false])
        .show(&mut field, |ui| {
            ui.add(
                TextEdit::multiline(&mut ui_state.assistant.prompt_draft)
                    .id(input_id)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Ask about this schematic, or ask for an edit..."),
            )
            .accept_set_value(ui, &mut ui_state.assistant.prompt_draft)
        })
        .inner;
    // A click in the padding, or below a short prompt, starts typing too.
    if area.clicked() {
        ui.memory_mut(|m| m.request_focus(input_id));
    }
    let stroke = if input.has_focus() {
        focused
    } else if ui.rect_contains_pointer(rect) {
        hovered
    } else {
        idle
    };
    ui.painter().set(
        background,
        egui::epaint::RectShape::new(
            rect,
            corner_radius,
            ui.visuals().extreme_bg_color,
            stroke,
            egui::StrokeKind::Inside,
        ),
    );
    layout.register_rect("ai.composer.input", rect);
    enter
}
