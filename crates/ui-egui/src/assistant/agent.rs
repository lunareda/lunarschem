// SPDX-License-Identifier: GPL-3.0-or-later
//! A conversation with an AI coding assistant found on this computer.
//!
//! The desktop host runs the assistant and speaks the Agent Client Protocol
//! with it; the panel only sends [`PlatformRequest::AssistantAgentStart`] and
//! friends and shows the [`AcpEvent`]s that come back. While a session is
//! open, the panel's composer talks to the assistant instead of the
//! configured chat endpoint. Edits the assistant makes to the schematic
//! arrive as staged proposals, reviewed like any other assistant edit.
//!
//! The assistant brings its own models. The ones it offers are kept in its
//! provider entry (so they show after a restart), the panel's model picker
//! switches between them, and a model picked while no session is open is
//! asked for as soon as the next one opens.

use std::collections::VecDeque;

use egui::RichText;
use lunarschem_assistant::AiProvider;
use lunarschem_assistant::acp::{AcpEvent, AgentModel, PermissionChoice};
use lunarschem_assistant::local::{AssistantFound, Runs};

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::assistant::agent_form::{FormAsk, show_agent_form};
use crate::assistant::bubbles::{
    BubbleStyle, answer_bubble, footer_button, tool_line, user_bubble,
};
use crate::components::select::Select;
use crate::style::theme::UiTheme;

/// Most lines kept in an assistant conversation; the oldest go first.
const MAX_TRANSCRIPT_LINES: usize = 400;
/// Longest single answer kept, in characters.
const MAX_ANSWER_CHARS: usize = 256 * 1024;

/// One line of the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentLine {
    You(String),
    Agent(String),
    Tool {
        id: String,
        title: String,
        status: String,
    },
    Plan(Vec<String>),
    Note(String),
}

/// A question the assistant asked before using one of its own tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionAsk {
    pub request_key: String,
    pub title: String,
    pub choices: Vec<PermissionChoice>,
}

/// The open (or just ended) assistant session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSession {
    pub assistant_id: String,
    pub name: String,
    pub runs: Runs,
    pub ready: bool,
    pub turn_active: bool,
    pub transcript: Vec<AgentLine>,
    /// Questions waiting for an answer, oldest first. An assistant may ask
    /// more than one at a time; each is shown and answered in turn.
    pub permissions: VecDeque<PermissionAsk>,
    /// Questions asked as a small form, oldest first, answered one at a time.
    pub forms: VecDeque<FormAsk>,
    /// Why the session ended, once it has.
    pub ended: Option<String>,
    /// Lines dropped from the front to keep the transcript short, so a line's
    /// place in the whole conversation is `dropped` plus its index.
    pub dropped: usize,
    /// The open document the assistant was last told about (see
    /// [`LunarSchemUi::schematic_note`]); a prompt sent while another one is
    /// open tells it again.
    pub noted_document: Option<String>,
    /// The models the assistant offered in this session, with their names.
    /// Only the ids are saved (in the provider entry).
    pub models: Vec<AgentModel>,
}

/// Panel state for coding assistants.
#[derive(Debug, Default)]
pub struct AgentUiState {
    pub session: Option<AgentSession>,
    /// Set by a host that can run coding assistants (the desktop app with its
    /// control server on). Without it no **Start** button is shown.
    pub supported: bool,
}

impl AgentUiState {
    /// True while an assistant is answering.
    #[must_use]
    pub fn turn_active(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.turn_active && s.ended.is_none())
    }
}

impl AgentSession {
    pub(crate) fn push(&mut self, line: AgentLine) {
        if self.transcript.len() >= MAX_TRANSCRIPT_LINES {
            self.transcript.remove(0);
            self.dropped = self.dropped.saturating_add(1);
        }
        self.transcript.push(line);
    }

