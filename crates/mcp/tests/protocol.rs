// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_mcp::protocol` through the public API.

use lunarschem_engine::command_catalog;
use lunarschem_mcp::protocol::{
    command_id_to_tool_name, format_tool_result, tool_name_to_command_id,
};
use lunarschem_mcp::tools::{find_commands, listed_tools, unlisted_settings};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[test]
fn a_few_tools_reach_every_command() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = command_catalog();
    let tools = listed_tools(false, true);
    // An agent reads all of them before it starts.
    assert!(tools.len() <= 24, "{} tools", tools.len());
    let mut names = BTreeSet::new();
    for tool in &tools {
        let name = tool["name"].as_str().ok_or("missing tool name")?;
        assert!(
            name.len() <= 64 && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
            "invalid MCP tool name `{name}`"
        );
        assert!(names.insert(name), "duplicate MCP tool name `{name}`");
        assert_eq!(tool["inputSchema"]["type"], json!("object"));
    }

    // Every command is in the overview, and is found by its own id with its settings.
    let overview = find_commands(&json!({}), false);
    let areas = overview["areas"].as_object().ok_or("missing areas")?;
    let shown: BTreeSet<&str> = areas
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for meta in &catalog {
        assert!(shown.contains(meta.id), "`{}` is not shown", meta.id);
        let found = find_commands(&json!({ "query": meta.id }), false);
        assert_eq!(found["commands"][0]["id"], json!(meta.id));
        assert!(found["commands"][0]["params"].is_object());
        // Its own tool name is still understood, as older set-ups use it.
        let name = command_id_to_tool_name(meta.id);
        assert_eq!(tool_name_to_command_id(&name), Some(meta.id));
    }
    assert_eq!(tool_name_to_command_id("nonexistent_tool"), None);

    // An assistant is not shown what it may not do.
    let overview = find_commands(&json!({}), true).to_string();
    assert!(overview.contains("sch.wire.add") && !overview.contains("ai.proposal.approve"));
    let names = listed_tools(true, false);
    assert!(
        !names
            .iter()
            .any(|tool| tool["name"] == json!("verify_lvs_run"))
    );
    Ok(())
}

#[test]
fn a_setting_with_a_wrong_name_is_pointed_out() {
    let hot = json!({ "corners": [{ "name": "hot", "temperature": 125 }] });
    let notes = unlisted_settings("sim.corners.set", &hot);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("corners.temperature") && notes[0].contains("temp_c"));

    let batch = json!({ "commands": [
        { "id": "sch.instance.place", "params": { "symbol": "res", "props": { "value": "1k" } } },
        { "id": "sch.wire.add", "params": { "a": "R1:1", "b": "R2:1", "label": "out" } },
    ] });
    let notes = unlisted_settings("edit.batch", &batch);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("`label` is not a setting of sch.wire.add"));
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
    assert!(text.contains("\"png_base64_len\":4"));

    let plot_res = format_tool_result("sim.plot.render", &render_val);
    assert_eq!(plot_res["isError"], json!(false));
    assert_eq!(plot_res["content"][0]["type"], json!("image"));
    assert_eq!(plot_res["content"][0]["mimeType"], json!("image/png"));
    assert_eq!(plot_res["content"][0]["data"], json!("AAAA"));
    let plot_text = plot_res["content"][1]["text"]
        .as_str()
        .ok_or("missing plot text block")?;
    assert!(!plot_text.contains("\"png_base64\":"));
    assert!(plot_text.contains("\"png_base64_len\":4"));

    let inspect_res = format_tool_result("lib.inspect", &render_val);
    assert_eq!(inspect_res["isError"], json!(false));
    assert_eq!(inspect_res["content"][0]["type"], json!("image"));
    assert_eq!(inspect_res["content"][0]["mimeType"], json!("image/png"));
    assert_eq!(inspect_res["content"][0]["data"], json!("AAAA"));
    Ok(())
}

/// The skill files teach agents the commands by name, and nothing else would notice when one is renamed.
#[test]
fn the_skill_files_name_only_what_the_server_has() -> Result<(), Box<dyn std::error::Error>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/lunarschem");
    let skill = fs::read_to_string(folder.join("SKILL.md"))?;
    let description = skill
        .lines()
        .find_map(|line| line.strip_prefix("description: "))
        .ok_or("the skill has no description")?;
    assert!(skill.starts_with("---\nname: lunarschem\n"));
    assert!(
        description.len() <= 1024,
        "{} characters",
        description.len()
    );

    for tool in listed_tools(false, true) {
        let name = tool["name"].as_str().unwrap_or_default();
        assert!(
            skill.contains(&format!("`{name}`")),
            "SKILL.md leaves out {name}"
        );
    }
    let commands: Vec<&str> = command_catalog().iter().map(|meta| meta.id).collect();
    let areas: BTreeSet<&str> = commands
        .iter()
        .filter_map(|id| id.split('.').next())
        .collect();
    let mut texts = vec![skill.clone()];
    for file in fs::read_dir(folder.join("references"))? {
        let file = file?;
        let name = format!("references/{}", file.file_name().to_string_lossy());
        assert!(skill.contains(&name), "SKILL.md does not lead to {name}");
        texts.push(fs::read_to_string(file.path())?);
    }
    let mut named = 0;
    for word in texts
        .iter()
        .flat_map(|text| text.split(['`', '"', ' ', '\n', '(', ')', '{', '}']))
    {
        let word = word.trim_end_matches(['.', ',', ':', ';', '*']);
        let Some((area, name)) = word.split_once('.') else {
            continue;
        };
        let is_file = ["v", "md", "toml", "lsch", "lsym", "sym", "gds"].contains(&name);
        if areas.contains(area) && !is_file {
            assert!(
                commands.contains(&word),
                "the skill files name the command `{word}`"
            );
            named += 1;
        }
    }
    assert!(named > 25, "only {named} commands were found in the text");
    Ok(())
}
