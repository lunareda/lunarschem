// SPDX-License-Identifier: GPL-3.0-or-later
//! Saved AI chats in browser storage, beside the other records.
//!
//! Each chat is one record, `chat:<id>`, holding the same JSON Lines text a
//! desktop chat file holds, and `chats_v1` holds the index. Browser storage
//! answers later, so the records are read into memory on the first chat
//! request and the store then works on that copy ([`MemoryChatFiles`]),
//! writing every change through. Requests that come before the copy is
//! complete wait for it.

use std::collections::BTreeSet;

use ferroschem_assistant::chats::scrub::Scrubber;
use ferroschem_assistant::chats::{
    ChatFiles, ChatIndex, ChatStore, ChatStoreRequest, MAX_CHAT_BYTES, MemoryChatFiles,
    is_valid_chat_id,
};
use ferroschem_ui_egui::FerroSchemUi;

use crate::storage_schema::{MAX_STORAGE_RECORD_BYTES, WebStorageBackend, WebStorageChannel};

/// Storage key of the chat index.
pub const KEY_CHAT_INDEX: &str = "chats_v1";
/// Most requests kept while the records are read.
const MAX_WAITING_REQUESTS: usize = 64;

/// Storage key of one chat.
#[must_use]
pub fn chat_storage_key(id: &str) -> String {
    format!("chat:{id}")
}

/// Where the copy of the browser records stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Loading {
    #[default]
    NotStarted,
    Index,
    Chats,
    Done,
}

/// What the records were before a request, to write only what it changed.
struct Snapshot {
    lens: std::collections::BTreeMap<String, usize>,
    index: Option<Vec<u8>>,
}

/// The web app's saved chats.
#[derive(Debug, Default)]
pub struct WebChatHost {
    store: ChatStore<MemoryChatFiles>,
    loading: Loading,
    /// Chat records asked for and not read yet.
    unread: BTreeSet<String>,
    waiting: Vec<ChatStoreRequest>,
}

impl WebChatHost {
    /// Do a request now, or once the records are read.
    pub fn handle(
        &mut self,
        ui: &mut FerroSchemUi,
        request: ChatStoreRequest,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        if self.loading != Loading::Done {
            if self.waiting.len() < MAX_WAITING_REQUESTS {
                self.waiting.push(request);
            }
            if self.loading == Loading::NotStarted {
                self.loading = Loading::Index;
                backend.load_key(KEY_CHAT_INDEX.to_owned(), channel.clone());
            }
            return;
        }
        // Chats only grow or go, so their lengths tell what changed.
        let before = Snapshot {
            lens: self
                .store
                .files
                .chats
                .iter()
                .map(|(id, bytes)| (id.clone(), bytes.len()))
                .collect(),
            index: self.store.files.index.clone(),
        };
        match request {
            ChatStoreRequest::Append { summary, lines, .. } => {
                if let Err(err) = self.store.append(&summary, &lines, &Scrubber::default()) {
                    ui.chat_store_failed(err);
                }
            }
            ChatStoreRequest::List {
                place,
                query,
                retention,
            } => {
                let list = self.store.list(&query, retention);
                ui.deliver_chat_list(&place, &query, Ok(list));
            }
            ChatStoreRequest::Load { id, purpose, .. } => {
                ui.deliver_saved_chat(purpose, self.store.load(&id));
            }
            ChatStoreRequest::Delete { ids, .. } => {
                if let Err(err) = self.store.delete(&ids) {
                    ui.chat_delete_failed(err);
                }
            }
        }
        self.write_through(&before, backend, channel);
    }

    /// Put what changed in memory into browser storage.
    fn write_through(
        &self,
        before: &Snapshot,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        let now = &self.store.files;
        for (id, bytes) in &now.chats {
            if before.lens.get(id) != Some(&bytes.len()) {
                let text = String::from_utf8_lossy(bytes).into_owned();
                backend.put_json(chat_storage_key(id), text, channel.clone());
            }
        }
        for id in before.lens.keys().filter(|id| !now.chats.contains_key(*id)) {
            backend.delete_key(chat_storage_key(id), channel.clone());
        }
        if now.index != before.index
            && let Some(index) = &now.index
        {
            let text = String::from_utf8_lossy(index).into_owned();
            backend.put_json(KEY_CHAT_INDEX.to_owned(), text, channel.clone());
        }
    }

    /// A record read for the chats arrived. Returns `true` when it was one.
    pub fn deliver_record(
        &mut self,
        ui: &mut FerroSchemUi,
        key: &str,
        value: Option<String>,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) -> bool {
        if key == KEY_CHAT_INDEX && self.loading == Loading::Index {
            let index = value
                .filter(|v| v.len() <= MAX_STORAGE_RECORD_BYTES)
                .map(String::into_bytes);
            // A damaged index lists nothing; the chats it named stay stored.
            let ids: Vec<String> = index
                .as_deref()
                .and_then(|bytes| ChatIndex::decode(bytes).ok())
                .map(|i| i.chats.into_iter().map(|c| c.id).collect())
                .unwrap_or_default();
            self.store.files.index = index;
            self.loading = Loading::Chats;
            for id in ids {
                if self.unread.insert(id.clone()) {
                    backend.load_key(chat_storage_key(&id), channel.clone());
                }
            }
        } else if let Some(id) = key.strip_prefix("chat:")
            && self.loading == Loading::Chats
            && self.unread.remove(id)
        {
            if let Some(text) = value
                && is_valid_chat_id(id)
                && text.len() as u64 <= MAX_CHAT_BYTES
            {
                let _ = self.store.files.append_chat(id, text.as_bytes());
            }
        } else {
            return false;
        }
        if self.loading == Loading::Chats && self.unread.is_empty() {
            self.loading = Loading::Done;
            for request in std::mem::take(&mut self.waiting) {
                self.handle(ui, request, backend, channel);
            }
        }
        true
    }
}