    fn apply(&mut self, event: AcpEvent) {
        // Requests sent behind a failed start fail too; the first reason is the one to show.
        if self.ended.is_some() {
            return;
        }
        match event {
            AcpEvent::SessionReady => {
                self.ready = true;
                self.push(AgentLine::Note(format!("{} is ready.", self.name)));
            }
            AcpEvent::AgentText(text) => match self.transcript.last_mut() {
                Some(AgentLine::Agent(answer)) if answer.chars().count() < MAX_ANSWER_CHARS => {
                    answer.push_str(&text);
                }
                _ => self.push(AgentLine::Agent(text)),
            },
            // Thinking is not shown; the answer and the tool calls tell the story.
            AcpEvent::AgentThought(_) => {}
            AcpEvent::ToolCall { id, title, status } => {
                self.push(AgentLine::Tool { id, title, status });
            }
            AcpEvent::ToolCallStatus { id, status } => {
                let found = self
                    .transcript
                    .iter_mut()
                    .rev()
                    .find_map(|line| match line {
                        AgentLine::Tool {
                            id: tool_id,
                            status: s,
                            ..
                        } if *tool_id == id => Some(s),
                        _ => None,
                    });
                if let Some(s) = found {
                    *s = status;
                }
            }
            AcpEvent::Plan(entries) => self.push(AgentLine::Plan(entries)),
            AcpEvent::ModelsOffered { models, .. } => self.models = models,
            AcpEvent::ModelSwitchFailed(message) => {
                self.push(AgentLine::Note(format!(
                    "Could not switch the model: {message}"
                )));
            }
            AcpEvent::PermissionRequested {
                request_key,
                title,
                choices,
            } => {
                // The same request twice would be answered twice; keep one.
                if !self
                    .permissions
                    .iter()
                    .any(|p| p.request_key == request_key)
                {
                    self.permissions.push_back(PermissionAsk {
                        request_key,
                        title,
                        choices,
                    });
                }
            }
            AcpEvent::FormRequested {
                request_key,
                message,
                fields,
            } => {
                if !self.forms.iter().any(|f| f.request_key == request_key) {
                    self.forms
                        .push_back(FormAsk::new(request_key, message, fields));
                }
            }
            AcpEvent::TurnEnded { stop_reason } => {
                self.turn_active = false;
                self.permissions.clear();
                self.forms.clear();
                if stop_reason != "end_turn" {
                    self.push(AgentLine::Note(format!(
                        "Stopped: {}",
                        stop_reason.replace('_', " ")
                    )));
                }
            }
            AcpEvent::Error(message) => {
                self.turn_active = false;
                self.push(AgentLine::Note(message));
            }
            AcpEvent::Stopped(reason) => {
                self.turn_active = false;
                self.permissions.clear();
                self.forms.clear();
                self.ended = Some(reason);
            }
        }
    }
}

impl LunarSchemUi {
    /// Start a found coding assistant; the composer then talks to it. Returns
    /// `false` when it was not found ready by the last look-up.
    pub fn start_coding_assistant(&mut self, assistant_id: &str) -> bool {
        if !self.show_ai_features || !self.assistant.agent.supported {
            return false;
        }
        // After a look-up, only an assistant it found ready may start. Before one
        // (a provider saved from an earlier launch), the catalog names it and the
        // host finds its program itself, reporting back if it is gone.
        let found = match self.assistant.local.detection.as_ref() {
            Some(detection) => detection
                .assistants
                .iter()
                .find(|a| a.id == assistant_id)
                .filter(|a| matches!(a.found, AssistantFound::Ready { .. }))
                .map(|a| (a.id.clone(), a.name.clone(), a.runs)),
            None => lunarschem_assistant::local::LocalCatalog::builtin()
                .ok()
                .and_then(|catalog| {
                    catalog
                        .assistant(assistant_id)
                        .map(|a| (a.id.clone(), a.name.clone(), a.runs))
                }),
        };
        let Some((found_id, found_name, found_runs)) = found else {
            return false;
        };
        // The model picked last time (or while no session was open) is asked
        // for again as soon as the session opens.
        let picked = self
            .assistant
            .settings
            .provider(&format!("assistant.{found_id}"))
            .map(|p| p.model.trim().to_owned())
            .filter(|m| !m.is_empty());
        self.end_coding_assistant();
        self.start_new_saved_chat();
        let working_dir = self.source_path.as_deref().and_then(parent_folder);
        let mut session = AgentSession {
            assistant_id: found_id.clone(),
            name: found_name.clone(),
            runs: found_runs,
            ready: false,
            turn_active: false,
            transcript: Vec::new(),
            permissions: VecDeque::new(),
            forms: VecDeque::new(),
            noted_document: None,
            ended: None,
            dropped: 0,
            models: Vec::new(),
        };
        session.push(AgentLine::Note(format!("Starting {found_name}...")));
        self.assistant.agent.session = Some(session);
        self.platform_requests
            .push(PlatformRequest::AssistantAgentStart {
                assistant_id: found_id,
                working_dir,
            });
        if let Some(model_id) = picked {
            self.platform_requests
                .push(PlatformRequest::AssistantAgentSetModel { model_id });
        }
        true
    }

