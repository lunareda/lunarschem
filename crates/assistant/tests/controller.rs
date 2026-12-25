// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_assistant::controller` through the public API.

use ferroschem_assistant::AssistantError;
use ferroschem_assistant::config::{AssistantConfig, ProviderKind};
use ferroschem_assistant::controller::AssistantSession;
use ferroschem_assistant::secrets::{MemorySecretStore, SecretStore, SecretString};
use ferroschem_assistant::transport::{ChatTransport, HttpRequest, HttpResponse};
use ferroschem_engine::Session;
use serde_json::{Value, json};
use std::collections::VecDeque;

struct MockTransport {
    responses: VecDeque<HttpResponse>,
    captured: Vec<HttpRequest>,
}

impl MockTransport {
    fn new(responses: Vec<HttpResponse>) -> Self {
        Self {
            responses: responses.into(),
            captured: Vec::new(),
        }
    }
}

impl ChatTransport for MockTransport {
    fn send(&mut self, request: HttpRequest) -> Result<HttpResponse, AssistantError> {
        self.captured.push(request);
        self.responses
            .pop_front()
            .ok_or_else(|| AssistantError::Transport("mock transport exhausted".into()))
    }
}

fn register_res_symbol(s: &mut Session) -> Result<(), ferroschem_engine::EngineError> {
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value\" template=\"name=R1 value=1k\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;
    Ok(())
}

#[test]
fn openai_tool_loop_coalesces_mutating_calls_into_one_staged_proposal()
-> Result<(), Box<dyn std::error::Error>> {
    let mut engine = Session::new();
    register_res_symbol(&mut engine)?;

    let mut secrets = MemorySecretStore::new();
    secrets.set_secret(
        ferroschem_assistant::DEFAULT_API_KEY_SLOT,
        &SecretString::new("sk-live-secret"),
    )?;

    let cfg = AssistantConfig {
        provider: ProviderKind::OpenAiCompatible,
        endpoint_url: "https://api.example.com/v1/chat/completions".to_owned(),
        model: "test-model".to_owned(),
        ..AssistantConfig::default()
    };
    let mut assistant = AssistantSession::new(cfg);

    // Round 1: model inspects instances; Round 2: emits 2 mutating calls in one turn; Round 3: replies.
    let mut transport = MockTransport::new(vec![
        HttpResponse {
            status: 200,
            body: json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_read",
                            "type": "function",
                            "function": { "name": "doc_instances", "arguments": "{}" }
                        }]
                    }
                }]
            })
            .to_string(),
        },
        HttpResponse {
            status: 200,
            body: json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": "Placing R1 and wiring VIN.",
                        "tool_calls": [
                            {
                                "id": "call_place",
                                "type": "function",
                                "function": {
                                    "name": "sch_instance_place",
                                    "arguments": "{\"symbol\":\"devices/res.sym\",\"pos\":[80,0],\"props\":{\"value\":\"10k\"}}"
                                }
                            },
                            {
                                "id": "call_wire",
                                "type": "function",
                                "function": {
                                    "name": "sch_wire_add",
                                    "arguments": "{\"a\":[0,0],\"b\":[80,0],\"lab\":\"VIN\"}"
                                }
                            }
                        ]
                    }
                }]
            })
            .to_string(),
        },
        HttpResponse {
            status: 200,
            body: json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": {
                        "role": "assistant",
                        "content": "I staged proposal #1 (+1 instance, +1 wire). Please review and approve."
                    }
                }]
            })
            .to_string(),
        },
    ]);

    let outcome = assistant.send_user_message(
        "Add a 10k resistor connected to VIN",
        &mut engine,
        &mut transport,
        &secrets,
    )?;
    assert_eq!(outcome.rounds, 3);
    assert_eq!(outcome.tool_calls_executed, 3);
    assert_eq!(outcome.staged_proposal_ids, vec![1]);
    assert!(outcome.reply_text.contains("proposal #1"));

    // Review-before-apply is on by default: live schematic is untouched until approved!
    assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(0));
    assert_eq!(engine.proposals().len(), 1);
    // The wire's `lab` places a net label part too, as the Net Label tool does.
    assert_eq!(
        engine.proposals().front().map(|p| p.diff.summary()),
        Some("+2 instances, +1 wire".to_owned())
    );

    // User approves proposal #1 -> applies both steps as 1 grouped undo step.
    engine.execute("ai.proposal.approve", &json!({ "id": 1 }))?;
    assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(1));
    assert_eq!(
        engine.document.as_schematic().map(|d| d.instances.len()),
        Some(2)
    );
    engine.execute("edit.undo", &Value::Null)?;
    assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(0));

    // Verify secret never leaked into assistant messages or debug logs.
    let msgs_json = serde_json::to_string(assistant.messages())?;
    assert!(!msgs_json.contains("sk-live-secret"));
    assert!(!format!("{:?}", transport.captured).contains("sk-live-secret"));
    Ok(())
}

