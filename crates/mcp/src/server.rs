// SPDX-License-Identifier: GPL-3.0-or-later
//! Transport-agnostic MCP JSON-RPC 2.0 server loop (`BufRead`/`Write`) over any
//! [`CommandBackend`].

use std::io::{BufRead, Write};

use ferroschem_engine::Session;
use serde_json::{Value, json};

use crate::protocol::{
    ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND, ERR_PARSE, MAX_RPC_LINE_BYTES,
    format_tool_error, format_tool_result, jsonrpc_err, jsonrpc_ok, mcp_tools_from_catalog,
    negotiate_protocol_version, tool_name_to_command_id,
};

/// Abstraction over a local [`Session`] or a remote live UI control client.
pub trait CommandBackend {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String>;
}

impl CommandBackend for Session {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String> {
        Session::execute(self, command_id, params).map_err(|e| e.to_string())
    }
}

/// Stateful MCP JSON-RPC 2.0 server backed by a [`CommandBackend`].
pub struct McpServer<B: CommandBackend> {
    backend: B,
    initialized: bool,
    max_line_bytes: usize,
}

impl<B: CommandBackend> McpServer<B> {
    #[must_use]
    pub const fn new(backend: B) -> Self {
        Self {
            backend,
            initialized: false,
            max_line_bytes: MAX_RPC_LINE_BYTES,
        }
    }

    #[must_use]
    pub const fn with_max_line_bytes(mut self, max_bytes: usize) -> Self {
        self.max_line_bytes = max_bytes;
        self
    }

    #[must_use]
    pub const fn backend(&self) -> &B {
        &self.backend
    }

    pub const fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    #[must_use]
    pub const fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Handle a single parsed JSON-RPC 2.0 request or notification.
    /// Returns `None` for notifications that must not emit a response.
    pub fn handle_request(&mut self, request: &Value) -> Option<Value> {
        let Some(obj) = request.as_object() else {
            return Some(jsonrpc_err(
                Value::Null,
                ERR_INVALID_REQUEST,
                "JSON-RPC request must be an object",
                None,
            ));
        };

        let id = obj.get("id").cloned();

        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return id.map(|req_id| {
                jsonrpc_err(
                    req_id,
                    ERR_INVALID_REQUEST,
                    "`jsonrpc` must be \"2.0\"",
                    None,
                )
            });
        }

        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return id.map(|req_id| {
                jsonrpc_err(req_id, ERR_INVALID_REQUEST, "missing string `method`", None)
            });
        };

        // Notifications have no `id` field and never produce a JSON-RPC response.
        let Some(req_id) = id else {
            if method == "notifications/initialized" {
                self.initialized = true;
            }
            return None;
        };

        let params = obj.get("params").unwrap_or(&Value::Null);
        match method {
            "initialize" => {
                let requested_version = params.get("protocolVersion").and_then(Value::as_str);
                let version = negotiate_protocol_version(requested_version);
                self.initialized = true;
                Some(jsonrpc_ok(
                    req_id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {
                            "tools": {
                                "listChanged": false
                            }
                        },
                        "serverInfo": {
                            "name": "ferroschem",
                            "version": env!("CARGO_PKG_VERSION"),
                        }
                    }),
                ))
            }
            "ping" => Some(jsonrpc_ok(req_id, json!({}))),
            "tools/list" => Some(jsonrpc_ok(
                req_id,
                json!({ "tools": mcp_tools_from_catalog() }),
            )),
            "tools/call" => Some(self.handle_tools_call(req_id, params)),
            other => Some(jsonrpc_err(
                req_id,
                ERR_METHOD_NOT_FOUND,
                format!("unknown JSON-RPC method `{other}`"),
                None,
            )),
        }
    }

    fn handle_tools_call(&mut self, req_id: Value, params: &Value) -> Value {
        let Some(params_obj) = params.as_object() else {
            return jsonrpc_err(
                req_id,
                ERR_INVALID_PARAMS,
                "`tools/call` params must be an object",
                None,
            );
        };
        let Some(tool_name) = params_obj.get("name").and_then(Value::as_str) else {
            return jsonrpc_err(
                req_id,
                ERR_INVALID_PARAMS,
                "missing string `params.name`",
                None,
            );
        };
        let mut arguments = match params_obj.get("arguments") {
            None | Some(Value::Null) => Value::Null,
            Some(v) if v.is_object() => v.clone(),
            Some(_) => {
                return jsonrpc_err(
                    req_id,
                    ERR_INVALID_PARAMS,
                    "`params.arguments` must be a JSON object",
                    None,
                );
            }
        };

        let Some(command_id) = tool_name_to_command_id(tool_name) else {
            return jsonrpc_err(
                req_id,
                ERR_INVALID_PARAMS,
                format!("unknown tool `{tool_name}`"),
                None,
            );
        };

        if command_id == "script.eval" {
            if !arguments.is_object() {
                arguments = Value::Object(serde_json::Map::new());
            }
            if let Some(obj) = arguments.as_object_mut() {
                obj.insert("source".to_owned(), Value::String("ai".to_owned()));
            }
        }

        match self.backend.execute(command_id, &arguments) {
            Ok(result) => jsonrpc_ok(req_id, format_tool_result(command_id, &result)),
            Err(err) => jsonrpc_ok(req_id, format_tool_error(err)),
        }
    }

    /// Parse and handle one newline-delimited JSON-RPC frame.
    pub fn handle_line(&mut self, line: &str) -> Option<Value> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(val) => self.handle_request(&val),
            Err(err) => Some(jsonrpc_err(
                Value::Null,
                ERR_PARSE,
                format!("invalid JSON: {err}"),
                None,
            )),
        }
    }

    /// Serve newline-delimited JSON-RPC 2.0 messages over `reader` and `writer` until EOF.
    pub fn serve_io<R: BufRead, W: Write>(
        &mut self,
        mut reader: R,
        mut writer: W,
    ) -> Result<(), String> {
        loop {
            match read_bounded_line(&mut reader, self.max_line_bytes)? {
                LineRead::Eof => break Ok(()),
                LineRead::TooLong => {
                    let err_resp = jsonrpc_err(
                        Value::Null,
                        ERR_INVALID_REQUEST,
                        format!(
                            "JSON-RPC line exceeds maximum size ({} bytes)",
                            self.max_line_bytes
                        ),
                        None,
                    );
                    write_json_line(&mut writer, &err_resp)?;
                }
                LineRead::InvalidUtf8 => {
                    let err_resp = jsonrpc_err(
                        Value::Null,
                        ERR_PARSE,
                        "JSON-RPC line is not valid UTF-8",
                        None,
                    );
                    write_json_line(&mut writer, &err_resp)?;
                }
                LineRead::Line(line) => {
                    if let Some(resp) = self.handle_line(&line) {
                        write_json_line(&mut writer, &resp)?;
                    }
                }
            }
        }
    }
}