    /// Pick the model of the active coding assistant. With its session open,
    /// the assistant is asked to switch and the picker follows once it says it
    /// has. Otherwise the pick is kept in the provider and asked for as soon as
    /// a session opens. Returns `false` when the active provider is not a
    /// coding assistant.
    pub fn select_agent_model(&mut self, model_id: &str) -> bool {
        let model_id = model_id.trim();
        let Some(provider) = self
            .assistant
            .settings
            .active
            .clone()
            .and_then(|id| self.assistant.settings.provider_mut(&id))
            .filter(|p| p.is_coding_assistant())
        else {
            return false;
        };
        if model_id.is_empty() {
            return false;
        }
        let assistant_id = provider.id.strip_prefix("assistant.").unwrap_or_default();
        let open = self
            .assistant
            .agent
            .session
            .as_ref()
            .filter(|s| s.assistant_id == assistant_id && s.ended.is_none());
        if !open.is_some_and(|s| s.ready) {
            model_id.clone_into(&mut provider.model);
        }
        if open.is_some() {
            self.platform_requests
                .push(PlatformRequest::AssistantAgentSetModel {
                    model_id: model_id.to_owned(),
                });
        }
        true
    }

    /// Send the composer's text to the open assistant session. The first
    /// prompt, and the first after another document is opened, starts with a
    /// short note on the open schematic (see [`Self::schematic_note`]); the
    /// conversation shows only what the user typed.
    pub fn send_agent_prompt(&mut self) -> Result<(), String> {
        let text = self.assistant.prompt_draft.trim().to_owned();
        let (document, note) = self.schematic_note();
        let Some(session) = self.assistant.agent.session.as_mut() else {
            return Err("no coding assistant is open".to_owned());
        };
        if session.ended.is_some() {
            return Err("this assistant session has ended".to_owned());
        }
        if session.turn_active {
            return Err("the assistant is still answering".to_owned());
        }
        if text.is_empty() {
            return Err("prompt must not be empty".to_owned());
        }
        session.push(AgentLine::You(text.clone()));
        session.turn_active = true;
        let text = if session.noted_document.as_deref() == Some(document.as_str()) {
            text
        } else {
            session.noted_document = Some(document);
            format!("{note}\n\n{text}")
        };
        self.assistant.prompt_draft.clear();
        self.platform_requests
            .push(PlatformRequest::AssistantAgentPrompt { text });
        Ok(())
    }

    /// What a coding assistant is told about the open schematic, and a key
    /// for that document. A coding assistant gets the user's words and
    /// nothing else, so without this a question about "this circuit" may not
    /// lead it to the LunarSchem tools (named `lunarschem` in its session),
    /// which read the open schematic live, unsaved edits included.
    #[must_use]
    pub fn schematic_note(&self) -> (String, String) {
        let source = self.front_source().and_then(|tab| self.source_file(tab));
        if let Some(file) = source {
            let note = format!(
                "[LunarSchem] The user has the source \"{}\" open in LunarSchem. \"This file\" or \"this \
                 module\" means that one. Read the sources with the `lunarschem` tools `hdl_sources_list` and \
                 `hdl_source_read`, which see edits that are not saved, and change them with \
                 `hdl_source_edit`, not on disk, so that the user can review it.",
                file.path
            );
            return (format!("source:{}", file.path), note);
        }
        let active = self.tab_summaries().into_iter().find(|t| t.active);
        let Some(tab) = active else {
            return (
                String::new(),
                "[LunarSchem] No schematic is open in LunarSchem right now.".to_owned(),
            );
        };
        let file = match (&tab.source_path, tab.dirty) {
            (Some(path), false) => format!("saved as {path}"),
            (Some(path), true) => format!("file {path}, with edits not saved yet"),
            (None, _) => "not saved to a file yet".to_owned(),
        };
        let note = format!(
            "[LunarSchem] The user has the schematic \"{}\" open in LunarSchem ({file}). \
             \"This circuit\" or \"the schematic\" means that one. Read it and propose edits \
             with the `lunarschem` tools: they see the open schematic as it is now, unsaved \
             edits included. Its file on disk may be older or missing.",
            tab.title
        );
        (format!("{}:{}", tab.id, tab.title), note)
    }

