// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace files: TOML and YAML read the same, the local file and a member layer on top,
//! both formats at once is refused, and mistakes come back with their line.

use std::path::Path;

use lunarschem_script::host::MemoryVfs;
use lunarschem_script::{Severity, WorkspaceFormat, load_workspace, parse_workspace_text};
use lunarschem_toolpaths::Tool;

const TOML: &str = r#"
[workspace]
schema = 1
members = ["analog"]

[project]
name = "amp"

[tools]
ngspice = "tools/ngspice"
ghdl = "ghdl-5"

[pdk]
name = "sky130A"
corner = "tt"

[corners.tt]
lib = "tt"
temperature = 27
supply = 1.8

[testbenches.tran]
file = "tb/amp_tb.sch"
analysis = "tran 1n 1u"
corners = ["tt"]
limits = { gain = { min = 20 } }
"#;

const YAML: &str = r#"
workspace:
  schema: 1
  members: [analog]
project:
  name: amp
tools:
  ngspice: tools/ngspice
  ghdl: ghdl-5
pdk:
  name: sky130A
  corner: tt
corners:
  tt: { lib: tt, temperature: 27, supply: 1.8 }
testbenches:
  tran:
    file: tb/amp_tb.sch
    analysis: tran 1n 1u
    corners: [tt]
    limits:
      gain: { min: 20 }
"#;

#[test]
fn toml_and_yaml_give_the_same_settings() {
    let a = parse_workspace_text(TOML, WorkspaceFormat::Toml, "lunarschem.toml");
    let b = parse_workspace_text(YAML, WorkspaceFormat::Yaml, "lunarschem.yaml");
    assert!(a.is_ok() && a == b, "{a:?}\n{b:?}");
    let older = parse_workspace_text("[project]\nname = \"x\"\n", WorkspaceFormat::Toml, "f");
    assert!(older.is_ok_and(|c| c.workspace.schema.is_none()));
}

#[test]
fn local_file_and_member_layer_over_the_shared_file() {
    let mut vfs = MemoryVfs::new("/ws");
    vfs.env.insert("HOME".into(), "/home/me".into());
    vfs.insert_file("/ws/lunarschem.toml", TOML);
    vfs.insert_file(
        "/ws/lunarschem.local.toml",
        "[tools]\nngspice = \"~/bin/ngspice\"\n[pdk]\ncorner = \"tt\"\n",
    );
    vfs.insert_file(
        "/ws/analog/lunarschem.yaml",
        "tools:\n  iverilog: /opt/iverilog\nproject:\n  name: analog\n",
    );
    let env = |k: &str| (k == "HOME").then(|| "/home/me".to_owned());

    let root = load_workspace("/ws", &vfs);
    assert!(root.is_ok(), "{root:?}");
    let Ok(root) = root else { return };
    assert_eq!(root.name(), "amp");
    let (shared, issues) = root.tool_layer(false, &env);
    assert!(issues.is_empty());
    assert_eq!(
        shared.get(&Tool::Ngspice).map(Path::new),
        Some(Path::new("/ws/tools/ngspice"))
    );
    assert_eq!(shared.get(&Tool::Ghdl).map(String::as_str), Some("ghdl-5"));
    let (local, _) = root.tool_layer(true, &env);
    assert_eq!(
        local.get(&Tool::Ngspice).map(String::as_str),
        Some("/home/me/bin/ngspice")
    );
    assert!(!root.tools_fingerprint().is_empty());

    let member = load_workspace("/ws/analog", &vfs);
    assert!(member.is_ok(), "{member:?}");
    let Ok(member) = member else { return };
    assert_eq!(member.name(), "analog");
    // The member keeps the parent's corners and tools under its own.
    assert!(member.merged.corners.contains_key("tt"));
    let (tools, _) = member.tool_layer(false, &env);
    assert_eq!(
        tools.get(&Tool::Iverilog).map(String::as_str),
        Some("/opt/iverilog")
    );
    assert_eq!(
        tools.get(&Tool::Ngspice).map(Path::new),
        Some(Path::new("/ws/tools/ngspice"))
    );
}

#[test]
fn both_formats_in_one_folder_is_an_error() {
    let mut vfs = MemoryVfs::new("/ws");
    vfs.insert_file("/ws/lunarschem.toml", "");
    vfs.insert_file("/ws/lunarschem.yaml", "");
    let err = load_workspace("/ws", &vfs)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        err.contains("lunarschem.toml") && err.contains("lunarschem.yaml"),
        "{err}"
    );
}

#[test]
fn mistakes_and_secrets_are_reported_with_their_line() {
    let bad = "[project]\nname = \"x\"\n[pdk]\nname = 3\n";
    let err = parse_workspace_text(bad, WorkspaceFormat::Toml, "lunarschem.toml").err();
    assert_eq!(err.and_then(|e| e.line), Some(4));

    let secret = "ai:\n  provider: local\n  api_key: abc\n";
    let err = parse_workspace_text(secret, WorkspaceFormat::Yaml, "lunarschem.yaml").err();
    assert!(err.is_some_and(|e| e.line == Some(3) && e.message.contains("api_key")));

    let newer = "[workspace]\nschema = 99\n";
    assert!(parse_workspace_text(newer, WorkspaceFormat::Toml, "f").is_err());

    let mut vfs = MemoryVfs::new("/ws");
    vfs.insert_file(
        "/ws/lunarschem.toml",
        "[tools]\nngspcie = \"x\"\n[testbenches.a]\nfile = \"a.sch\"\ncorners = [\"ff\"]\n",
    );
    let issues = load_workspace("/ws", &vfs)
        .map(|w| w.issues)
        .unwrap_or_default();
    assert!(issues.iter().any(|i| i.severity == Severity::Error
        && i.line == Some(2)
        && i.hint.as_deref().is_some_and(|h| h.contains("ngspice"))));
    assert!(issues.iter().any(|i| i.message.contains("corner `ff`")));
}
