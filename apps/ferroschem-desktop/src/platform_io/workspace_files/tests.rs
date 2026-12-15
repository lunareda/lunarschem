// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for opening a workspace folder and saving its settings from the desktop app.

use std::env;
use std::time::{SystemTime, UNIX_EPOCH};

use ferroschem_ui_egui::{AppView, HomeSection};

use super::*;

fn temp_workspace(tag: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("ferroschem_ws_{tag}_{nanos}"));
    fs::create_dir_all(dir.join("designs/sub")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join("target")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join(".hidden")).map_err(|e| e.to_string())?;
    let files = [
        ("ferroschem.toml", "[pdk]\ncorner = \"tt\"\n"),
        (".gitignore", "target/\n"),
        ("designs/amp.sch", "v {xschem version=3.4.5}\n"),
        ("designs/sub/cell.sym", "v {xschem version=3.4.5}\n"),
        ("designs/notes.txt", "not a design\n"),
        ("target/built.sch", "v {}\n"),
        (".hidden/secret.sch", "v {}\n"),
    ];
    for (rel, text) in files {
        fs::write(dir.join(rel), text).map_err(|e| e.to_string())?;
    }
    fs::canonicalize(&dir).map_err(|e| e.to_string())
}

#[test]
fn opening_a_folder_lists_its_designs_and_shows_the_workspace_page() -> Result<(), String> {
    let dir = temp_workspace("open")?;
    let mut ui = FerroSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    assert_eq!(
        ui.workspace_ui.files,
        vec![
            "designs/amp.sch".to_owned(),
            "designs/sub/cell.sym".to_owned()
        ]
    );
    let root = dir.to_string_lossy().into_owned();
    assert_eq!(ui.workspace_ui.root.as_deref(), Some(root.as_str()));
    assert_eq!(ui.workspace_ui.prefs.recent.first(), Some(&root));
    assert_eq!(ui.view, AppView::Home);
    assert_eq!(ui.home_section, HomeSection::Workspace);
    assert_eq!(ui.session.workspace_info()["pdk"]["corner"], "tt");
    assert!(
        ui.workspace_ui.trust_prompt.is_none(),
        "no tool paths, nothing to ask"
    );
    assert!(ui.window_title().starts_with("ferroschem_ws_open_"));

    let _ = fs::remove_dir_all(&dir);
    let gone = open_recent_workspace(&mut ui, &root, &[]);
    assert!(gone.is_err());
    assert!(
        ui.workspace_ui.prefs.recent.is_empty(),
        "a missing folder leaves the list"
    );
    Ok(())
}

#[test]
fn settings_are_saved_into_the_shared_or_local_file() -> Result<(), String> {
    let dir = temp_workspace("save")?;
    let root = dir.to_string_lossy().into_owned();
    let mut ui = FerroSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;

    save_setting(&mut ui, &root, "pdk.corner", Some("ff"), false)?;
    let shared = fs::read_to_string(dir.join("ferroschem.toml")).map_err(|e| e.to_string())?;
    assert!(shared.contains("corner = \"ff\""), "{shared}");
    assert_eq!(
        ui.session.workspace_info()["pdk"]["corner"],
        "ff",
        "reopened"
    );

    save_setting(&mut ui, &root, "sim.temperature", Some("85"), true)?;
    let local = fs::read_to_string(dir.join("ferroschem.local.toml")).map_err(|e| e.to_string())?;
    assert!(local.contains("temperature"), "{local}");
    let ignore = fs::read_to_string(dir.join(".gitignore")).map_err(|e| e.to_string())?;
    assert!(
        ignore.lines().any(|l| l == "ferroschem.local.toml"),
        "{ignore}"
    );

    // A new tool path is asked about before it is used.
    save_setting(
        &mut ui,
        &root,
        "tools.ngspice",
        Some("/opt/ngspice/bin/ngspice"),
        true,
    )?;
    assert!(ui.workspace_ui.trust_prompt.is_some());
    ui.answer_workspace_trust(true);
    assert!(ui.workspace_ui.trust_prompt.is_none());

    save_setting(&mut ui, &root, "pdk.corner", None, false)?;
    let shared = fs::read_to_string(dir.join("ferroschem.toml")).map_err(|e| e.to_string())?;
    assert!(!shared.contains("corner"), "{shared}");
    assert!(save_setting(&mut ui, &root, "", Some("x"), false).is_err());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_picked_program_becomes_the_tool_path_from_preferences() -> Result<(), String> {
    let mut ui = FerroSchemUi::new();
    browse_tool_path(&mut ui, "ngspice", |tool| {
        (tool == Tool::Ngspice).then(|| PathBuf::from("/opt/ngspice/bin/ngspice"))
    })?;
    assert_eq!(
        ui.workspace_ui
            .prefs
            .tool_overrides
            .get("ngspice")
            .map(String::as_str),
        Some("/opt/ngspice/bin/ngspice")
    );
    browse_tool_path(&mut ui, "ngspice", |_| None)?;
    assert!(
        ui.workspace_ui.prefs.tool_overrides.contains_key("ngspice"),
        "cancel keeps it"
    );
    assert!(browse_tool_path(&mut ui, "no-such-tool", |_| None).is_err());
    Ok(())
}

#[test]
fn open_files_are_kept_in_the_local_file_and_reopen_with_the_workspace() -> Result<(), String> {
    let dir = temp_workspace("session")?;
    let root = dir.to_string_lossy().into_owned();
    let state = SessionState {
        open: vec!["designs/amp.sch".to_owned(), "designs/gone.sch".to_owned()],
        active: Some("designs/amp.sch".to_owned()),
    };
    save_session(&root, &state)?;
    let local = fs::read_to_string(dir.join("ferroschem.local.toml")).map_err(|e| e.to_string())?;
    assert!(local.contains("designs/amp.sch"), "{local}");
    let ignore = fs::read_to_string(dir.join(".gitignore")).map_err(|e| e.to_string())?;
    assert!(ignore.contains("ferroschem.local.toml"));

    let mut ui = FerroSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    let amp = dir.join("designs/amp.sch").to_string_lossy().into_owned();
    assert_eq!(ui.source_path.as_deref(), Some(amp.as_str()));
    assert_eq!(ui.view, AppView::Workspace);
    let (_, now) = ui.workspace_open_files().ok_or("a workspace is open")?;
    assert_eq!(now.open, vec!["designs/amp.sch".to_owned()]);

    // Nothing open and nothing saved before writes nothing; closing all clears it.
    save_session(&root, &SessionState::default())?;
    let local = fs::read_to_string(dir.join("ferroschem.local.toml")).map_err(|e| e.to_string())?;
    assert!(!local.contains("amp.sch"), "{local}");
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn searching_finds_lines_inside_the_designs() -> Result<(), String> {
    let dir = temp_workspace("search")?;
    let mut ui = FerroSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    search_workspace(&mut ui, &dir.to_string_lossy(), "XSCHEM VERSION");
    let found = ui.workspace_ui.search.clone().ok_or("a search result")?;
    let files: Vec<&str> = found.hits.iter().map(|h| h.file.as_str()).collect();
    assert_eq!(files, ["designs/amp.sch", "designs/sub/cell.sym"]);
    assert!(found.hits.iter().all(|h| h.line == 1));
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
