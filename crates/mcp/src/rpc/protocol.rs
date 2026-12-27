// SPDX-License-Identifier: GPL-3.0-or-later
//! MCP JSON-RPC 2.0 message constructors, tool names of the engine's commands, and PNG image content
//! encoding.

use lunarschem_engine::command_catalog;
use serde_json::{Value, json};

/// The newest version spoken, which a client that asks for one not known here is offered.
pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    MCP_PROTOCOL_VERSION,
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];
pub const MAX_RPC_LINE_BYTES: usize = 4 * 1024 * 1024;

pub const ERR_PARSE: i64 = -32700;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_INTERNAL: i64 = -32603;
pub const ERR_COMMAND_FAILED: i64 = -32000;
pub const ERR_UNAUTHORIZED: i64 = -32001;

/// Negotiate the MCP protocol version requested by the client.
#[must_use]
pub fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    if let Some(req) = requested {
        for &ver in SUPPORTED_PROTOCOL_VERSIONS {
            if ver == req {
                return ver;
            }
        }
    }
    MCP_PROTOCOL_VERSION
}

/// Map a dotted engine command id (`sch.wire.add`) to an MCP-safe tool name (`sch_wire_add`).
#[must_use]
pub fn command_id_to_tool_name(command_id: &str) -> String {
    command_id.replace('.', "_")
}

/// Resolve either an underscore MCP tool name (`sch_wire_add`) or canonical
/// dotted id (`sch.wire.add`) back to the static engine command id.
#[must_use]
pub fn tool_name_to_command_id(tool_name: &str) -> Option<&'static str> {
    command_catalog().into_iter().find_map(|meta| {
        if meta.id == tool_name || command_id_to_tool_name(meta.id) == tool_name {
            Some(meta.id)
        } else {
            None
        }
    })
}

/// Construct a JSON-RPC 2.0 success response object.
#[must_use]
pub fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

/// Construct a JSON-RPC 2.0 error response object.
#[must_use]
pub fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>, data: Option<Value>) -> Value {
    let mut err_obj = serde_json::Map::new();
    err_obj.insert("code".to_owned(), Value::from(code));
    err_obj.insert("message".to_owned(), Value::String(message.into()));
    if let Some(extra) = data {
        err_obj.insert("data".to_owned(), extra);
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": Value::Object(err_obj),
    })
}

/// Format an engine command output as an MCP `tools/call` result, with an `image` content block for a
/// picture (`png_base64`). The JSON has no indentation, which would cost an agent more than the content.
#[must_use]
pub fn format_tool_result(command_id: &str, result: &Value) -> Value {
    if matches!(
        command_id,
        "view.render" | "sim.plot.render" | "lib.inspect" | "layout.render"
    ) && let Some(b64) = result.get("png_base64").and_then(Value::as_str)
    {
        let mut meta = result.clone();
        if let Some(obj) = meta.as_object_mut() {
            obj.remove("png_base64");
            obj.insert("png_base64_len".to_owned(), Value::from(b64.len()));
        }
        let meta_text = meta.to_string();
        return json!({
            "content": [
                {
                    "type": "image",
                    "data": b64,
                    "mimeType": "image/png",
                },
                {
                    "type": "text",
                    "text": meta_text,
                }
            ],
            "isError": false,
        });
    }

    let text = result.to_string();
    json!({
        "content": [
            {
                "type": "text",
                "text": text,
            }
        ],
        "isError": false,
    })
}

/// Add a remark for the agent to a tool's result, after the result itself.
pub(crate) fn add_note(result: &mut Value, note: String) {
    if let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) {
        content.push(json!({ "type": "text", "text": note }));
    }
}

/// Format a tool execution failure as an MCP `tools/call` error result (`isError: true`).
#[must_use]
pub fn format_tool_error(message: impl Into<String>) -> Value {
    json!({
        "content": [
            {
                "type": "text",
                "text": message.into(),
            }
        ],
        "isError": true,
    })
}
