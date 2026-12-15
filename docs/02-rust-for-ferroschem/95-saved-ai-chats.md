# Chapter 95: Saved AI Chats

Until now a conversation in the Assistant panel lived only in memory: closing the app or pressing
New chat threw it away. This chapter keeps every chat, lets the user find it again in a History
list, continue it, export it to Markdown or delete it, and makes sure no key ever reaches the
saved bytes.

You will learn:

- how a small trait lets one storage design serve a desktop folder and a browser database;
- why an append-only JSON Lines file loses at most one line in a crash;
- how a scrubber acts as a backstop so secrets never reach disk;
- why chat history is not an engine command.

## 1. Where chats live

| App | Place |
| --- | --- |
| Desktop, project open | `<project>/.ferroschem/chats/` (index plus one file per chat) |
| Desktop, no project | the user data folder: `$XDG_DATA_HOME/ferroschem/chats` (or `~/.local/share/...`), `~/Library/Application Support/ferroschem/chats` on macOS, `%APPDATA%\ferroschem\chats` on Windows |
| Web | the existing IndexedDB store: one record `chats_v1` for the index and one record `chat:<id>` per chat |

On the first write into a project, the desktop host also writes `.ferroschem/.gitignore` holding
`*`, so chats never end up in the user's repository by accident.

## 2. One format, two hosts

The format and every rule about it live in the assistant crate
([`crates/assistant/src/chats/mod.rs`](../../crates/assistant/src/chats/mod.rs)), which does no
I/O and builds for wasm32. It talks to storage through a trait:

```rust
pub trait ChatFiles {
    fn read_index(&self) -> Result<Option<Vec<u8>>, String>;
    fn write_index(&mut self, bytes: &[u8]) -> Result<(), String>;
    fn read_chat(&self, id: &str, limit: u64) -> Result<Option<Vec<u8>>, String>;
    fn chat_len(&self, id: &str) -> u64;
    fn append_chat(&mut self, id: &str, bytes: &[u8]) -> Result<(), String>;
    fn delete_chat(&mut self, id: &str) -> Result<(), String>;
    fn chat_ids(&self) -> Vec<String>;
}
```

`ChatStore<F: ChatFiles>` holds the logic: append lines, list with a search, load, delete and
apply the age limit. The desktop app implements the trait over a folder
([`chat_host.rs`](../../apps/ferroschem-desktop/src/hosts/chat_host.rs)); the web app keeps a
`MemoryChatFiles` copy of its records and writes every change through to IndexedDB
([`chats_web.rs`](../../apps/ferroschem-web/src/persist/chats_web.rs)). The tests use
`MemoryChatFiles` too, so the store's rules are tested once for both apps.

The UI never touches storage. It decides *what* to save and *when*, and sends a
`PlatformRequest::ChatStore(ChatStoreRequest)`; each app answers it, the same way it answers file
picks and downloads.

## 3. Append-only lines

A chat file is JSON Lines. Every line has a `line` tag:

```json
{"line":"header","format":1,"chat":{"id":"...","title":"...","provider_id":"...","model":"..."}}
{"line":"message","at":1765700000,"message":{"role":"user","text":"..."}}
{"line":"agent","at":1765700010,"entry":{"type":"agent","text":"..."}}
```

New messages are appended, never rewritten. If the app dies while writing, only the last line is
cut short, and `decode_chat` skips any line it cannot read and counts it in `skipped_lines`. The
small index (`index.json`) is replaced whole through the safe-replace helper in `crates/files`; if
it is missing or damaged, the store rebuilds it from the chat files. A damaged chat file costs only
that chat. Every file carries a format version, and a file from a newer version is refused rather
than misread.

Caps keep a bad file from hurting the app: 4 MiB per chat, 1 MiB per line, 500 chats in the index,
a byte budget for searching message text, and chat ids limited to `[a-z0-9-]` so an id can never
name a path outside the chats folder.

## 4. Never store a key

A chat summary holds the provider id, its display name and the model, nothing else from the
provider's settings: no key, endpoint, header or config file. As a backstop the `Scrubber`
([`scrub.rs`](../../crates/assistant/src/chats/scrub.rs)) walks every JSON value before it is
written and replaces with `[redacted]`:

- bearer tokens and `sk-`-style keys;
- long random-looking runs after words such as key, token, secret or password;
- the exact values of keys the app knows (keychain values and key fields being typed), so even a
  key pasted into a prompt is caught.

The test `keys_never_reach_the_saved_bytes` puts fake keys in a prompt, a tool call's arguments
and the provider fields of the summary, and checks that neither the chat file nor the index
contains them.

## 5. The panel

The History button in the panel header opens the list: title, date, provider and model, a search
box that looks at titles and then message text, and Open, Export and Delete (with a confirm) on
each row. Opening a built-in chat restores its messages into the controller
(`AssistantController::restore_messages`), so the user can carry on and new lines go to the same
file. A coding assistant chat opens read-only, because its session lives in the assistant program
and cannot be resumed from our side. Export uses the existing save dialog on desktop and a download
on the web.

Preferences > AI has "Delete chats older than N days", off by default. When on, the store deletes
expired chats each time the list is read.

## 6. Why not engine commands?

Engine commands act on the open document and are the tools agents may call. A user's chat history
is neither: it is private, spans documents, and should never be readable by an agent through a
tool. So saving and listing live in the UI and host layers, and only a palette entry
("Saved AI Chats") opens the History list.