    /// Stop the assistant's current answer (open permission and form
    /// questions are cancelled).
    pub fn cancel_agent_turn(&mut self) {
        if let Some(session) = self.assistant.agent.session.as_mut()
            && session.ended.is_none()
        {
            session.turn_active = false;
            session.permissions.clear();
            session.forms.clear();
            self.platform_requests
                .push(PlatformRequest::AssistantAgentCancel);
        }
    }

    /// Answer the oldest open permission question: allow this once, or refuse.
    pub fn answer_agent_permission(&mut self, allow: bool) {
        let Some(session) = self.assistant.agent.session.as_mut() else {
            return;
        };
        let Some(ask) = session.permissions.pop_front() else {
            return;
        };
        let option_id = ask
            .choices
            .iter()
            .find(|c| c.allows == allow)
            .map(|c| c.option_id.clone());
        let verb = if allow && option_id.is_some() {
            "Allowed once"
        } else {
            "Refused"
        };
        session.push(AgentLine::Note(format!("{verb}: {}", ask.title)));
        // Refusing with no refuse choice offered is answered as cancelled.
        let option_id = option_id.filter(|_| allow || ask.choices.iter().any(|c| !c.allows));
        self.platform_requests
            .push(PlatformRequest::AssistantAgentPermission {
                request_key: ask.request_key,
                option_id,
            });
    }

    /// Close the assistant session and stop its process.
    pub fn end_coding_assistant(&mut self) {
        if let Some(session) = self.assistant.agent.session.take()
            && session.ended.is_none()
        {
            self.platform_requests
                .push(PlatformRequest::AssistantAgentStop);
        }
    }

    /// Deliver what the host's assistant process sent.
    pub fn handle_agent_events(&mut self, events: Vec<AcpEvent>) {
        let Some(session) = self.assistant.agent.session.as_mut() else {
            return;
        };
        for event in events {
            if let AcpEvent::ModelsOffered { current, models } = &event {
                let ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();
                self.assistant.settings.record_assistant_models(
                    &session.assistant_id,
                    &ids,
                    current.as_deref(),
                );
            }
            session.apply(event);
        }
    }
}

/// The model picker for coding assistant `provider`: the models it offered
/// (the last known list while no session is open), with their names when
/// this session gave them.
pub(crate) fn show_agent_model_picker(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    provider: &AiProvider,
) {
    let choices = provider.model_choices();
    if choices.is_empty() {
        let note = ui.label(
            RichText::new("lists its models once started")
                .small()
                .color(theme.text_muted),
        );
        layout.register_rect("ai.chat.model", note.rect);
        return;
    }
    let names: &[AgentModel] = ui_state
        .assistant
        .agent
        .session
        .as_ref()
        .filter(|s| provider.id.strip_prefix("assistant.") == Some(s.assistant_id.as_str()))
        .map_or(&[], |s| s.models.as_slice());
    let options: Vec<(String, String)> = choices
        .into_iter()
        .map(|id| {
            let name = names
                .iter()
                .find(|m| m.id == id)
                .map_or_else(|| id.clone(), |m| m.name.clone());
            (id, name)
        })
        .collect();
    let mut model = provider.model.clone();
    let picked = Select::new(("ai_chat_model", provider.id.as_str()), &mut model)
        .options(options)
        .fallback_text("Pick a model")
        .width(160.0)
        .show(ui);
    layout.register_rect("ai.chat.model", picked.response.rect);
    if picked.changed {
        ui_state.select_agent_model(&model);
    }
}

