// SPDX-License-Identifier: GPL-3.0-or-later
//! Saved AI chats on disk: one JSON Lines file per chat and an `index.json`,
//! in `.lunarschem/chats` of the project folder, or in the user data folder
//! when the open document has no project.
//!
//! A project's `.lunarschem` folder gets its own `.gitignore` holding `*`, so
//! the chats never end up in the project's repository. Each line is appended
//! on its own, so a crash loses at most the line being written; the index is
//! replaced whole through [`write_file`].

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use lunarschem_assistant::chats::scrub::Scrubber;
use lunarschem_assistant::chats::{
    ChatFiles, ChatPlace, ChatStore, ChatStoreRequest, MAX_LISTED_CHATS, is_valid_chat_id,
};
use lunarschem_files::write_file;
use lunarschem_ui_egui::LunarSchemUi;

const INDEX_FILE: &str = "index.json";
const CHAT_EXTENSION: &str = "jsonl";
/// Most chat files looked at when the index is rebuilt.
const MAX_SCANNED_FILES: usize = MAX_LISTED_CHATS * 2;

/// Chat files in one folder, created on the first write.
#[derive(Debug, Clone)]
pub(crate) struct DirChatFiles {
    dir: PathBuf,
    /// The `.lunarschem` folder of a project, which gets a `.gitignore`.
    ignore_root: Option<PathBuf>,
}

impl DirChatFiles {
    /// The chat folder of `place`, or `None` when there is no user data folder.
    pub(crate) fn for_place(place: &ChatPlace) -> Option<Self> {
        match place {
            ChatPlace::Project(folder) if !folder.trim().is_empty() => {
                Some(Self::in_project(Path::new(folder)))
            }
            _ => user_data_chats_dir().map(|dir| Self {
                dir,
                ignore_root: None,
            }),
        }
    }

    /// `<folder>/.lunarschem/chats`.
    pub(crate) fn in_project(folder: &Path) -> Self {
        let root = folder.join(".lunarschem");
        Self {
            dir: root.join("chats"),
            ignore_root: Some(root),
        }
    }

    fn chat_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.{CHAT_EXTENSION}"))
    }

    fn ensure_dir(&self) -> Result<(), String> {
        fs::create_dir_all(&self.dir)
            .map_err(|e| format!("cannot create {}: {e}", self.dir.display()))?;
        if let Some(root) = &self.ignore_root {
            let ignore = root.join(".gitignore");
            if !ignore.exists() {
                write_file(
                    &ignore,
                    b"# LunarSchem's own files, such as saved AI chats.\n*\n",
                )
                .map_err(|e| format!("cannot write {}: {e}", ignore.display()))?;
            }
        }
        Ok(())
    }
}

fn read_limited(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(Some(bytes))
}

impl ChatFiles for DirChatFiles {
    fn read_index(&self) -> Result<Option<Vec<u8>>, String> {
        let path = self.dir.join(INDEX_FILE);
        let limit = lunarschem_assistant::chats::MAX_INDEX_BYTES + 1;
        read_limited(&path, limit)
    }

    fn write_index(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.ensure_dir()?;
        let path = self.dir.join(INDEX_FILE);
        write_file(&path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    fn read_chat(&self, id: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
        read_limited(&self.chat_path(id), limit)
    }

    fn chat_len(&self, id: &str) -> u64 {
        fs::metadata(self.chat_path(id)).map_or(0, |m| m.len())
    }

    fn append_chat(&mut self, id: &str, bytes: &[u8]) -> Result<(), String> {
        self.ensure_dir()?;
        let path = self.chat_path(id);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        file.write_all(bytes)
            .and_then(|()| file.flush())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    fn delete_chat(&mut self, id: &str) -> Result<(), String> {
        let path = self.chat_path(id);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot delete {}: {e}", path.display())),
        }
    }

    fn chat_ids(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .take(MAX_SCANNED_FILES)
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some(CHAT_EXTENSION) {
                    return None;
                }
                let stem = path.file_stem()?.to_str()?.to_owned();
                is_valid_chat_id(&stem).then_some(stem)
            })
            .collect()
    }
}

/// The user data folder for chats kept outside any project
/// (`$XDG_DATA_HOME/lunarschem/chats` or the platform's equivalent).
pub(crate) fn user_data_chats_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    } else if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(PathBuf::from(xdg))
    } else {
        env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|home| PathBuf::from(home).join(".local").join("share"))
    }?;
    Some(base.join("lunarschem").join("chats"))
}

/// Do one storage request and give the answer to the UI.
pub(crate) fn handle_chat_request(ui: &mut LunarSchemUi, request: ChatStoreRequest) {
    let place = match &request {
        ChatStoreRequest::Append { place, .. }
        | ChatStoreRequest::List { place, .. }
        | ChatStoreRequest::Load { place, .. }
        | ChatStoreRequest::Delete { place, .. } => place.clone(),
    };
    let Some(files) = DirChatFiles::for_place(&place) else {
        let err = "there is no user data folder to save chats in".to_owned();
        match request {
            ChatStoreRequest::List { place, query, .. } => {
                ui.deliver_chat_list(&place, &query, Err(err));
            }
            ChatStoreRequest::Load { purpose, .. } => ui.deliver_saved_chat(purpose, Err(err)),
            ChatStoreRequest::Append { .. } => ui.chat_store_failed(err),
            ChatStoreRequest::Delete { .. } => ui.chat_delete_failed(err),
        }
        return;
    };
    let mut store = ChatStore::new(files);
    match request {
        ChatStoreRequest::Append { summary, lines, .. } => {
            if let Err(err) = store.append(&summary, &lines, &Scrubber::default()) {
                ui.chat_store_failed(err);
            }
        }
        ChatStoreRequest::List {
            place,
            query,
            retention,
        } => {
            let list = store.list(&query, retention);
            ui.deliver_chat_list(&place, &query, Ok(list));
        }
        ChatStoreRequest::Load { id, purpose, .. } => {
            ui.deliver_saved_chat(purpose, store.load(&id));
        }
        ChatStoreRequest::Delete { ids, .. } => {
            if let Err(err) = store.delete(&ids) {
                ui.chat_delete_failed(err);
            }
        }
    }
}

#[cfg(test)]
mod tests;