pub enum LineRead {
    Eof,
    Line(String),
    TooLong,
    InvalidUtf8,
}

pub fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> Result<LineRead, String> {
    let mut buf = Vec::new();
    loop {
        let avail = reader
            .fill_buf()
            .map_err(|e| format!("failed to read JSON-RPC input: {e}"))?;
        if avail.is_empty() {
            if buf.is_empty() {
                return Ok(LineRead::Eof);
            }
            break;
        }

        if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n') {
            let segment_len = nl_pos + 1;
            if buf.len().saturating_add(segment_len) > max_bytes {
                reader.consume(segment_len);
                return Ok(LineRead::TooLong);
            }
            buf.extend_from_slice(&avail[..nl_pos]);
            reader.consume(segment_len);
            break;
        }

        let avail_len = avail.len();
        if buf.len().saturating_add(avail_len) > max_bytes {
            reader.consume(avail_len);
            drain_until_newline(reader)?;
            return Ok(LineRead::TooLong);
        }
        buf.extend_from_slice(avail);
        reader.consume(avail_len);
    }

    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    match String::from_utf8(buf) {
        Ok(line) => Ok(LineRead::Line(line)),
        Err(_) => Ok(LineRead::InvalidUtf8),
    }
}

fn drain_until_newline<R: BufRead>(reader: &mut R) -> Result<(), String> {
    loop {
        let avail = reader
            .fill_buf()
            .map_err(|e| format!("failed to drain oversized line: {e}"))?;
        if avail.is_empty() {
            return Ok(());
        }
        if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n') {
            reader.consume(nl_pos + 1);
            return Ok(());
        }
        let n = avail.len();
        reader.consume(n);
    }
}

pub fn write_json_line<W: Write>(writer: &mut W, value: &Value) -> Result<(), String> {
    let line = serde_json::to_string(value).map_err(|e| format!("serialize error: {e}"))?;
    writeln!(writer, "{line}").map_err(|e| format!("failed to write JSON-RPC output: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("failed to flush JSON-RPC output: {e}"))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn serves_ndjson_lifecycle_tools_and_png_image_blocks() -> Result<(), Box<dyn std::error::Error>>
    {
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
        // 10 input lines minus 1 notification = 9 response frames.
        assert_eq!(lines.len(), 9);

        assert_eq!(lines[0]["id"], json!(1));
        assert_eq!(lines[0]["result"]["protocolVersion"], json!("2025-03-26"));
        assert_eq!(lines[1]["id"], json!(2));
        assert_eq!(lines[1]["result"], json!({}));

        let tools = lines[2]["result"]["tools"]
            .as_array()
            .ok_or("missing tools array")?;
        assert!(tools.iter().any(|t| t["name"] == json!("sch_wire_add")));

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

        // Parse error returns ERR_PARSE (-32700)
        assert_eq!(lines[8]["error"]["code"], json!(ERR_PARSE));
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
            br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"script_eval","arguments":{"code":"ferroschem.add_wire({0,0},{40,0},{lab='X'})"}}}"#,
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
}
