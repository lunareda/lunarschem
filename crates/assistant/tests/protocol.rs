// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_assistant::protocol` through the public API.

use lunarschem_assistant::AssistantError;
use lunarschem_assistant::config::{AssistantConfig, ProviderKind};
use lunarschem_assistant::protocol::{
    ChatMessage, ToolCall, ToolResult, assistant_tools_from_catalog, build_provider_request,
    parse_provider_response,
};
use lunarschem_assistant::secrets::SecretString;
use lunarschem_assistant::transport::HttpResponse;
use serde_json::{Value, json};

#[test]
fn catalog_projection_excludes_self_approval_and_config_bypass() {
    let tools = assistant_tools_from_catalog();
    assert!(!tools.is_empty());
    assert!(tools.iter().any(|t| t.command_id == "net.list"));
    assert!(tools.iter().any(|t| t.command_id == "edit.batch"));
    assert!(tools.iter().any(|t| t.command_id == "ai.proposal.stage"));
    assert!(tools.iter().any(|t| t.command_id == "ai.proposal.list"));
    assert!(tools.iter().any(|t| t.command_id == "model.fetch.request"));

    // Safety-critical exclusions: the model must never self-approve or disable review.
    for forbidden in [
        "ai.config.set",
        "ai.proposal.approve",
        "ai.proposal.reject",
        "doc.load",
        "edit.undo",
        "sim.veriloga.compile",
        "sim.xspice.compile",
        "layout.load",
        "verify.drc.magic",
        "model.fetch.approve",
        "model.fetch.reject",
        "model.sources.set",
    ] {
        assert!(
            !tools.iter().any(|t| t.command_id == forbidden),
            "forbidden command `{forbidden}` leaked into assistant tool list"
        );
    }
}

#[test]
fn openai_request_and_response_round_trip_tool_calls() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = AssistantConfig {
        provider: ProviderKind::OpenAiCompatible,
        endpoint_url: "https://api.example.com/v1/chat/completions".to_owned(),
        model: "gpt-4o-mini".to_owned(),
        ..AssistantConfig::default()
    };
    let key = SecretString::new("sk-test-key");
    let msgs = vec![ChatMessage::user("Add a 10k resistor")];
    let tools = assistant_tools_from_catalog();
    let req = build_provider_request(&cfg, Some(&key), &msgs, &tools)?;

    assert!(
        req.headers
            .iter()
            .any(|h| h.name == "Authorization" && h.value == "Bearer sk-test-key")
    );
    let parsed_body: Value = serde_json::from_str(&req.body)?;
    assert_eq!(parsed_body["model"], json!("gpt-4o-mini"));
    assert_eq!(parsed_body["messages"][0]["role"], json!("system"));
    assert_eq!(parsed_body["messages"][1]["role"], json!("user"));

    let resp = HttpResponse {
        status: 200,
        body: json!({
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "sch_wire_add",
                            "arguments": "{\"a\":[0,0],\"b\":[40,0]}"
                        }
                    }]
                }
            }]
        })
        .to_string(),
    };
    let reply = parse_provider_response(ProviderKind::OpenAiCompatible, &resp)?;
    assert_eq!(reply.tool_calls.len(), 1);
    assert_eq!(reply.tool_calls[0].id, "call_1");
    assert_eq!(reply.tool_calls[0].name, "sch_wire_add");
    assert_eq!(reply.tool_calls[0].arguments["b"], json!([40, 0]));
    Ok(())
}

#[test]
fn anthropic_request_and_response_handle_tool_use_and_http_errors()
-> Result<(), Box<dyn std::error::Error>> {
    let cfg = AssistantConfig {
        provider: ProviderKind::Anthropic,
        endpoint_url: "https://api.anthropic.com/v1/messages".to_owned(),
        model: "claude-sonnet-4-20250514".to_owned(),
        ..AssistantConfig::default()
    };
    let key = SecretString::new("ant-test-key");
    let msgs = vec![
        ChatMessage::user("List nets"),
        ChatMessage::assistant(
            "Checking nets.",
            vec![ToolCall {
                id: "toolu_1".to_owned(),
                name: "net_list".to_owned(),
                arguments: json!({}),
            }],
        ),
        ChatMessage::tool_results(vec![ToolResult {
            tool_call_id: "toolu_1".to_owned(),
            name: "net_list".to_owned(),
            is_error: false,
            content: json!({ "nets": [] }),
        }]),
    ];
    let req = build_provider_request(&cfg, Some(&key), &msgs, &[])?;
    assert!(
        req.headers
            .iter()
            .any(|h| h.name == "x-api-key" && h.value == "ant-test-key")
    );
    let parsed: Value = serde_json::from_str(&req.body)?;
    assert_eq!(
        parsed["messages"][1]["content"][1]["type"],
        json!("tool_use")
    );
    assert_eq!(
        parsed["messages"][2]["content"][0]["type"],
        json!("tool_result")
    );

    let ok_resp = HttpResponse {
        status: 200,
        body: json!({
            "stop_reason": "tool_use",
            "content": [
                { "type": "text", "text": "Inspecting schematic." },
                { "type": "tool_use", "id": "toolu_2", "name": "doc_instances", "input": {} }
            ]
        })
        .to_string(),
    };
    let reply = parse_provider_response(ProviderKind::Anthropic, &ok_resp)?;
    assert_eq!(reply.text, "Inspecting schematic.");
    assert_eq!(reply.tool_calls.len(), 1);
    assert_eq!(reply.tool_calls[0].name, "doc_instances");

    let err_resp = HttpResponse {
        status: 401,
        body: r#"{"type":"error","error":{"type":"auth","message":"invalid x-api-key"}}"#
            .to_owned(),
    };
    assert!(matches!(
        parse_provider_response(ProviderKind::Anthropic, &err_resp),
        Err(AssistantError::Protocol(m)) if m.ends_with("401: invalid x-api-key")
    ));
    Ok(())
}
