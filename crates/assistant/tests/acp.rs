// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_assistant::acp`: a whole session played as lines,
//! the way an assistant process would send them.

use ferroschem_assistant::acp::{AcpClient, AcpEvent, AgentMcpServer};
use serde_json::{Value, json};

fn parse(line: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str(line)
}

fn open_session(client: &mut AcpClient) -> Result<(), Box<dyn std::error::Error>> {
    let init = parse(&client.start("0.1.0"))?;
    assert_eq!(init["method"], json!("initialize"));
    assert_eq!(
        init["params"]["clientCapabilities"]["terminal"],
        json!(false)
    );
    let step = client.handle_line(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}"#);
    let new_session = parse(step.send.first().ok_or("no session/new")?)?;
    assert_eq!(new_session["method"], json!("session/new"));
    assert_eq!(new_session["params"]["cwd"], json!("/work"));
    assert_eq!(
        new_session["params"]["mcpServers"][0]["args"],
        json!(["mcp", "--connect", "--assistant"])
    );
    let step = client.handle_line(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}"#);
    assert_eq!(step.events, vec![AcpEvent::SessionReady]);
    Ok(())
}

fn client() -> AcpClient {
    AcpClient::new(
        "/work",
        vec![AgentMcpServer {
            name: "ferroschem".to_owned(),
            command: "/opt/ferroschem/ferroschem-cli".to_owned(),
            args: vec!["mcp".into(), "--connect".into(), "--assistant".into()],
        }],
    )
}

#[test]
fn a_prompt_streams_text_and_tool_calls_until_the_turn_ends()
-> Result<(), Box<dyn std::error::Error>> {
    let mut client = client();
    // A prompt typed before the session opens waits for it.
    assert_eq!(client.prompt("Add a decoupling cap")?, None);
    let _ = client.start("0.1.0");
    let _ = client.handle_line(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}"#);
    let step = client.handle_line(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}"#);
    let prompt = parse(step.send.first().ok_or("queued prompt not sent")?)?;
    assert_eq!(
        prompt["params"]["prompt"][0]["text"],
        json!("Add a decoupling cap")
    );
    assert!(client.is_turn_active());

    let lines = [
        r#"not json, a log line"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Placing C1\u0007"}}}}"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"other","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"not ours"}}}}"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"t1","title":"sch_instance_place","status":"in_progress"}}}"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed"}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#,
    ];
    let events: Vec<AcpEvent> = lines
        .iter()
        .flat_map(|l| client.handle_line(l).events)
        .collect();
    assert_eq!(
        events,
        vec![
            AcpEvent::AgentText("Placing C1".to_owned()),
            AcpEvent::ToolCall {
                id: "t1".to_owned(),
                title: "sch_instance_place".to_owned(),
                status: "in_progress".to_owned()
            },
            AcpEvent::ToolCallStatus {
                id: "t1".to_owned(),
                status: "completed".to_owned()
            },
            AcpEvent::TurnEnded {
                stop_reason: "end_turn".to_owned()
            },
        ]
    );
    assert!(!client.is_turn_active());
    Ok(())
}

#[test]
fn permission_requests_offer_only_once_choices_and_cancel_answers_them()
-> Result<(), Box<dyn std::error::Error>> {
    let mut client = client();
    open_session(&mut client)?;
    let _ = client.prompt("Rename the output net")?;
    let ask = r#"{"jsonrpc":"2.0","id":"p7","method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"toolCallId":"t2","title":"Edit amp.sch"},"options":[{"optionId":"yes","name":"Allow","kind":"allow_once"},{"optionId":"always","name":"Always allow","kind":"allow_always"},{"optionId":"no","name":"Reject","kind":"reject_once"}]}}"#;
    let step = client.handle_line(ask);
    let Some(AcpEvent::PermissionRequested {
        request_key,
        title,
        choices,
    }) = step.events.first()
    else {
        return Err("no permission request".into());
    };
    assert_eq!(title, "Edit amp.sch");
    let ids: Vec<&str> = choices.iter().map(|c| c.option_id.as_str()).collect();
    assert_eq!(ids, ["yes", "no"]);
    // A choice that was not offered is refused.
    assert_eq!(client.answer_permission(request_key, Some("always")), None);

    // Stopping the turn answers the open request and tells the assistant.
    let sent: Vec<Value> = client
        .cancel()
        .iter()
        .map(|l| parse(l))
        .collect::<Result<_, _>>()?;
    assert_eq!(sent[0]["id"], json!("p7"));
    assert_eq!(sent[0]["result"]["outcome"]["outcome"], json!("cancelled"));
    assert_eq!(sent[1]["method"], json!("session/cancel"));
    assert_eq!(client.answer_permission(request_key, Some("yes")), None);
    Ok(())
}

#[test]
fn client_methods_are_refused_and_a_wrong_version_stops_the_start()
-> Result<(), Box<dyn std::error::Error>> {
    let mut client = client();
    open_session(&mut client)?;
    let step = client.handle_line(
        r#"{"jsonrpc":"2.0","id":9,"method":"fs/read_text_file","params":{"sessionId":"s1","path":"/etc/passwd"}}"#,
    );
    let reply = parse(step.send.first().ok_or("no reply")?)?;
    assert_eq!(reply["id"], json!(9));
    assert_eq!(reply["error"]["code"], json!(-32601));

    let mut other = AcpClient::new("/work", Vec::new());
    let _ = other.start("0.1.0");
    let step = other.handle_line(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":7}}"#);
    assert!(step.send.is_empty());
    assert!(matches!(step.events.first(), Some(AcpEvent::Error(_))));
    Ok(())
}
