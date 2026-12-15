// SPDX-License-Identifier: GPL-3.0-or-later
//! Saved chats: the panel saves each conversation as it goes, and History
//! lists, reopens, exports and deletes them.
//!
//! The UI decides what to save and when; the host does the storage through
//! [`PlatformRequest::ChatStore`], answered by [`FerroSchemUi::deliver_chat_list`],
//! [`FerroSchemUi::deliver_saved_chat`] and [`FerroSchemUi::chat_store_failed`].
//! Chats live with the project (its `ferroschem.toml` folder) when the
//! document has one, else in the user data folder; on the web, in browser
//! storage. Keys never go with them: the lines are scrubbed of the session's
//! secret values here, and of anything key-shaped again by the store.
//!
//! Saved chats are not engine commands. The engine holds one document's
//! session and does no storage, and its commands are tools agents may call;
//! the user's chat history is neither, so it stays in the UI and host layers.

use ferroschem_assistant::chats::export::{chat_to_markdown, export_file_name};
use ferroschem_assistant::chats::scrub::Scrubber;
use ferroschem_assistant::chats::{
    AgentEntry, ChatKind, ChatLine, ChatLoadPurpose, ChatPlace, ChatStoreRequest, ChatSummary,
    SavedChat, chat_title, new_chat_id,
};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::assistant::agent::AgentLine;

/// The chat being saved as the conversation goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CurrentChat {
    pub place: ChatPlace,
    pub summary: ChatSummary,
    /// Built-in messages or coding assistant lines (counted from the session's
    /// start) already saved.
    pub saved: usize,
}

/// History view and saving state of the assistant panel.
#[derive(Debug, Default)]
pub struct ChatHistoryUiState {
    pub(crate) current: Option<CurrentChat>,
    next_salt: u64,
    /// History is shown in place of the conversation.
    pub open: bool,
    pub query: String,
    /// Saved chats as last listed; `None` while the host is reading them.
    pub list: Option<Vec<ChatSummary>>,
    /// Query and place of the list asked for last; older answers are dropped.
    listed: Option<(ChatPlace, String)>,
    /// The chat whose Delete waits for a confirmation.
    pub confirm_delete: Option<String>,
    /// An old coding assistant transcript shown read-only.
    pub viewing: Option<SavedChat>,
    /// Preferences > AI: delete chats not updated for this many days.
    pub retention_days: Option<u32>,
    /// The last storage problem, shown in History.
    pub problem: Option<String>,
    /// Saving stopped for the current chat (too long, or storage failed).
    paused: bool,
}

impl ChatHistoryUiState {
    /// Id of the chat the conversation is being saved into, once it has one.
    #[must_use]
    pub fn saved_chat_id(&self) -> Option<&str> {
        self.current.as_ref().map(|c| c.summary.id.as_str())
    }
}

impl FerroSchemUi {
    /// Preferences > AI's age limit for saved chats, as stored; out-of-range
    /// values are brought within it.
    pub fn set_chat_retention_days(&mut self, days: Option<u32>) {
        self.assistant.history.retention_days = days
            .filter(|d| *d > 0)
            .map(|d| d.min(crate::assistant::history_view::MAX_RETENTION_DAYS));
    }

    /// Where chats of the open document are kept.
    #[must_use]
    pub fn chat_place(&self) -> ChatPlace {
        self.project_folder()
            .map_or(ChatPlace::UserData, ChatPlace::Project)
    }