#[test]
fn anthropic_tool_loop_applies_directly_when_review_off_and_blocks_forbidden_tools()
-> Result<(), Box<dyn std::error::Error>> {
    let mut engine = Session::new();
    engine.execute("ai.config.set", &json!({ "review_before_apply": false }))?;
    let secrets = MemorySecretStore::new();

    let cfg = AssistantConfig {
        provider: ProviderKind::Anthropic,
        endpoint_url: "https://api.anthropic.com/v1/messages".to_owned(),
        model: "claude-sonnet-4-20250514".to_owned(),
        ..AssistantConfig::default()
    };
    let mut assistant = AssistantSession::new(cfg);

    // Model tries a forbidden command alongside a legal wire edit.
    let mut transport = MockTransport::new(vec![
        HttpResponse {
            status: 200,
            body: json!({
                "stop_reason": "tool_use",
                "content": [
                    { "type": "tool_use", "id": "t_bad", "name": "ai_proposal_approve", "input": { "id": 1 } },
                    { "type": "tool_use", "id": "t_wire", "name": "sch_wire_add", "input": { "a": [0, 0], "b": [60, 0] } }
                ]
            })
            .to_string(),
        },
        HttpResponse {
            status: 200,
            body: json!({
                "stop_reason": "end_turn",
                "content": [{ "type": "text", "text": "Wire added." }]
            })
            .to_string(),
        },
    ]);

    let outcome =
        assistant.send_user_message("Draw a wire", &mut engine, &mut transport, &secrets)?;
    assert_eq!(outcome.rounds, 2);
    assert!(outcome.staged_proposal_ids.is_empty());
    assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(1));

    // Verify forbidden tool returned an error result back to the model.
    let tool_msg = assistant
        .messages()
        .iter()
        .find(|m| m.role == ferroschem_assistant::Role::Tool)
        .ok_or("expected tool result message")?;
    assert!(tool_msg.tool_results[0].is_error);
    assert!(!tool_msg.tool_results[1].is_error);
    Ok(())
}

#[test]
fn enforces_max_tool_rounds_against_runaway_models() {
    let mut engine = Session::new();
    let secrets = MemorySecretStore::new();
    let cfg = AssistantConfig {
        model: "loop-model".to_owned(),
        max_tool_rounds: 2,
        ..AssistantConfig::default()
    };
    let mut assistant = AssistantSession::new(cfg);

    let loop_reply = HttpResponse {
        status: 200,
        body: json!({
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_loop",
                        "type": "function",
                        "function": { "name": "doc_instances", "arguments": "{}" }
                    }]
                }
            }]
        })
        .to_string(),
    };
    let mut transport = MockTransport::new(vec![loop_reply.clone(), loop_reply]);

    let err = assistant.send_user_message("Loop forever", &mut engine, &mut transport, &secrets);
    assert!(matches!(err, Err(AssistantError::TurnLimitExceeded(2))));
}

