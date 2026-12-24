// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `hosts::chat_host`: the panel's saved chats on a real disk.

use super::*;
use ferroschem_assistant::chats::ChatLoadPurpose;
use ferroschem_assistant::{HttpResponse, SecretString};
use ferroschem_ui_egui::PlatformRequest;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("{prefix}_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Do the UI's storage requests; returns the other requests.
fn run_requests(ui: &mut FerroSchemUi) -> Vec<PlatformRequest> {
    let mut other = Vec::new();
    // An answer may ask for more, as a read for export asks for the save dialog.
    for _ in 0..3 {
        for request in ui.drain_platform_requests() {
            match request {
                PlatformRequest::ChatStore(req) => handle_chat_request(ui, req),
                other_request => other.push(other_request),
            }
        }
    }
    other
}

fn answer(ui: &mut FerroSchemUi, text: &str) -> Result<(), String> {
    let Some(PlatformRequest::AssistantHttp { request_id, .. }) = ui
        .drain_platform_requests()
        .into_iter()
        .find(|r| matches!(r, PlatformRequest::AssistantHttp { .. }))
    else {
        return Err("no model request".to_owned());
    };
    let body = json!({ "choices": [{ "message": { "role": "assistant", "content": text } }] });
    ui.handle_assistant_http_response(
        request_id,
        Ok(HttpResponse {
            status: 200,
            body: body.to_string(),
        }),
    );
    Ok(())
}

#[test]
fn chat_is_saved_in_the_project_listed_reopened_and_deleted() -> Result<(), String> {
    // Project loading resolves links (macOS keeps temp folders under a linked `/var`).
    let project =
        ferroschem_files::real_path(temp_dir("ferroschem_chats")?).map_err(|e| e.to_string())?;
    let key = "a-keychain-value-1234567890";
    let mut ui = FerroSchemUi::new();
    // The open document belongs to a project, so its chats are kept there.
    fs::write(project.join("ferroschem.toml"), "").map_err(|e| e.to_string())?;
    ui.session
        .discover_and_load_project_files(&project, None, None, false)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        ui.chat_place(),
        ChatPlace::Project(ferroschem_script::normalize_dir(&project.to_string_lossy()))
    );
    ui.clock = || 1_765_000_000;
    ui.set_show_ai_features(true);
    ui.assistant.session.config.endpoint_url = "http://127.0.0.1:9/v1/chat/completions".into();
    ui.assistant.session.config.model = "small-model".into();
    let slot = ui.assistant.session.config.api_key_slot.clone();
    ui.set_assistant_secret_loaded(&slot, Some(SecretString::new(key)));

    ui.assistant.prompt_draft = format!("Explain this circuit (my key is {key})");
    ui.send_assistant_prompt()?;
    answer(&mut ui, "An RC low-pass filter.")?;
    ui.save_chat_progress();
    run_requests(&mut ui);

    let dir = project.join(".ferroschem").join("chats");
    let ignore = fs::read_to_string(project.join(".ferroschem").join(".gitignore"))
        .map_err(|e| e.to_string())?;
    assert!(ignore.lines().any(|l| l == "*"));
    let id = ui
        .assistant
        .history
        .saved_chat_id()
        .ok_or("no chat is being saved")?
        .to_owned();
    let saved = fs::read_to_string(dir.join(format!("{id}.jsonl"))).map_err(|e| e.to_string())?;
    assert_eq!(saved.lines().count(), 3, "header, prompt and answer");
    assert!(!saved.contains(key));
    assert!(
        !fs::read_to_string(dir.join("index.json"))
            .map_err(|e| e.to_string())?
            .contains(key)
    );

    // New chat, then History lists the saved one and Open brings it back.
    ui.clear_assistant_chat();
    assert!(ui.assistant.session.messages().is_empty());
    ui.toggle_chat_history();
    run_requests(&mut ui);
    let listed = ui.assistant.history.list.clone().unwrap_or_default();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed.first().map(|c| c.messages), Some(2));
    ui.request_saved_chat(&id, ChatLoadPurpose::Open);
    run_requests(&mut ui);
    assert_eq!(ui.assistant.session.messages().len(), 2);

    // It goes on in the same file.
    ui.assistant.prompt_draft = "And its cutoff?".into();
    ui.send_assistant_prompt()?;
    answer(&mut ui, "About 159 kHz.")?;
    ui.save_chat_progress();
    run_requests(&mut ui);
    let saved = fs::read_to_string(dir.join(format!("{id}.jsonl"))).map_err(|e| e.to_string())?;
    assert_eq!(saved.lines().count(), 5);

    // Export goes to the save dialog as Markdown.
    ui.request_saved_chat(&id, ChatLoadPurpose::Export);
    let exported = run_requests(&mut ui);
    assert!(exported.iter().any(|r| matches!(
        r,
        PlatformRequest::ExportChatMarkdown { text, .. } if text.contains("About 159 kHz.")
    )));

    ui.delete_saved_chat(&id);
    run_requests(&mut ui);
    assert!(!dir.join(format!("{id}.jsonl")).exists());
    ui.request_chat_list();
    run_requests(&mut ui);
    assert_eq!(ui.assistant.history.list.as_ref().map(Vec::len), Some(0));
    let _ = fs::remove_dir_all(&project);
    Ok(())
}
