// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::scrub::Scrubber;
use super::*;
use crate::protocol::{ToolCall, ToolResult};

fn summary(id: &str, updated: u64) -> ChatSummary {
    ChatSummary {
        id: id.to_owned(),
        title: "Explain this circuit".to_owned(),
        created: updated,
        updated,
        provider_id: "endpoint.1".to_owned(),
        provider_name: "My endpoint".to_owned(),
        model: "small-model".to_owned(),
        kind: ChatKind::BuiltIn,
        messages: 0,
    }
}

fn turn(at: u64) -> Vec<ChatLine> {
    vec![
        ChatLine::Message {
            at,
            message: ChatMessage::user("Explain this circuit"),
        },
        ChatLine::Message {
            at,
            message: ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "call_1".to_owned(),
                    name: "net_list".to_owned(),
                    arguments: json!({}),
                }],
            ),
        },
        ChatLine::Message {
            at,
            message: ChatMessage::tool_results(vec![ToolResult {
                tool_call_id: "call_1".to_owned(),
                name: "net_list".to_owned(),
                is_error: false,
                content: json!({ "nets": ["in", "out", "0"] }),
            }]),
        },
        ChatLine::Message {
            at: at + 5,
            message: ChatMessage::assistant("An RC low-pass filter.", Vec::new()),
        },
    ]
}

#[test]
fn chat_round_trips_through_its_file_and_the_index() -> Result<(), String> {
    let mut store = ChatStore::new(MemoryChatFiles::default());
    let none = Scrubber::default();
    let lines = turn(1_000);
    // Two appends, as the panel saves a prompt and then its answer.
    store.append(&summary("0000001000-0001", 1_000), &lines[..1], &none)?;
    store.append(&summary("0000001000-0001", 1_005), &lines[1..], &none)?;
    let agent = ChatSummary {
        kind: ChatKind::CodingAssistant {
            assistant_id: "helper".to_owned(),
        },
        ..summary("0000002000-0002", 2_000)
    };
    let entries = vec![
        AgentEntry::You {
            text: "Rename the nets".to_owned(),
        },
        AgentEntry::Tool {
            title: "Edit file".to_owned(),
            status: "completed".to_owned(),
        },
    ];
    let agent_lines: Vec<ChatLine> = entries
        .iter()
        .map(|entry| ChatLine::Agent {
            at: 2_000,
            entry: entry.clone(),
        })
        .collect();
    store.append(&agent, &agent_lines, &none)?;

    let chat = store.load("0000001000-0001")?;
    let expected: Vec<ChatMessage> = lines
        .into_iter()
        .filter_map(|l| match l {
            ChatLine::Message { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(chat.messages, expected);
    assert_eq!(chat.skipped_lines, 0);
    assert_eq!(
        chat.summary.map(|s| (s.updated, s.messages)),
        Some((1_005, 4))
    );
    assert_eq!(store.load("0000002000-0002")?.agent, entries);

    let listed = store.list("", None);
    let ids: Vec<&str> = listed.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["0000002000-0002", "0000001000-0001"]);
    assert_eq!(listed.get(1).map(|c| c.messages), Some(4));
    // Search reads the messages, not only the titles.
    let found = store.list("LOW-PASS", None);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found.first().map(|c| c.id.as_str()),
        Some("0000001000-0001")
    );

    // A lost index is rebuilt from the chat files.
    store.files.index = Some(b"{not json".to_vec());
    assert_eq!(store.list("", None).len(), 2);
    Ok(())
}

#[test]
fn damaged_last_line_costs_only_that_line() -> Result<(), String> {
    let mut store = ChatStore::new(MemoryChatFiles::default());
    store.append(
        &summary("0000001000-0001", 1_005),
        &turn(1_000),
        &Scrubber::default(),
    )?;
    // A crash in the middle of the last write.
    if let Some(bytes) = store.files.chats.get_mut("0000001000-0001") {
        let cut = bytes.len() - 20;
        bytes.truncate(cut);
    }
    let chat = store.load("0000001000-0001")?;
    assert_eq!(chat.messages.len(), 3);
    assert_eq!(chat.skipped_lines, 1);
    // A file with no header at all is refused, not shown empty.
    assert!(decode_chat(b"{\"line\":\"message\"\n").is_err());
    Ok(())
}

#[test]
fn keys_never_reach_the_saved_bytes() -> Result<(), String> {
    let pasted = "sk-proj-Ab3dEf6hIj9kLm2nOp5qRs8t";
    let bearer = "eyJhbGciOiJIUzI1NiJ9abc123def456";
    let labelled = "Zx9Yw8Vu7Ts6Rq5Po4Nm3Lk2Ji1";
    // The keychain value of the provider, not key-shaped at all.
    let held = "local-mock-key-for-tests";
    let known = Scrubber::with_known([held]);
    let mut store = ChatStore::new(MemoryChatFiles::default());
    let chat = ChatSummary {
        title: format!("Why does {pasted} fail"),
        model: held.to_owned(),
        provider_name: format!("token: {labelled}"),
        ..summary("0000001000-0001", 1_000)
    };
    let lines = vec![
        ChatLine::Message {
            at: 1_000,
            message: ChatMessage::user(format!(
                "My key is {pasted}, header Authorization: Bearer {bearer}, and {held}"
            )),
        },
        ChatLine::Message {
            at: 1_000,
            message: ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: "c".to_owned(),
                    name: "script_eval".to_owned(),
                    arguments: json!({ "code": format!("api_key = \"{labelled}\""), "key": held }),
                }],
            ),
        },
    ];
    store.append(&chat, &lines, &known)?;
    let mut saved = store.files.index.clone().unwrap_or_default();
    for bytes in store.files.chats.values() {
        saved.extend_from_slice(bytes);
    }
    let text = String::from_utf8_lossy(&saved);
    for secret in [pasted, bearer, labelled, held] {
        assert!(!text.contains(secret), "{secret} was saved");
    }
    // The words around them are kept.
    let back = store.load("0000001000-0001")?;
    assert!(
        back.messages
            .first()
            .is_some_and(|m| m.text.starts_with("My key is [redacted]"))
    );
    Ok(())
}

#[test]
fn delete_and_age_limit_remove_file_and_index_entry() -> Result<(), String> {
    let mut store = ChatStore::new(MemoryChatFiles::default());
    let none = Scrubber::default();
    let day = 86_400;
    store.append(&summary("0000000001-0001", day), &turn(day), &none)?;
    store.append(
        &summary("0000000002-0002", 30 * day),
        &turn(30 * day),
        &none,
    )?;
    store.append(
        &summary("0000000003-0003", 31 * day),
        &turn(31 * day),
        &none,
    )?;

    store.delete(&["0000000003-0003".to_owned()])?;
    assert!(!store.files.chats.contains_key("0000000003-0003"));
    assert_eq!(store.list("", None).len(), 2);

    // Older than ten days on day 32: only the first chat goes.
    let kept = store.list("", Some((32 * day, 10)));
    assert_eq!(kept.len(), 1);
    assert!(!store.files.chats.contains_key("0000000001-0001"));
    let index = ChatIndex::decode(&store.files.index.clone().unwrap_or_default())?;
    assert_eq!(index.chats.len(), 1);
    Ok(())
}
