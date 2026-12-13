// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_mcp::protocol` through the public API.

use ferroschem_engine::command_catalog;
use ferroschem_mcp::protocol::{
    format_tool_result, mcp_tools_from_catalog, tool_name_to_command_id,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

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
fn format_tool_result_emits_image_block_for_png_render() -> Result<(), Box<dyn std::error::Error>> {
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
