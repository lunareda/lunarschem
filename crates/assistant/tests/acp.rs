// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_assistant::acp`: a whole session played as lines,
//! the way an assistant process would send them.

use ferroschem_assistant::acp::{
    AcpClient, AcpEvent, AgentMcpServer, AgentModel, FormFieldKind, FormReply, FormValue,
};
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
    assert_eq!(
        init["params"]["clientCapabilities"]["elicitation"]["form"],
        json!({})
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

/// A question with choices, as OpenCode's `question` tool sends it: one pick
/// plus an optional typed answer. Answers must fit the fields, a form with a
/// field the panel cannot show is declined, and stopping the turn cancels.
#[test]
fn form_questions_are_offered_checked_and_answered() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = client();
    open_session(&mut client)?;
    let _ = client.prompt("Explain what this circuit does")?;
    let ask = r#"{"jsonrpc":"2.0","id":11,"method":"elicitation/create","params":{"sessionId":"s1","mode":"form","toolCallId":"t3","message":"Questions","requestedSchema":{"type":"object","properties":{"q0":{"type":"string","title":"Circuit","description":"Which circuit?","oneOf":[{"const":"RC low-pass","title":"RC low-pass","description":"The open schematic"},{"const":"LDO","title":"LDO"}]},"q0_custom":{"type":"string","title":"Circuit (other)","description":"Type your own answer"}},"required":[]}}}"#;
    let step = client.handle_line(ask);
    let Some(AcpEvent::FormRequested {
        request_key,
        message,
        fields,
    }) = step.events.first()
    else {
        return Err("no form".into());
    };
    assert_eq!(message, "Questions");
    assert_eq!(fields.len(), 2);
    assert!(matches!(
        &fields[0].kind,
        FormFieldKind::Choice { options, multiple: false } if options.len() == 2
    ));
    assert_eq!(fields[1].kind, FormFieldKind::Text);

    // A choice that was not offered is refused and the form stays open.
    let wrong = FormReply::Accept(vec![(
        "q0".to_owned(),
        FormValue::Picked(vec!["Bandgap".to_owned()]),
    )]);
    assert_eq!(client.answer_form(request_key, &wrong), None);
    let right = FormReply::Accept(vec![(
        "q0".to_owned(),
        FormValue::Picked(vec!["RC low-pass".to_owned()]),
    )]);
    let sent = parse(&client.answer_form(request_key, &right).ok_or("not sent")?)?;
    assert_eq!(sent["id"], json!(11));
    assert_eq!(
        sent["result"],
        json!({ "action": "accept", "content": { "q0": "RC low-pass" } })
    );
    assert_eq!(
        client.answer_form(request_key, &right),
        None,
        "answered once"
    );

    // A field the panel cannot show: declined at once, nothing to show.
    let odd = r#"{"jsonrpc":"2.0","id":12,"method":"elicitation/create","params":{"sessionId":"s1","mode":"form","message":"Upload","requestedSchema":{"type":"object","properties":{"f":{"type":"object"}}}}}"#;
    let step = client.handle_line(odd);
    assert!(step.events.is_empty());
    let reply = parse(step.send.first().ok_or("no reply")?)?;
    assert_eq!(reply["result"]["action"], json!("decline"));

    // Stopping the turn cancels a form still open.
    let _ = client.handle_line(&ask.replace(r#""id":11"#, r#""id":13"#));
    let sent: Vec<Value> = client
        .cancel()
        .iter()
        .map(|l| parse(l))
        .collect::<Result<_, _>>()?;
    assert!(
        sent.iter()
            .any(|m| m["id"] == json!(13) && m["result"]["action"] == json!("cancel"))
    );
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

/// Start `client` and answer `session/new` with `result`; returns that step.
fn open_with(
    client: &mut AcpClient,
    result: &Value,
) -> Result<ferroschem_assistant::acp::AcpStep, Box<dyn std::error::Error>> {
    let _ = client.start("0.1.0");
    let _ = client.handle_line(r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}"#);
    Ok(client.handle_line(&json!({ "jsonrpc": "2.0", "id": 2, "result": result }).to_string()))
}

fn models(ids: &[(&str, &str)]) -> Vec<AgentModel> {
    ids.iter()
        .map(|(id, name)| AgentModel {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
        })
        .collect()
}

#[test]
fn session_settings_offer_models_and_switch_with_set_config_option()
-> Result<(), Box<dyn std::error::Error>> {
    let mut client = client();
    // Grouped choices, a duplicate and a choice with no name; the model
    // setting is found by its category, not its position.
    let result = json!({
        "sessionId": "s1",
        "configOptions": [
            { "id": "mode", "category": "mode", "type": "select", "currentValue": "ask",
              "options": [{ "value": "ask", "name": "Ask" }] },
            { "id": "llm", "name": "Model", "category": "model", "type": "select",
              "currentValue": "prov/a",
              "options": [
                { "group": "fast", "name": "Fast", "options": [
                    { "value": "prov/a", "name": "Prov / A" },
                    { "value": "prov/a", "name": "again" } ] },
                { "value": "prov/b" } ] }
        ]
    });
    let step = open_with(&mut client, &result)?;
    assert_eq!(
        step.events,
        vec![
            AcpEvent::SessionReady,
            AcpEvent::ModelsOffered {
                current: Some("prov/a".to_owned()),
                models: models(&[("prov/a", "Prov / A"), ("prov/b", "prov/b")]),
            },
        ]
    );

    // A model it did not offer is refused; the model in use sends nothing.
    assert!(client.set_model("other/x").is_err());
    assert_eq!(client.set_model("prov/a")?, None);
    let request = parse(&client.set_model("prov/b")?.ok_or("no request")?)?;
    assert_eq!(request["method"], json!("session/set_config_option"));
    assert_eq!(
        request["params"],
        json!({ "sessionId": "s1", "configId": "llm", "value": "prov/b" })
    );
    // The answer holds the whole new list.
    let answer = json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "configOptions": [
        { "id": "llm", "category": "model", "type": "select", "currentValue": "prov/b",
          "options": [{ "value": "prov/a", "name": "Prov / A" }, { "value": "prov/b", "name": "Prov / B" }] }
    ] } });
    let step = client.handle_line(&answer.to_string());
    assert_eq!(
        step.events,
        vec![AcpEvent::ModelsOffered {
            current: Some("prov/b".to_owned()),
            models: models(&[("prov/a", "Prov / A"), ("prov/b", "Prov / B")]),
        }]
    );

    // The assistant may change the list on its own.
    let update = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"config_option_update","configOptions":[{"id":"model","type":"select","currentValue":"prov/c","options":[{"value":"prov/c","name":"C"}]}]}}}"#;
    assert_eq!(
        client.handle_line(update).events,
        vec![AcpEvent::ModelsOffered {
            current: Some("prov/c".to_owned()),
            models: models(&[("prov/c", "C")]),
        }]
    );
    Ok(())
}

