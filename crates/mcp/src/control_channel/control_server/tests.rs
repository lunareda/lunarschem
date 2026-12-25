// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `control_server` that use its private items.

use super::*;

#[test]
fn control_io_enforces_token_and_recovers_from_oversized_frames()
-> Result<(), Box<dyn std::error::Error>> {
    use std::io::Cursor;

    let (tx, rx) = mpsc::sync_channel::<ControlRequest>(8);
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let expected = "secret-token";
    let payload = [
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_owned(),
        r#"{"jsonrpc":"2.0","id":2,"token":"wrong","method":"ping"}"#.to_owned(),
        format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":3,\"token\":\"{expected}\",\"method\":\"ping\",\"pad\":\"{}\"}}",
            "x".repeat(128)
        ),
        format!("{{\"jsonrpc\":\"2.0\",\"id\":4,\"token\":\"{expected}\",\"method\":\"ping\"}}"),
    ]
    .join("\n");

    let mut reader = Cursor::new(payload.into_bytes());
    let mut out = Vec::new();
    let clients = Clients {
        token: expected.to_owned(),
        max_line_bytes: 96,
        tx,
        on_request: wake,
        shutdown: Arc::new(AtomicBool::new(false)),
    };
    handle_control_io(&mut reader, &mut out, &clients, &AtomicBool::new(false));

    assert!(rx.try_recv().is_err());
    let text = String::from_utf8(out)?;
    let lines: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["error"]["code"], json!(ERR_UNAUTHORIZED));
    assert_eq!(lines[1]["error"]["code"], json!(ERR_UNAUTHORIZED));
    assert_eq!(lines[2]["error"]["code"], json!(ERR_INVALID_REQUEST));
    assert_eq!(lines[3]["id"], json!(4));
    assert_eq!(lines[3]["result"]["ok"], json!(true));
    Ok(())
}