#[test]
fn script_eval_tool_stages_directly_with_ai_source() -> Result<(), Box<dyn std::error::Error>> {
    let mut engine = Session::new();
    let secrets = MemorySecretStore::new();
    let mut assistant = AssistantSession::new(AssistantConfig {
        model: "test-model".to_owned(),
        ..AssistantConfig::default()
    });
    let mut transport = MockTransport::new(vec![
        HttpResponse {
            status: 200,
            body: json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_lua",
                            "type": "function",
                            "function": {
                                "name": "script_eval",
                                "arguments": r#"{"code":"ferroschem.add_wire({0,0},{40,0},{lab='IN'})"}"#
                            }
                        }]
                    }
                }]
            })
            .to_string(),
        },
        HttpResponse {
            status: 200,
            body: json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "Staged script edit." }
                }]
            })
            .to_string(),
        },
    ]);

    let outcome =
        assistant.send_user_message("Add wire via Lua", &mut engine, &mut transport, &secrets)?;
    assert_eq!(outcome.staged_proposal_ids.len(), 1);
    assert_eq!(engine.execute("sch.wire.count", &Value::Null)?, json!(0));
    Ok(())
}

#[test]
fn a_turn_that_asks_for_a_download_waits_for_the_user() -> Result<(), Box<dyn std::error::Error>> {
    use ferroschem_assistant::controller::StepState;
    use ferroschem_engine::library::fetch::{DownloadKind, DownloadedModel};

    let mut engine = Session::new();
    engine.execute(
        "model.sources.set",
        &json!({ "sources": ["models.example.org"] }),
    )?;
    let secrets = MemorySecretStore::new();
    let cfg = AssistantConfig {
        provider: ProviderKind::Anthropic,
        endpoint_url: "https://api.anthropic.com/v1/messages".to_owned(),
        model: "test-model".to_owned(),
        ..AssistantConfig::default()
    };
    let mut assistant = AssistantSession::new(cfg);
    assistant.begin_user_turn("Find a model for the 2N3904", &secrets)?;
    let asks = HttpResponse {
        status: 200,
        body: json!({
            "stop_reason": "tool_use",
            "content": [{
                "type": "tool_use", "id": "t_get", "name": "model_fetch_request",
                "input": { "url": "https://models.example.org/q/2n3904.lib", "reason": "2N3904 NPN" }
            }]
        })
        .to_string(),
    };
    let step = assistant.handle_http_response(&asks, &mut engine, &secrets)?;
    assert!(matches!(
        step,
        StepState::AwaitingDownloads { download_ids } if download_ids == [1]
    ));

    // Nothing goes back to the model while the card is open or the file is on its way.
    assert!(
        assistant
            .resume_after_downloads(&mut engine, &secrets, false)?
            .is_none()
    );
    engine.execute("model.fetch.approve", &json!({ "id": 1 }))?;
    assert!(
        assistant
            .resume_after_downloads(&mut engine, &secrets, false)?
            .is_none()
    );
    let job = engine.start_model_download(1).ok_or("approved download")?;
    let text = b".model Q2N3904 NPN(IS=6.7e-15 BF=416)\n".to_vec();
    let file = DownloadedModel {
        final_url: job.url,
        file_name: "2n3904.lib".into(),
        path: "/quarantine/ab/2n3904.lib".into(),
        kind: DownloadKind::Text,
        bytes: 40,
        sha256: ferroschem_core::sha256_hex(&text),
    };
    engine.finish_model_download(1, Ok((file, text)));
    let resumed = assistant.resume_after_downloads(&mut engine, &secrets, false)?;
    assert!(matches!(
        resumed,
        Some(StepState::NeedsHttpRequest { round: 2, .. })
    ));

    // The model hears how the download ended, not what the file says.
    let tool_msg = assistant
        .messages()
        .iter()
        .find(|m| m.role == ferroschem_assistant::Role::Tool)
        .ok_or("expected tool result message")?;
    let content = &tool_msg.tool_results[0].content;
    assert_eq!(content["status"], "done");
    assert_eq!(
        content["summary"]["files"][0]["entries"][0]["name"],
        "Q2N3904"
    );
    assert!(!content.to_string().contains("BF=416"));
    Ok(())
}
