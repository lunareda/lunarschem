// SPDX-License-Identifier: GPL-3.0-or-later
//! Saved AI chats: what a chat holds, how it is written, and the list of chats.
//!
//! Each chat is one JSON Lines file: a header line naming the chat, then one
//! line per message, appended as the conversation goes on. A crash while
//! writing loses at most the line being written, and reading skips a damaged
//! line instead of losing the chat. A small index (`index.json`) lists the chats
//! for the History view; it is replaced whole, and rebuilt from the chat files
//! when it is missing or damaged. Every line and the index carry a format
//! version.
//!
//! This module does no I/O. A host gives [`ChatStore`] its storage through
//! [`ChatFiles`]: a folder on the desktop (`.lunarschem/chats` in the project,
//! or the user data folder), browser storage on the web. Whatever is written
//! passes the [`scrub`] guard first, so nothing key-shaped reaches storage.

pub mod export;
pub mod scrub;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::ChatMessage;
use scrub::Scrubber;

/// Version of the chat line and index formats.
pub const CHAT_FORMAT_VERSION: u32 = 1;
/// Largest saved chat, in bytes. Past it, new messages are not saved.
pub const MAX_CHAT_BYTES: u64 = 4 * 1024 * 1024;
/// Longest single line read back; a longer one counts as damaged.
pub const MAX_CHAT_LINE_BYTES: usize = 1024 * 1024;
/// Most chats the index lists; the oldest drop off the list.
pub const MAX_LISTED_CHATS: usize = 500;
/// Largest index read back.
pub const MAX_INDEX_BYTES: u64 = 2 * 1024 * 1024;
/// Most bytes read from chat files for one search.
pub const MAX_SEARCH_BYTES: u64 = 64 * 1024 * 1024;
/// Most characters of a chat title.
pub const MAX_TITLE_CHARS: usize = 80;
/// Longest chat id; ids are also file names.
const MAX_CHAT_ID_CHARS: usize = 64;

/// Which conversation a chat is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatKind {
    /// The built-in chat with a configured endpoint or local runner.
    BuiltIn,
    /// A coding assistant found on this computer.
    CodingAssistant { assistant_id: String },
}

/// What the History list shows of a chat; also the chat file's header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    /// Unix seconds.
    pub created: u64,
    /// Unix seconds of the last saved message.
    pub updated: u64,
    #[serde(default)]
    pub provider_id: String,
    /// The provider's display name when the chat was saved.
    #[serde(default)]
    pub provider_name: String,
    #[serde(default)]
    pub model: String,
    pub kind: ChatKind,
    /// Messages saved so far.
    #[serde(default)]
    pub messages: usize,
}

/// One line of a coding assistant's transcript, as the panel shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEntry {
    You { text: String },
    Agent { text: String },
    Tool { title: String, status: String },
    Plan { entries: Vec<String> },
    Note { text: String },
}

/// One line of a chat file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "line", rename_all = "snake_case")]
pub enum ChatLine {
    Header { format: u32, chat: ChatSummary },
    Message { at: u64, message: ChatMessage },
    Agent { at: u64, entry: AgentEntry },
}

/// A chat read back from storage.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedChat {
    pub summary: Option<ChatSummary>,
    /// Built-in chat messages, in order.
    pub messages: Vec<ChatMessage>,
    /// Coding assistant transcript lines, in order.
    pub agent: Vec<AgentEntry>,
    /// Lines that could not be read and were skipped.
    pub skipped_lines: usize,
}

impl SavedChat {
    /// Every saved line's text, for search and export.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let messages = self.messages.iter().flat_map(|m| {
            std::iter::once(m.text.as_str())
                .chain(m.tool_calls.iter().map(|c| c.name.as_str()))
                .chain(m.tool_results.iter().map(|r| r.name.as_str()))
        });
        let agent = self.agent.iter().flat_map(|e| -> Vec<&str> {
            match e {
                AgentEntry::You { text }
                | AgentEntry::Agent { text }
                | AgentEntry::Note { text } => {
                    vec![text.as_str()]
                }
                AgentEntry::Tool { title, .. } => vec![title.as_str()],
                AgentEntry::Plan { entries } => entries.iter().map(String::as_str).collect(),
            }
        });
        messages.chain(agent)
    }
}