#[test]
fn a_model_list_switches_with_set_model_and_a_refusal_keeps_the_turn()
-> Result<(), Box<dyn std::error::Error>> {
    let mut client = client();
    let result = json!({
        "sessionId": "s1",
        "models": {
            "availableModels": [
                { "modelId": "m1", "name": "One", "description": "first" },
                { "modelId": "m2", "name": "Two" },
                { "name": "no id" }
            ],
            "currentModelId": "m1"
        }
    });
    let step = open_with(&mut client, &result)?;
    assert!(step.events.contains(&AcpEvent::ModelsOffered {
        current: Some("m1".to_owned()),
        models: models(&[("m1", "One"), ("m2", "Two")]),
    }));

    let _ = client.prompt("Check the bias network")?;
    let request = parse(&client.set_model("m2")?.ok_or("no request")?)?;
    assert_eq!(request["method"], json!("session/set_model"));
    assert_eq!(
        request["params"],
        json!({ "sessionId": "s1", "modelId": "m2" })
    );
    // A refusal is reported and the answer in progress goes on.
    let refusal = json!({ "jsonrpc": "2.0", "id": request["id"], "error": { "code": -32000, "message": "not now" } });
    assert_eq!(
        client.handle_line(&refusal.to_string()).events,
        vec![AcpEvent::ModelSwitchFailed("not now".to_owned())]
    );
    assert!(client.is_turn_active());

    // An assistant that offers no models takes no pick.
    let mut plain = self::client();
    open_session(&mut plain)?;
    assert!(plain.set_model("m1").is_err());
    Ok(())
}

#[test]
fn a_model_picked_before_the_session_opens_is_applied_before_the_prompt()
-> Result<(), Box<dyn std::error::Error>> {
    let offered = json!({
        "sessionId": "s1",
        "configOptions": [{ "id": "model", "category": "model", "type": "select",
            "currentValue": "a", "options": [{ "value": "a" }, { "value": "b" }] }]
    });
    let mut client = client();
    assert_eq!(client.set_model("b")?, None);
    assert_eq!(client.prompt("Place a resistor")?, None);
    let step = open_with(&mut client, &offered)?;
    let sent: Vec<Value> = step
        .send
        .iter()
        .map(|l| parse(l))
        .collect::<Result<_, _>>()?;
    let methods: Vec<&Value> = sent.iter().map(|m| &m["method"]).collect();
    assert_eq!(
        methods,
        [
            &json!("session/set_config_option"),
            &json!("session/prompt")
        ]
    );
    assert_eq!(sent[0]["params"]["value"], json!("b"));

    // A pick the assistant no longer offers is dropped; the prompt still goes.
    let mut client = self::client();
    let _ = client.set_model("gone")?;
    let _ = client.prompt("Place a resistor")?;
    let step = open_with(&mut client, &offered)?;
    let sent: Vec<Value> = step
        .send
        .iter()
        .map(|l| parse(l))
        .collect::<Result<_, _>>()?;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["method"], json!("session/prompt"));
    Ok(())
}
