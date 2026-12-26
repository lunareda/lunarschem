// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_web::assistant_web` through the public API.

use lunarschem_assistant::{HttpResponse, ProviderKind, SecretString};
use lunarschem_ui_egui::LunarSchemUi;
use lunarschem_web::assistant_web::{WebAssistantHost, validate_web_http_url};
use lunarschem_web::bridge::{WebHosts, handle_web_platform_requests};
use serde_json::{Value, json};

#[test]
fn validates_web_http_urls() {
    assert!(validate_web_http_url("https://api.example.com/v1/chat/completions").is_ok());
    assert!(validate_web_http_url("http://127.0.0.1:11434/v1/chat/completions").is_ok());
    assert!(validate_web_http_url("javascript:alert(1)").is_err());
    assert!(validate_web_http_url("https://").is_err());
}

#[test]
fn web_assistant_host_handles_ephemeral_secrets_and_async_tool_round_trip() -> Result<(), String> {
    let host = WebAssistantHost::with_dispatcher(|request_id, req, channel| {
        let reply_body = if req.body.contains("\"role\":\"tool\"") {
            json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "Wire staged for review."
                    }
                }]
            })
            .to_string()
        } else {
            json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "",
                        "tool_calls": [{
                            "id": "call_web_1",
                            "type": "function",
                            "function": {
                                "name": "sch_wire_add",
                                "arguments": "{\"a\":[0,0],\"b\":[40,0],\"lab\":\"WEB_NET\"}"
                            }
                        }]
                    }
                }]
            })
            .to_string()
        };
        channel.push_reply(
            request_id,
            Ok(HttpResponse {
                status: 200,
                body: reply_body,
            }),
        );
    });

    let mut hosts = WebHosts {
        assistant: host,
        ..WebHosts::new()
    };

    let mut ui = LunarSchemUi::new();
    ui.new_schematic();
    ui.set_show_ai_features(true);
    ui.assistant.session.config.provider = ProviderKind::OpenAiCompatible;
    ui.assistant.session.config.endpoint_url =
        "https://example.test/v1/chat/completions".to_owned();
    ui.assistant.session.config.model = "web-model".to_owned();

    // Save key in ephemeral web host store & verify reload on a second UI state.
    ui.save_assistant_api_key(SecretString::new("sk-web-ephemeral"));
    handle_web_platform_requests(&mut ui, &mut hosts);

    let mut reloaded_ui = LunarSchemUi::new();
    reloaded_ui.set_show_ai_features(true);
    reloaded_ui.toggle_assistant_panel();
    handle_web_platform_requests(&mut reloaded_ui, &mut hosts);
    assert!(reloaded_ui.assistant.has_api_key());

    // Send prompt -> round 1 (tool call) -> round 2 (final summary) -> staged proposal.
    ui.assistant.prompt_draft = "Add wire WEB_NET".to_owned();
    let _ = ui.send_assistant_prompt()?;
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.assistant.pump_responses(&mut ui), 1);
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.assistant.pump_responses(&mut ui), 1);

    assert!(!ui.assistant.is_busy());
    assert_eq!(ui.assistant.last_error, None);
    assert_eq!(ui.session.proposals().len(), 1);
    assert_eq!(
        ui.session
            .execute("sch.wire.count", &Value::Null)
            .map_err(|e| e.to_string())?,
        json!(0)
    );
    Ok(())
}