impl ChatLine {
    /// Encode as one line of JSON ending in a newline, scrubbed of anything
    /// key-shaped and of the `known` secret values.
    #[must_use]
    pub fn encode(&self, known: &Scrubber) -> Option<String> {
        let mut value = serde_json::to_value(self).ok()?;
        known.value(&mut value);
        let mut line = serde_json::to_string(&value).ok()?;
        line.push('\n');
        Some(line)
    }
}

/// A chat id: lower-case letters, digits and dashes, so it is a safe file name.
#[must_use]
pub fn is_valid_chat_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_CHAT_ID_CHARS
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
}

/// A new chat id from the time and a number that differs between chats.
#[must_use]
pub fn new_chat_id(now_secs: u64, salt: u64) -> String {
    format!("{now_secs:010}-{:04x}", salt & 0xffff)
}

/// A chat title from its first prompt: the first line, trimmed and shortened.
#[must_use]
pub fn chat_title(prompt: &str) -> String {
    let line = prompt
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("New chat");
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= MAX_TITLE_CHARS {
        return words;
    }
    let mut short: String = words.chars().take(MAX_TITLE_CHARS - 3).collect();
    short.push_str("...");
    short
}

/// Read a chat file. Damaged lines are skipped and counted; a chat with no
/// readable header, or written by a newer format, is refused.
pub fn decode_chat(bytes: &[u8]) -> Result<SavedChat, String> {
    let mut chat = SavedChat::default();
    let mut newest = 0u64;
    for raw in bytes.split(|&b| b == b'\n') {
        if raw.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let parsed = (raw.len() <= MAX_CHAT_LINE_BYTES)
            .then(|| serde_json::from_slice::<ChatLine>(raw).ok())
            .flatten();
        match parsed {
            Some(ChatLine::Header { format, chat: head }) if chat.summary.is_none() => {
                if format > CHAT_FORMAT_VERSION {
                    return Err(format!(
                        "this chat was saved by a newer LunarSchem (format {format})"
                    ));
                }
                if !is_valid_chat_id(&head.id) {
                    return Err("this chat file names no valid chat id".to_owned());
                }
                newest = newest.max(head.updated);
                chat.summary = Some(head);
            }
            Some(ChatLine::Message { at, message }) if chat.summary.is_some() => {
                newest = newest.max(at);
                chat.messages.push(message);
            }
            Some(ChatLine::Agent { at, entry }) if chat.summary.is_some() => {
                newest = newest.max(at);
                chat.agent.push(entry);
            }
            _ => chat.skipped_lines = chat.skipped_lines.saturating_add(1),
        }
    }
    let count = chat.messages.len() + chat.agent.len();
    let Some(summary) = chat.summary.as_mut() else {
        return Err("this chat file has no readable header".to_owned());
    };
    summary.updated = newest;
    summary.messages = count;
    Ok(chat)
}

/// The list of chats, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatIndex {
    pub format: u32,
    pub chats: Vec<ChatSummary>,
}

impl Default for ChatIndex {
    fn default() -> Self {
        Self {
            format: CHAT_FORMAT_VERSION,
            chats: Vec::new(),
        }
    }
}

impl ChatIndex {
    /// Read an index; entries with a bad id are dropped.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_INDEX_BYTES {
            return Err("chat index is too large".to_owned());
        }
        let raw: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("damaged chat index: {e}"))?;
        let format = raw.get("format").and_then(Value::as_u64).unwrap_or(0);
        if format == 0 || format > u64::from(CHAT_FORMAT_VERSION) {
            return Err(format!("unsupported chat index format {format}"));
        }
        // One damaged entry costs only itself.
        let chats = raw
            .get("chats")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| serde_json::from_value::<ChatSummary>(v.clone()).ok())
            .filter(|c| is_valid_chat_id(&c.id))
            .collect();
        let mut index = Self {
            format: CHAT_FORMAT_VERSION,
            chats,
        };
        index.tidy();
        Ok(index)
    }

    /// Encode, scrubbed like the chat lines.
    #[must_use]
    pub fn encode(&self, known: &Scrubber) -> Vec<u8> {
        let Ok(mut value) = serde_json::to_value(self) else {
            return Vec::new();
        };
        known.value(&mut value);
        serde_json::to_vec_pretty(&value).unwrap_or_default()
    }

    /// Put `summary` in place of the entry with its id, or add it.
    pub fn upsert(&mut self, summary: ChatSummary) {
        self.chats.retain(|c| c.id != summary.id);
        self.chats.push(summary);
        self.tidy();
    }

    /// Newest first, one entry per id, at most [`MAX_LISTED_CHATS`].
    fn tidy(&mut self) {
        self.chats
            .sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.id.cmp(&a.id)));
        let mut seen = std::collections::BTreeSet::new();
        self.chats.retain(|c| seen.insert(c.id.clone()));
        self.chats.truncate(MAX_LISTED_CHATS);
    }
}

