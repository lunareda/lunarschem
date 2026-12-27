// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_mcp::server` through the public API.

use lunarschem_engine::Session;
use lunarschem_mcp::protocol::{ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_PARSE};
use lunarschem_mcp::server::McpServer;
use serde_json::{Value, json};
use std::io::Cursor;

#[test]
fn serves_ndjson_lifecycle_tools_and_png_image_blocks() -> Result<(), Box<dyn std::error::Error>> {
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sch_wire_add","arguments":{"a":[0,0],"b":[40,0],"lab":"VIN"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"net_list","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"view_render","arguments":{"format":"png","width":64,"height":64}}}"#,
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"sch_wire_add","arguments":{"a":[0,0],"b":[0,0]}}}"#,
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"no_such_tool"}}"#,
        r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"run_command","arguments":{"id":"net.inspect","params":{"name":"VIN"}}}}"#,
        r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"run_command","arguments":{"id":"net.inspekt"}}}"#,
        r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"edit_batch","arguments":{"commands":[{"id":"sch.instance.place","params":{"symbol":"made/up.sym"}}]}}}"#,
        r#"[{"jsonrpc":"2.0","id":12,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"}]"#,
        r#"{"not": valid json"#,
    ]
    .join("\n");

    let mut server = McpServer::new(Session::new());
    let mut out = Vec::new();
    server.serve_io(Cursor::new(requests.as_bytes()), &mut out)?;

    assert!(server.is_initialized());
    let text = String::from_utf8(out)?;
    let lines: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    // 14 input lines minus 1 notification = 13 response frames.
    assert_eq!(lines.len(), 13);

    assert_eq!(lines[0]["id"], json!(1));
    assert_eq!(lines[0]["result"]["protocolVersion"], json!("2025-03-26"));
    assert_eq!(lines[1]["id"], json!(2));
    assert_eq!(lines[1]["result"], json!({}));

    let tools = lines[2]["result"]["tools"]
        .as_array()
        .ok_or("missing tools array")?;
    assert!(tools.iter().any(|t| t["name"] == json!("edit_batch")));

    // sch_wire_add succeeded
    assert_eq!(lines[3]["result"]["isError"], json!(false));

    // net_list shows VIN
    let net_text = lines[4]["result"]["content"][0]["text"]
        .as_str()
        .ok_or("missing net_list text")?;
    assert!(net_text.contains("VIN"));

    // view_render PNG returns image block
    assert_eq!(lines[5]["result"]["content"][0]["type"], json!("image"));
    assert_eq!(
        lines[5]["result"]["content"][0]["mimeType"],
        json!("image/png")
    );

    // Domain error returns tool result with isError: true
    assert_eq!(lines[6]["id"], json!(7));
    assert_eq!(lines[6]["result"]["isError"], json!(true));

    // Unknown tool returns JSON-RPC ERR_INVALID_PARAMS (-32602)
    assert_eq!(lines[7]["id"], json!(8));
    assert_eq!(lines[7]["error"]["code"], json!(ERR_INVALID_PARAMS));

    // Any command runs through `run_command`, and a wrong id names those close to it.
    let text_of =
        |line: usize, block: usize| lines[line]["result"]["content"][block]["text"].as_str();
    assert!(text_of(8, 0).is_some_and(|net| net.contains("VIN")));
    assert_eq!(lines[9]["result"]["isError"], json!(true));
    assert!(text_of(9, 0).is_some_and(|why| why.contains("net.list")));

    // A part with a symbol that nobody has is placed, and the agent is told.
    assert!(text_of(10, 1).is_some_and(|note| note.contains("made/up.sym")));

    // A batch of requests is answered as a batch.
    assert_eq!(
        lines[11],
        json!([{ "jsonrpc": "2.0", "id": 12, "result": {} }])
    );

    // Parse error returns ERR_PARSE (-32700)
    assert_eq!(lines[12]["error"]["code"], json!(ERR_PARSE));
    Ok(())
}