    /// Save what the conversation gained since the last call. Called every frame;
    /// it asks for storage only when there is something new.
    pub fn save_chat_progress(&mut self) {
        if !self.show_ai_features {
            return;
        }
        if let Some(agent) = self.assistant.agent.session.as_ref() {
            // Lines still changing (an answer coming in, a tool running) are
            // saved once the turn ends.
            if agent.turn_active {
                return;
            }
            let entries: Vec<(usize, AgentEntry)> = agent
                .transcript
                .iter()
                .enumerate()
                .map(|(i, line)| (agent.dropped.saturating_add(i), agent_entry(line)))
                .collect();
            let total = agent.dropped.saturating_add(agent.transcript.len());
            let kind = ChatKind::CodingAssistant {
                assistant_id: agent.assistant_id.clone(),
            };
            let name = agent.name.clone();
            let first_prompt = agent.transcript.iter().find_map(|l| match l {
                AgentLine::You(text) => Some(text.clone()),
                _ => None,
            });
            self.save_lines(kind, total, first_prompt, &name, "", |saved, now| {
                entries
                    .into_iter()
                    .filter(|(i, _)| *i >= saved)
                    .map(|(_, entry)| ChatLine::Agent { at: now, entry })
                    .collect()
            });
            return;
        }
        let messages = self.assistant.session.messages();
        let total = messages.len();
        let first_prompt = messages
            .iter()
            .find(|m| m.role == ferroschem_assistant::Role::User)
            .map(|m| m.text.clone());
        let provider = self.assistant.settings.active_provider();
        let name = provider.map(|p| p.name.clone()).unwrap_or_default();
        let model = provider
            .map(|p| p.model.clone())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| self.assistant.session.config.model.clone());
        let messages = messages.to_vec();
        self.save_lines(
            ChatKind::BuiltIn,
            total,
            first_prompt,
            &name,
            &model,
            |saved, now| {
                messages
                    .into_iter()
                    .skip(saved)
                    .map(|message| ChatLine::Message { at: now, message })
                    .collect()
            },
        );
    }

    fn save_lines(
        &mut self,
        kind: ChatKind,
        total: usize,
        first_prompt: Option<String>,
        provider_name: &str,
        model: &str,
        new_lines: impl FnOnce(usize, u64) -> Vec<ChatLine>,
    ) {
        let history = &mut self.assistant.history;
        if history
            .current
            .as_ref()
            .is_some_and(|c| c.summary.kind != kind || c.saved > total)
        {
            history.current = None;
            history.paused = false;
        }
        let saved = history.current.as_ref().map_or(0, |c| c.saved);
        // Nothing new, or no prompt yet: an empty chat is not worth a file.
        if saved >= total || history.paused {
            return;
        }
        let Some(first_prompt) = first_prompt else {
            return;
        };
        let now = (self.clock)();
        let known = self.chat_scrubber();
        if self.assistant.history.current.is_none() {
            let salt = self.assistant.history.next_salt;
            self.assistant.history.next_salt = salt.wrapping_add(1);
            let provider_id = self.assistant.settings.active.clone().unwrap_or_default();
            let mut summary = ChatSummary {
                id: new_chat_id(now, salt),
                title: chat_title(&first_prompt),
                created: now,
                updated: now,
                provider_id,
                provider_name: provider_name.to_owned(),
                model: model.to_owned(),
                kind,
                messages: 0,
            };
            // A prompt or a model field may hold one of the session's keys.
            for field in [
                &mut summary.title,
                &mut summary.provider_id,
                &mut summary.provider_name,
                &mut summary.model,
            ] {
                known.string(field);
            }
            self.assistant.history.current = Some(CurrentChat {
                place: self.chat_place(),
                summary,
                saved: 0,
            });
        }
        let Some(current) = self.assistant.history.current.as_mut() else {
            return;
        };
        let mut lines = new_lines(current.saved, now);
        // The session's own keys come out here; the store removes anything
        // else key-shaped.
        for line in &mut lines {
            scrub_line(line, &known);
        }
        current.saved = total;
        current.summary.updated = now;
        let request = ChatStoreRequest::Append {
            place: current.place.clone(),
            summary: current.summary.clone(),
            lines,
        };
        self.platform_requests
            .push(PlatformRequest::ChatStore(request));
        // An open History list shows the chat as it is now.
        if self.assistant.history.open {
            self.request_chat_list();
        }
    }

    /// Exact secret values this session holds, for scrubbing.
    fn chat_scrubber(&self) -> Scrubber {
        let mut values: Vec<String> = self
            .assistant
            .secrets
            .values()
            .map(|s| s.expose().to_owned())
            .collect();
        values.push(self.assistant.api_key_draft.clone());
        values.extend(self.assistant.key_drafts.values().cloned());
        Scrubber::with_known(values)
    }

    /// The next message starts a new saved chat.
    pub(crate) fn start_new_saved_chat(&mut self) {
        let history = &mut self.assistant.history;
        history.current = None;
        history.paused = false;
        history.viewing = None;
        history.open = false;
    }

    /// Show or hide History; showing it lists the chats again.
    pub fn toggle_chat_history(&mut self) {
        let open = !self.assistant.history.open;
        self.assistant.history.open = open;
        self.assistant.history.confirm_delete = None;
        if open {
            self.request_chat_list();
        }
    }

    /// Ask the host for the chats matching the search box.
    pub fn request_chat_list(&mut self) {
        let place = self.chat_place();
        let query = self.assistant.history.query.trim().to_owned();
        let retention = self
            .assistant
            .history
            .retention_days
            .map(|days| ((self.clock)(), days));
        self.assistant.history.listed = Some((place.clone(), query.clone()));
        self.platform_requests
            .push(PlatformRequest::ChatStore(ChatStoreRequest::List {
                place,
                query,
                retention,
            }));
    }

    /// The host's answer to a list request. Answers to an older query are dropped.
    pub fn deliver_chat_list(
        &mut self,
        place: &ChatPlace,
        query: &str,
        result: Result<Vec<ChatSummary>, String>,
    ) {
        let history = &mut self.assistant.history;
        if history
            .listed
            .as_ref()
            .is_some_and(|(p, q)| p != place || q != query)
        {
            return;
        }
        match result {
            Ok(list) => {
                history.list = Some(list);
                history.problem = None;
            }
            Err(err) => {
                history.list = Some(Vec::new());
                history.problem = Some(err);
            }
        }
    }

    /// Ask the host to read a chat for opening or export.
    pub fn request_saved_chat(&mut self, id: &str, purpose: ChatLoadPurpose) {
        let place = self.chat_place();
        self.platform_requests
            .push(PlatformRequest::ChatStore(ChatStoreRequest::Load {
                place,
                id: id.to_owned(),
                purpose,
            }));
    }

    /// The host's answer to a read: open the chat or export it.
    pub fn deliver_saved_chat(
        &mut self,
        purpose: ChatLoadPurpose,
        result: Result<SavedChat, String>,
    ) {
        let chat = match result {
            Ok(chat) => chat,
            Err(err) => {
                self.assistant.history.problem = Some(err);
                return;
            }
        };
        let Some(summary) = chat.summary.clone() else {
            return;
        };
        match purpose {
            ChatLoadPurpose::Export => {
                let text = chat_to_markdown(&chat);
                self.platform_requests
                    .push(PlatformRequest::ExportChatMarkdown {
                        suggested_name: export_file_name(&summary),
                        text,
                    });
            }
            ChatLoadPurpose::Open => self.open_saved_chat(chat, summary),
        }
    }

    fn open_saved_chat(&mut self, chat: SavedChat, summary: ChatSummary) {
        self.stop_assistant_turn();
        self.assistant.last_error = None;
        let place = self.chat_place();
        match summary.kind {
            ChatKind::BuiltIn => {
                self.end_coding_assistant();
                self.assistant.session.restore_messages(chat.messages);
                let saved = self.assistant.session.messages().len();
                let history = &mut self.assistant.history;
                // Messages added from here are saved into the same chat.
                history.current = Some(CurrentChat {
                    place,
                    summary,
                    saved,
                });
                history.paused = false;
                history.viewing = None;
                history.open = false;
                self.assistant.status_note = Some("Reopened a saved chat".to_owned());
            }
            ChatKind::CodingAssistant { .. } => {
                // A coding assistant's own session is gone with its process,
                // so its transcript is shown to read only.
                let history = &mut self.assistant.history;
                history.viewing = Some(chat);
                history.open = false;
            }
        }
    }

    /// Delete a saved chat (after the user confirmed it).
    pub fn delete_saved_chat(&mut self, id: &str) {
        let place = self.chat_place();
        let history = &mut self.assistant.history;
        history.confirm_delete = None;
        if let Some(list) = history.list.as_mut() {
            list.retain(|c| c.id != id);
        }
        if history.current.as_ref().is_some_and(|c| c.summary.id == id) {
            history.current = None;
        }
        if history
            .viewing
            .as_ref()
            .and_then(|v| v.summary.as_ref())
            .is_some_and(|s| s.id == id)
        {
            history.viewing = None;
        }
        self.platform_requests
            .push(PlatformRequest::ChatStore(ChatStoreRequest::Delete {
                place,
                ids: vec![id.to_owned()],
            }));
    }

    /// A delete failed: the list is read again to show what is still saved.
    pub fn chat_delete_failed(&mut self, err: String) {
        self.assistant.history.problem = Some(err);
        if self.assistant.history.open {
            self.request_chat_list();
        }
    }

    /// A save failed. Saving pauses for this chat so the failure is not
    /// repeated on every message; New chat tries again.
    pub fn chat_store_failed(&mut self, err: String) {
        self.assistant.history.paused = true;
        self.assistant.status_note = Some(format!("This chat is not being saved: {err}"));
        self.assistant.history.problem = Some(err);
    }
}

/// A transcript line as it is saved.
fn agent_entry(line: &AgentLine) -> AgentEntry {
    match line {
        AgentLine::You(text) => AgentEntry::You { text: text.clone() },
        AgentLine::Agent(text) => AgentEntry::Agent { text: text.clone() },
        AgentLine::Tool { title, status, .. } => AgentEntry::Tool {
            title: title.clone(),
            status: status.clone(),
        },
        AgentLine::Plan(entries) => AgentEntry::Plan {
            entries: entries.clone(),
        },
        AgentLine::Note(text) => AgentEntry::Note { text: text.clone() },
    }
}

fn scrub_line(line: &mut ChatLine, known: &Scrubber) {
    let Ok(mut value) = serde_json::to_value(&*line) else {
        return;
    };
    known.value(&mut value);
    if let Ok(clean) = serde_json::from_value(value) {
        *line = clean;
    }
}