/// Storage for chats, given by each host. Ids reaching it are always valid
/// ([`is_valid_chat_id`]).
pub trait ChatFiles {
    /// The index, or `None` when there is none yet.
    fn read_index(&self) -> Result<Option<Vec<u8>>, String>;
    /// Replace the index whole.
    fn write_index(&mut self, bytes: &[u8]) -> Result<(), String>;
    /// A chat's bytes, at most `limit` of them, or `None` when there is no such chat.
    fn read_chat(&self, id: &str, limit: u64) -> Result<Option<Vec<u8>>, String>;
    /// The size of a chat in bytes (0 when it does not exist).
    fn chat_len(&self, id: &str) -> u64;
    /// Add `bytes` to the end of a chat, creating it.
    fn append_chat(&mut self, id: &str, bytes: &[u8]) -> Result<(), String>;
    /// Remove a chat; removing one that is gone succeeds.
    fn delete_chat(&mut self, id: &str) -> Result<(), String>;
    /// Ids of the stored chats, for rebuilding a lost index.
    fn chat_ids(&self) -> Vec<String>;
}

/// Saved chats over a host's [`ChatFiles`].
#[derive(Debug, Default)]
pub struct ChatStore<F> {
    pub files: F,
}

impl<F: ChatFiles> ChatStore<F> {
    pub const fn new(files: F) -> Self {
        Self { files }
    }

    /// Save `lines` at the end of the chat `summary` names, starting the file
    /// with its header when it is new, and update the index.
    ///
    /// Each line is written whole on its own, so a crash loses at most the one
    /// being written. A chat that would grow past [`MAX_CHAT_BYTES`] is left
    /// as it is and an error says so.
    pub fn append(
        &mut self,
        summary: &ChatSummary,
        lines: &[ChatLine],
        known: &Scrubber,
    ) -> Result<(), String> {
        if !is_valid_chat_id(&summary.id) {
            return Err(format!("`{}` is not a chat id", summary.id));
        }
        let id = summary.id.as_str();
        let size = self.files.chat_len(id);
        let mut encoded = Vec::with_capacity(lines.len() + 1);
        if size == 0 {
            let header = ChatLine::Header {
                format: CHAT_FORMAT_VERSION,
                chat: summary.clone(),
            };
            encoded.extend(header.encode(known));
        }
        encoded.extend(lines.iter().filter_map(|l| l.encode(known)));
        let added: u64 = encoded.iter().map(|l| l.len() as u64).sum();
        if size.saturating_add(added) > MAX_CHAT_BYTES {
            return Err("this chat is too long to save more; start a new chat".to_owned());
        }
        // Read before writing, so a rebuilt index does not count these lines twice.
        let mut index = self.index();
        for line in &encoded {
            self.files.append_chat(id, line.as_bytes())?;
        }
        let mut entry = summary.clone();
        entry.messages = index
            .chats
            .iter()
            .find(|c| c.id == id)
            .map_or(0, |c| c.messages)
            .saturating_add(lines.len());
        index.upsert(entry);
        self.files.write_index(&index.encode(known))
    }

    /// The index, rebuilt from the chat files when it is missing or damaged.
    pub fn index(&self) -> ChatIndex {
        match self.files.read_index() {
            Ok(Some(bytes)) => {
                if let Ok(index) = ChatIndex::decode(&bytes) {
                    return index;
                }
            }
            Ok(None) => {}
            Err(_) => return ChatIndex::default(),
        }
        self.rebuild_index()
    }

    fn rebuild_index(&self) -> ChatIndex {
        let mut index = ChatIndex::default();
        for id in self.files.chat_ids() {
            if let Ok(chat) = self.load(&id)
                && let Some(summary) = chat.summary
            {
                index.chats.push(summary);
            }
        }
        index.tidy();
        index
    }

