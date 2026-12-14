// SPDX-License-Identifier: GPL-3.0-or-later
//! A conversation with an AI coding assistant found on this computer.
//!
//! The desktop host runs the assistant and speaks the Agent Client Protocol
//! with it; the panel only sends [`PlatformRequest::AssistantAgentStart`] and
//! friends and shows the [`AcpEvent`]s that come back. While a session is
//! open, the panel's composer talks to the assistant instead of the
//! configured chat endpoint. Edits the assistant makes to the schematic
//! arrive as staged proposals, reviewed like any other assistant edit.

use std::collections::VecDeque;

use egui::RichText;
use ferroschem_assistant::acp::{AcpEvent, PermissionChoice};
use ferroschem_assistant::local::{AssistantFound, Runs};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::assistant::bubbles::{
    BubbleStyle, answer_bubble, footer_button, tool_line, user_bubble,
};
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
    /// Why the session ended, once it has.
    pub ended: Option<String>,
    /// Lines dropped from the front to keep the transcript short, so a line's
    /// place in the whole conversation is `dropped` plus its index.
    pub dropped: usize,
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
    fn push(&mut self, line: AgentLine) {
        if self.transcript.len() >= MAX_TRANSCRIPT_LINES {
            self.transcript.remove(0);
            self.dropped = self.dropped.saturating_add(1);
        }
        self.transcript.push(line);
    }

    fn apply(&mut self, event: AcpEvent) {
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
            AcpEvent::TurnEnded { stop_reason } => {
                self.turn_active = false;
                self.permissions.clear();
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
                self.ended = Some(reason);
            }
        }
    }
}

impl FerroSchemUi {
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
            None => ferroschem_assistant::local::LocalCatalog::builtin()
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
            ended: None,
            dropped: 0,
        };
        session.push(AgentLine::Note(format!("Starting {found_name}...")));
        self.assistant.agent.session = Some(session);
        self.platform_requests
            .push(PlatformRequest::AssistantAgentStart {
                assistant_id: found_id,
                working_dir,
            });
        true
    }

    /// Send the composer's text to the open assistant session.
    pub fn send_agent_prompt(&mut self) -> Result<(), String> {
        let text = self.assistant.prompt_draft.trim().to_owned();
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
        self.assistant.prompt_draft.clear();
        self.platform_requests
            .push(PlatformRequest::AssistantAgentPrompt { text });
        Ok(())
    }

    /// Stop the assistant's current answer (open permission questions are refused).
    pub fn cancel_agent_turn(&mut self) {
        if let Some(session) = self.assistant.agent.session.as_mut()
            && session.ended.is_none()
        {
            session.turn_active = false;
            session.permissions.clear();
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
            session.apply(event);
        }
    }
}

fn parent_folder(path: &str) -> Option<String> {
    let cut = path.rfind(['/', '\\'])?;
    path.get(..cut).filter(|p| !p.is_empty()).map(str::to_owned)
}

/// The conversation with the open assistant, drawn in place of the chat.
pub(crate) fn show_agent_conversation(
    ui_state: &mut FerroSchemUi,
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
}