#[test]
fn rejects_oversized_line_and_keeps_subsequent_framing_intact()
-> Result<(), Box<dyn std::error::Error>> {
    let oversized = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"pad\":\"{}\"}}",
        "x".repeat(128)
    );
    let input = format!("{oversized}\n{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}}\n");

    let mut server = McpServer::new(Session::new()).with_max_line_bytes(64);
    let mut out = Vec::new();
    server.serve_io(Cursor::new(input.as_bytes()), &mut out)?;

    let text = String::from_utf8(out)?;
    let lines: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["error"]["code"], json!(ERR_INVALID_REQUEST));
    assert_eq!(lines[1]["id"], json!(2));
    assert_eq!(lines[1]["result"], json!({}));
    Ok(())
}

#[test]
fn mcp_forces_ai_review_on_script_eval_and_survives_invalid_utf8()
-> Result<(), Box<dyn std::error::Error>> {
    let mut server = McpServer::new(Session::new());
    let mut raw_input = Vec::new();
    raw_input.extend_from_slice(&[0xff, 0xfe, b'\n']);
    raw_input.extend_from_slice(
        br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"script_eval","arguments":{"code":"lunarschem.add_wire({0,0},{40,0},{lab='X'})"}}}"#,
    );
    raw_input.push(b'\n');

    let mut out = Vec::new();
    server.serve_io(Cursor::new(raw_input), &mut out)?;
    let text = String::from_utf8(out)?;
    let lines: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["error"]["code"], json!(ERR_PARSE));
    assert_eq!(lines[1]["result"]["isError"], json!(false));
    let payload_str = lines[1]["result"]["content"][0]["text"]
        .as_str()
        .ok_or("missing text")?;
    let payload: Value = serde_json::from_str(payload_str)?;
    assert_eq!(payload["staged"], json!(true));
    Ok(())
}

#[test]
fn assistant_mode_hides_user_only_commands_and_stages_every_change()
-> Result<(), Box<dyn std::error::Error>> {
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sch_wire_add","arguments":{"a":[0,0],"b":[40,0],"lab":"VIN"}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ai_proposal_approve","arguments":{"id":1}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"net_list","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"run_command","arguments":{"id":"ai.proposal.approve","params":{"id":1}}}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"run_command","arguments":{"id":"sch.wire.add","params":{"a":[0,50],"b":[40,50]}}}}"#,
    ]
    .join("\n");

    let mut server = McpServer::new(Session::new()).assistant_only();
    let mut out = Vec::new();
    server.serve_io(Cursor::new(requests.as_bytes()), &mut out)?;
    let text = String::from_utf8(out)?;
    let lines: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 6);

    let tools = lines[0]["result"]["tools"]
        .as_array()
        .ok_or("missing tools array")?;
    let listed = |name: &str| tools.iter().any(|t| t["name"] == json!(name));
    assert!(listed("edit_batch") && listed("net_list") && listed("run_command"));
    assert!(!listed("save_file") && !listed("verify_drc_klayout"));

    // The wire waits for review instead of landing in the document.
    let staged: Value = serde_json::from_str(
        lines[1]["result"]["content"][0]["text"]
            .as_str()
            .ok_or("missing edit text")?,
    )?;
    assert_eq!(staged["staged"], json!(true));
    // The assistant cannot approve its own change.
    assert_eq!(lines[2]["result"]["isError"], json!(true));
    let nets = lines[3]["result"]["content"][0]["text"]
        .as_str()
        .ok_or("missing net_list text")?;
    assert!(!nets.contains("VIN"));
    // `run_command` is held to the same limits: no approving, and an edit waits too.
    assert_eq!(lines[4]["result"]["isError"], json!(true));
    assert_eq!(server.backend().proposals().len(), 2);
    Ok(())
}

#[test]
fn a_refusal_says_what_an_agent_can_do() -> Result<(), Box<dyn std::error::Error>> {
    let mut server = McpServer::new(Session::new());
    let mut refusal = |name: &str, arguments: Value| {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
        let answer = server.handle_line(&request.to_string());
        answer.map(|a| a["result"]["content"][0]["text"].to_string())
    };
    let tests = refusal("hdl_test_run", json!({})).ok_or("no answer")?;
    assert!(tests.contains("no project is open"), "{tests}");
    let report = refusal("run_command", json!({ "id": "hdl.layout.report" })).ok_or("no answer")?;
    assert!(report.contains("full path"), "{report}");
    Ok(())
}