fn parent_folder(path: &str) -> Option<String> {
    let cut = path.rfind(['/', '\\'])?;
    path.get(..cut).filter(|p| !p.is_empty()).map(str::to_owned)
}

/// The conversation with the open assistant, drawn in place of the chat.
pub(crate) fn show_agent_conversation(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(session) = ui_state.assistant.agent.session.clone() else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&session.name).strong());
        let state = match (&session.ended, session.ready) {
            (Some(_), _) => "ended",
            (None, false) => "starting",
            (None, true) => session.runs.label(),
        };
        ui.label(RichText::new(state).small().color(theme.text_muted));
        let label = if session.ended.is_some() {
            "Close"
        } else {
            "End session"
        };
        if ui.button(label).clicked() {
            ui_state.end_coding_assistant();
        }
        layout.register("ai.agent.end");
    });
    let edits = if ui_state.ai_auto_mode() {
        "Auto is on, so its edits to this schematic apply straight away."
    } else {
        "Its edits to this schematic wait for your review."
    };
    ui.label(
        RichText::new(format!(
            "{edits} It asks before using its own tools on your files unless you set it not to."
        ))
        .small()
        .color(theme.text_muted),
    );
    layout.register("ai.agent.transcript");
    let style = BubbleStyle {
        compact: ui_state.assistant.settings.compact,
    };
    ui.add_space(style.gap());
    for line in &session.transcript {
        match line {
            AgentLine::You(text) => user_bubble(ui, text, theme, style),
            AgentLine::Agent(text) => {
                answer_bubble(ui, text, theme, style, |ui| {
                    if footer_button(ui, "Copy", theme).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                });
            }
            // An assistant's tool that asks the user a question with choices
            // shows its question as a form (see `agent_form`). When the
            // assistant cannot turn the question into one, or it is cancelled,
            // it tells its model to go on without an answer and reports the
            // tool as failed. Say that, rather than show a bare failure.
            AgentLine::Tool { title, status, .. }
                if status == "failed" && title.trim().eq_ignore_ascii_case("question") =>
            {
                ui.label(
                    RichText::new(format!(
                        "{} asked you a question that was not answered here. It carries \
                         on without an answer; reply in the chat if it needs one.",
                        session.name
                    ))
                    .small()
                    .color(theme.info),
                );
            }
            AgentLine::Tool { title, status, .. } => {
                let failed = status == "failed";
                tool_line(
                    ui,
                    &format!("{title} ({})", status.replace('_', " ")),
                    failed,
                    theme,
                );
            }
            AgentLine::Plan(entries) => {
                for entry in entries {
                    tool_line(ui, &format!("Plan: {entry}"), false, theme);
                }
            }
            AgentLine::Note(text) => {
                ui.label(RichText::new(text).small().color(theme.info));
            }
        }
        ui.add_space(style.gap());
    }
    if let Some(reason) = &session.ended {
        ui.label(RichText::new(reason).small().color(theme.danger));
    }
    if let Some(ask) = session.permissions.front() {
        ui.separator();
        let waiting = session.permissions.len();
        let count = if waiting > 1 {
            format!(" (1 of {waiting})")
        } else {
            String::new()
        };
        ui.label(
            RichText::new(format!("{} asks to: {}{count}", session.name, ask.title))
                .color(theme.warning),
        );
        ui.horizontal(|ui| {
            let can_allow = ask.choices.iter().any(|c| c.allows);
            if ui
                .add_enabled(can_allow, egui::Button::new("Allow once"))
                .clicked()
            {
                ui_state.answer_agent_permission(true);
            }
            layout.register("ai.agent.allow");
            if ui.button("Refuse").clicked() {
                ui_state.answer_agent_permission(false);
            }
            layout.register("ai.agent.refuse");
        });
    }
    show_agent_form(ui_state, ui, theme, layout);
}
