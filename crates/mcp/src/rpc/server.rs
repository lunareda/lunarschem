// SPDX-License-Identifier: GPL-3.0-or-later
//! Transport-agnostic MCP JSON-RPC 2.0 server loop (`BufRead`/`Write`) over any
//! [`CommandBackend`].

use std::io::{BufRead, Write};

use ferroschem_engine::{
    Session, assistant_param_refusal, command_catalog, is_assistant_allowed_command,
};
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
    assistant_only: bool,
}

impl<B: CommandBackend> McpServer<B> {
    #[must_use]
    pub const fn new(backend: B) -> Self {
        Self {
            backend,
            initialized: false,
            max_line_bytes: MAX_RPC_LINE_BYTES,
            assistant_only: false,
        }
    }

    /// Serve an AI coding assistant the way the built-in assistant is served:
    /// only commands [`is_assistant_allowed_command`] permits are listed or run,
    /// and every document change becomes one `edit.batch` tagged `"source": "ai"`,
    /// so it waits in review-before-apply when that is on. Without this mode the
    /// server trusts its caller like any other command-line user.
    #[must_use]
    pub const fn assistant_only(mut self) -> Self {
        self.assistant_only = true;
        self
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
            "tools/list" => {
                let mut tools = mcp_tools_from_catalog();
                if self.assistant_only {
                    tools.retain(|tool| {
                        tool.get("name")
                            .and_then(Value::as_str)
                            .and_then(tool_name_to_command_id)
                            .is_some_and(is_assistant_allowed_command)
                    });
                }
                Some(jsonrpc_ok(req_id, json!({ "tools": tools })))
            }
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

        if self.assistant_only {
            if !is_assistant_allowed_command(command_id) {
                return jsonrpc_ok(
                    req_id,
                    format_tool_error(format!(
                        "`{command_id}` is kept for the user; an assistant may not run it"
                    )),
                );
            }
            if let Some(why) = assistant_param_refusal(command_id, &arguments) {
                return jsonrpc_ok(req_id, format_tool_error(why));
            }
            if let Some(batch) = assistant_batch(command_id, &arguments) {
                return match self.backend.execute("edit.batch", &batch) {
                    Ok(result) => jsonrpc_ok(req_id, format_tool_result("edit.batch", &result)),
                    Err(err) => jsonrpc_ok(req_id, format_tool_error(err)),
                };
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

/// The `edit.batch` parameters that carry an assistant's document change, or
/// `None` for a command that changes no document (and for `script.eval`, which
/// stages its own changes once tagged).
fn assistant_batch(command_id: &str, arguments: &Value) -> Option<Value> {
    if command_id == "script.eval" {
        return None;
    }
    if command_id == "edit.batch" {
        let mut params = arguments.clone();
        if let Some(obj) = params.as_object_mut() {
            obj.insert("source".to_owned(), Value::String("ai".to_owned()));
        }
        return Some(params);
    }
    let mutates = command_catalog()
        .into_iter()
        .any(|meta| meta.id == command_id && meta.mutates_document);
    mutates.then(|| {
        let params = if arguments.is_object() {
            arguments.clone()
        } else {
            json!({})
        };
        json!({
            "label": format!("AI: {command_id}"),
            "source": "ai",
            "commands": [{ "id": command_id, "params": params }],
        })
    })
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