    /// The chats to list, newest first. Chats not updated for `retention`
    /// (`now` and a number of days) are deleted first. A non-empty `query`
    /// keeps the chats whose title or text contains it, ignoring case.
    pub fn list(&mut self, query: &str, retention: Option<(u64, u32)>) -> Vec<ChatSummary> {
        let mut index = self.index();
        if let Some((now, days)) = retention {
            let expired: Vec<String> = index
                .chats
                .iter()
                .filter(|c| export::is_expired(c, now, days))
                .map(|c| c.id.clone())
                .collect();
            if !expired.is_empty() {
                let _ = self.delete(&expired);
                index = self.index();
            }
        }
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return index.chats;
        }
        let mut budget = MAX_SEARCH_BYTES;
        index
            .chats
            .into_iter()
            .filter(|summary| {
                if summary.title.to_lowercase().contains(&needle) {
                    return true;
                }
                let len = self.files.chat_len(&summary.id).min(MAX_CHAT_BYTES);
                if len > budget {
                    return false;
                }
                budget -= len;
                self.load(&summary.id)
                    .is_ok_and(|chat| export::chat_contains(&chat, &needle))
            })
            .collect()
    }

    /// Read one chat back.
    pub fn load(&self, id: &str) -> Result<SavedChat, String> {
        if !is_valid_chat_id(id) {
            return Err(format!("`{id}` is not a chat id"));
        }
        let bytes = self
            .files
            .read_chat(id, MAX_CHAT_BYTES)?
            .ok_or_else(|| "this chat is no longer saved".to_owned())?;
        decode_chat(&bytes)
    }

    /// Delete chats and their index entries.
    pub fn delete(&mut self, ids: &[String]) -> Result<(), String> {
        let mut index = self.index();
        let mut first_err = None;
        for id in ids.iter().filter(|id| is_valid_chat_id(id)) {
            match self.files.delete_chat(id) {
                Ok(()) => index.chats.retain(|c| &c.id != id),
                Err(err) => {
                    first_err.get_or_insert(err);
                }
            }
        }
        self.files
            .write_index(&index.encode(&Scrubber::default()))?;
        first_err.map_or(Ok(()), Err)
    }
}

/// [`ChatFiles`] kept in memory: the web app's copy of its browser records,
/// and the tests' storage.
#[derive(Debug, Clone, Default)]
pub struct MemoryChatFiles {
    pub index: Option<Vec<u8>>,
    pub chats: std::collections::BTreeMap<String, Vec<u8>>,
}

impl ChatFiles for MemoryChatFiles {
    fn read_index(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.index.clone())
    }

    fn write_index(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.index = Some(bytes.to_vec());
        Ok(())
    }

    fn read_chat(&self, id: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
        Ok(self.chats.get(id).map(|bytes| {
            let end = usize::try_from(limit)
                .unwrap_or(usize::MAX)
                .min(bytes.len());
            bytes.get(..end).unwrap_or_default().to_vec()
        }))
    }

    fn chat_len(&self, id: &str) -> u64 {
        self.chats.get(id).map_or(0, |b| b.len() as u64)
    }

    fn append_chat(&mut self, id: &str, bytes: &[u8]) -> Result<(), String> {
        self.chats
            .entry(id.to_owned())
            .or_default()
            .extend_from_slice(bytes);
        Ok(())
    }

    fn delete_chat(&mut self, id: &str) -> Result<(), String> {
        self.chats.remove(id);
        Ok(())
    }

    fn chat_ids(&self) -> Vec<String> {
        self.chats.keys().cloned().collect()
    }
}

/// Where a chat is kept: in the open project's folder or in the user data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatPlace {
    /// The user data folder (desktop) or browser storage (web).
    UserData,
    /// `<folder>/.lunarschem/chats` of a project folder.
    Project(String),
}

/// What a History action needs a chat for once it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatLoadPurpose {
    Open,
    Export,
}

/// Storage work the UI asks a host to do.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatStoreRequest {
    /// Save new lines of a chat ([`ChatStore::append`]). The lines are already
    /// scrubbed of the session's secret values; the store scrubs them again.
    Append {
        place: ChatPlace,
        summary: ChatSummary,
        lines: Vec<ChatLine>,
    },
    /// List the chats ([`ChatStore::list`]); `retention` is `(now, days)`.
    List {
        place: ChatPlace,
        query: String,
        retention: Option<(u64, u32)>,
    },
    /// Read one chat back.
    Load {
        place: ChatPlace,
        id: String,
        purpose: ChatLoadPurpose,
    },
    /// Delete chats.
    Delete { place: ChatPlace, ids: Vec<String> },
}

// JSON values compare as equal or not; nothing in a request is a float that
// could be NaN.
impl Eq for ChatStoreRequest {}

#[cfg(test)]
mod tests;
