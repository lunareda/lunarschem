// SPDX-License-Identifier: GPL-3.0-or-later
//! MCP JSON-RPC 2.0 message constructors, tool schema projection from
//! `ferroschem_engine::command_catalog()`, and PNG image content encoding.

use ferroschem_engine::command_catalog;
use serde_json::{Value, json};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-03-26", "2024-11-05"];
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

/// Project `ferroschem_engine::command_catalog()` into MCP `tools/list` entries.
#[must_use]
pub fn mcp_tools_from_catalog() -> Vec<Value> {
    command_catalog()
        .into_iter()
        .map(|meta| {
            let name = command_id_to_tool_name(meta.id);
            let description = format!(
                "[{}] {} (category: {}, mutates: {})",
                meta.id, meta.label, meta.category, meta.mutates_document
            );
            json!({
                "name": name,
                "description": description,
                "inputSchema": meta.params_schema,
            })
        })
        .collect()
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

/// Format an engine command output as an MCP `tools/call` result, emitting
/// an `image` content block when `view.render` produces `png_base64`.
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
        let meta_text = serde_json::to_string_pretty(&meta).unwrap_or_else(|_| meta.to_string());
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

    let text = serde_json::to_string_pretty(result).unwrap_or_else(|_| result.to_string());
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn catalog_projects_to_unique_mcp_compliant_tools_with_bidirectional_lookup()
    -> Result<(), Box<dyn std::error::Error>> {
        let tools = mcp_tools_from_catalog();
        let catalog = command_catalog();
        assert_eq!(tools.len(), catalog.len());

        let mut seen_names = BTreeSet::new();
        for (tool, meta) in tools.iter().zip(catalog.iter()) {
            let name = tool
                .get("name")
                .and_then(Value::as_str)
                .ok_or("missing tool name")?;
            assert!(!name.is_empty() && name.len() <= 64);
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "invalid MCP tool name `{name}`"
            );
            assert!(
                seen_names.insert(name.to_owned()),
                "duplicate MCP tool name `{name}`"
            );
            assert_eq!(tool_name_to_command_id(name), Some(meta.id));
            assert_eq!(tool_name_to_command_id(meta.id), Some(meta.id));
            assert_eq!(tool["inputSchema"]["type"], json!("object"));
        }
        assert_eq!(tool_name_to_command_id("nonexistent_tool"), None);
        Ok(())
    }

    #[test]
    fn format_tool_result_emits_image_block_for_png_render()
    -> Result<(), Box<dyn std::error::Error>> {
        let render_val = json!({
            "format": "png",
            "width": 64,
            "height": 64,
            "png_base64": "AAAA",
        });
        let mcp_res = format_tool_result("view.render", &render_val);
        assert_eq!(mcp_res["isError"], json!(false));
        assert_eq!(mcp_res["content"][0]["type"], json!("image"));
        assert_eq!(mcp_res["content"][0]["mimeType"], json!("image/png"));
        assert_eq!(mcp_res["content"][0]["data"], json!("AAAA"));
        let text = mcp_res["content"][1]["text"]
            .as_str()
            .ok_or("missing text block")?;
        assert!(!text.contains("\"png_base64\":"));
        assert!(text.contains("\"png_base64_len\": 4"));

        let plot_res = format_tool_result("sim.plot.render", &render_val);
        assert_eq!(plot_res["isError"], json!(false));
        assert_eq!(plot_res["content"][0]["type"], json!("image"));
        assert_eq!(plot_res["content"][0]["mimeType"], json!("image/png"));
        assert_eq!(plot_res["content"][0]["data"], json!("AAAA"));
        let plot_text = plot_res["content"][1]["text"]
            .as_str()
            .ok_or("missing plot text block")?;
        assert!(!plot_text.contains("\"png_base64\":"));
        assert!(plot_text.contains("\"png_base64_len\": 4"));

        let inspect_res = format_tool_result("lib.inspect", &render_val);
        assert_eq!(inspect_res["isError"], json!(false));
        assert_eq!(inspect_res["content"][0]["type"], json!("image"));
        assert_eq!(inspect_res["content"][0]["mimeType"], json!("image/png"));
        assert_eq!(inspect_res["content"][0]["data"], json!("AAAA"));
        Ok(())
    }
}
