// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for opening a workspace folder and saving its settings from the desktop app.

use std::env;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use lunarschem_script::SessionState;
use lunarschem_script::starter::{Starter, WorkspaceKind};
use lunarschem_ui_egui::workspace::NewFileKind;
use lunarschem_ui_egui::{AppView, HomeSection, PanelId};

use super::*;

fn temp_workspace(tag: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("lunarschem_ws_{tag}_{nanos}"));
    fs::create_dir_all(dir.join("designs/sub")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join("target")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join(".hidden")).map_err(|e| e.to_string())?;
    let files = [
        ("lunarschem.toml", "[pdk]\ncorner = \"tt\"\n"),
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
    let real = lunarschem_files::real_path(&dir).map_err(|e| e.to_string())?;
    Ok(PathBuf::from(lunarschem_script::normalize_dir(
        &real.to_string_lossy(),
    )))
}

#[test]
fn opening_a_folder_lists_its_designs_and_shows_the_workspace_page() -> Result<(), String> {
    let dir = temp_workspace("open")?;
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    assert_eq!(
        ui.workspace_ui.files,
        vec![
            "designs/amp.sch".to_owned(),
            "designs/sub/cell.sym".to_owned()
        ]
    );
    assert_eq!(
        ui.workspace_ui.dirs,
        vec!["designs".to_owned(), "designs/sub".to_owned()]
    );
    let root = dir.to_string_lossy().into_owned();
    assert_eq!(ui.workspace_ui.root.as_deref(), Some(root.as_str()));
    assert_eq!(ui.workspace_ui.prefs.recent.first(), Some(&root));
    assert_eq!(ui.view, AppView::Workspace);
    assert!(ui.panel_open_here(PanelId::Workspace));
    assert_eq!(ui.session.workspace_info()["pdk"]["corner"], "tt");
    assert!(
        ui.workspace_ui.trust_prompt.is_none(),
        "no tool paths, nothing to ask"
    );
    assert!(ui.window_title().starts_with("lunarschem_ws_open_"));

    let mut home_ui = LunarSchemUi::new_on_home();
    open_workspace(&mut home_ui, &dir, &[])?;
    assert_eq!(home_ui.view, AppView::Home);
    assert_eq!(home_ui.home_section, HomeSection::Workspace);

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
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;

    save_setting(&mut ui, &root, "pdk.corner", Some("ff"), false)?;
    let shared = fs::read_to_string(dir.join("lunarschem.toml")).map_err(|e| e.to_string())?;
    assert!(shared.contains("corner = \"ff\""), "{shared}");
    assert_eq!(
        ui.session.workspace_info()["pdk"]["corner"],
        "ff",
        "reopened"
    );

    save_setting(&mut ui, &root, "sim.temperature", Some("85"), true)?;
    let local = fs::read_to_string(dir.join("lunarschem.local.toml")).map_err(|e| e.to_string())?;
    assert!(local.contains("temperature"), "{local}");
    let ignore = fs::read_to_string(dir.join(".gitignore")).map_err(|e| e.to_string())?;
    assert!(
        ignore.lines().any(|l| l == "lunarschem.local.toml"),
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
    let shared = fs::read_to_string(dir.join("lunarschem.toml")).map_err(|e| e.to_string())?;
    assert!(!shared.contains("corner"), "{shared}");
    assert!(save_setting(&mut ui, &root, "", Some("x"), false).is_err());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_picked_program_becomes_the_tool_path_from_preferences() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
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
    fs::write(dir.join("top.v"), "module top;\nendmodule\n").map_err(|e| e.to_string())?;
    let open = ["designs/amp.sch", "designs/gone.sch", "top.v"];
    let state = SessionState {
        open: open.map(ToOwned::to_owned).to_vec(),
        active: Some("designs/amp.sch".to_owned()),
        // What Run simulates stays with the user, not in the shared file.
        runs: std::iter::once((
            "designs/amp.sch".to_owned(),
            lunarschem_script::RunChoice {
                circuit: "both".to_owned(),
                without: vec!["bias".to_owned()],
                ..Default::default()
            },
        ))
        .collect(),
    };
    save_session(&root, &state)?;
    let local = fs::read_to_string(dir.join("lunarschem.local.toml")).map_err(|e| e.to_string())?;
    assert!(local.contains("designs/amp.sch"), "{local}");
    let ignore = fs::read_to_string(dir.join(".gitignore")).map_err(|e| e.to_string())?;
    assert!(ignore.contains("lunarschem.local.toml"));

    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    let amp = format!("{root}/designs/amp.sch");
    assert_eq!(ui.source_path.as_deref(), Some(amp.as_str()));
    assert_eq!(ui.view, AppView::Workspace);
    let (_, now) = ui.workspace_open_files().ok_or("a workspace is open")?;
    assert_eq!(
        now.open,
        ["designs/amp.sch", "top.v"],
        "a source has a tab too"
    );
    assert_eq!(ui.run_choice(), state.runs["designs/amp.sch"]);
    assert_eq!(now.runs, state.runs);

    // Saving a session with no active workspace tab (e.g. Untitled or another workspace in front,
    // or only saved run choices) must omit `active` instead of writing a TOML-invalid null.
    let no_active = SessionState {
        open: vec!["designs/amp.sch".to_owned()],
        active: None,
        runs: state.runs.clone(),
    };
    save_session(&root, &no_active)?;
    let runs_only = SessionState {
        open: Vec::new(),
        active: None,
        runs: state.runs.clone(),
    };
    save_session(&root, &runs_only)?;

    // Nothing open and nothing saved before writes nothing; closing all clears it.
    save_session(&root, &SessionState::default())?;
    let local = fs::read_to_string(dir.join("lunarschem.local.toml")).map_err(|e| e.to_string())?;
    assert!(!local.contains("amp.sch"), "{local}");
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn searching_finds_lines_inside_the_designs() -> Result<(), String> {
    let dir = temp_workspace("search")?;
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    search_workspace(&mut ui, &dir.to_string_lossy(), "XSCHEM VERSION");
    let found = ui.workspace_ui.search.clone().ok_or("a search result")?;
    let files: Vec<&str> = found.hits.iter().map(|h| h.file.as_str()).collect();
    assert_eq!(files, ["designs/amp.sch", "designs/sub/cell.sym"]);
    assert!(found.hits.iter().all(|h| h.line == 1));
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn desktop_workspace_crud_clean_lock_and_traversal_safety() -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let parent = env::temp_dir().join(format!("lunarschem_ws_crud_{nanos}"));
    fs::create_dir_all(&parent).map_err(|e| e.to_string())?;

    let mut ui = LunarSchemUi::new();
    ops::create_new_workspace(
        &mut ui,
        &parent,
        Starter {
            name: "my_chip".to_owned(),
            pdk: Some("sky130A".to_owned()),
            kind: WorkspaceKind::Mixed,
            designs_dir: true,
            ..Starter::default()
        },
        false,
        &[],
    )?;
    let ws_dir = lunarschem_files::real_path(parent.join("my_chip")).map_err(|e| e.to_string())?;
    let root = lunarschem_script::normalize_dir(&ws_dir.to_string_lossy());
    assert_eq!(ui.workspace_ui.root.as_deref(), Some(root.as_str()));
    assert!(ws_dir.join("lunarschem.toml").is_file());
    assert!(ws_dir.join("designs").is_dir());
    assert!(
        ws_dir.join("rtl").is_dir() && ws_dir.join("tb").is_dir() && ws_dir.join("layout").is_dir()
    );
    assert!(ui.workspace_ui.dirs.contains(&"designs".to_owned()));

    // Issue #11: no name makes the chosen folder itself the workspace, but only when empty.
    let here = parent.join("here");
    fs::create_dir_all(&here).map_err(|e| e.to_string())?;
    let mut ui_here = LunarSchemUi::new();
    ops::create_new_workspace(&mut ui_here, &here, Starter::default(), false, &[])?;
    assert!(here.join("lunarschem.toml").is_file());
    let again = ops::create_new_workspace(&mut ui_here, &here, Starter::default(), false, &[]);
    assert!(again.is_err_and(|e| e.contains("not empty")));

    // Path traversal outside workspace is rejected.
    assert!(lunarschem_script::folder::resolve_inside_root(&ws_dir, "../outside.lsch").is_err());
    assert!(lunarschem_script::folder::resolve_inside_root(&ws_dir, "/tmp/abs.lsch").is_err());
    #[cfg(unix)]
    {
        let link = ws_dir.join("out");
        std::os::unix::fs::symlink(&parent, &link).map_err(|e| e.to_string())?;
        assert!(lunarschem_script::folder::resolve_inside_root(&ws_dir, "out/new/x.lsch").is_err());
        fs::remove_file(&link).map_err(|e| e.to_string())?;
    }

    // Create subfolder, create schematic, rename, delete, clean, lock.
    ops::create_workspace_dir(&mut ui, &root, "designs/blocks")?;
    assert!(ui.workspace_ui.dirs.contains(&"designs/blocks".to_owned()));

    ops::create_workspace_file(
        &mut ui,
        &root,
        "designs/blocks/inv.lsch",
        NewFileKind::Schematic,
        &[],
    )?;
    assert!(ws_dir.join("designs/blocks/inv.lsch").is_file());
    assert!(
        ui.workspace_ui
            .files
            .contains(&"designs/blocks/inv.lsch".to_owned())
    );

    ops::rename_workspace_entry(
        &mut ui,
        &root,
        "designs/blocks/inv.lsch",
        "designs/blocks/inv_1.lsch",
    )?;
    assert!(!ws_dir.join("designs/blocks/inv.lsch").exists());
    assert!(ws_dir.join("designs/blocks/inv_1.lsch").is_file());
    assert!(
        ui.workspace_ui
            .files
            .contains(&"designs/blocks/inv_1.lsch".to_owned())
    );
    assert!(
        ui.source_path
            .as_deref()
            .is_some_and(|p| p.ends_with("inv_1.lsch"))
    );

    fs::create_dir_all(ws_dir.join("simulation")).map_err(|e| e.to_string())?;
    ops::clean_workspace(&mut ui, &root)?;
    assert!(!ws_dir.join("simulation").exists());

    ops::write_lock_file(&mut ui, &root)?;
    assert!(ws_dir.join("lunarschem.lock").is_file());

    ops::delete_workspace_entry(&mut ui, &root, "designs/blocks/inv_1.lsch", false)?;
    assert!(!ws_dir.join("designs/blocks/inv_1.lsch").exists());
    assert!(
        !ui.workspace_ui
            .files
            .contains(&"designs/blocks/inv_1.lsch".to_owned())
    );

    let _ = fs::remove_dir_all(&parent);
    Ok(())
}

#[test]
fn save_dialog_defaults_to_designs_dir_and_refreshes_workspace_files() -> Result<(), String> {
    let dir = temp_workspace("save_dir")?;
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    assert_eq!(
        crate::platform_io::workspace_default_dir(&ui, true),
        Some(dir.join("designs"))
    );
    // A layout goes with the other files until there is a folder for layouts.
    let layouts = || crate::platform_io::layout_save_dir(&ui);
    assert_eq!(layouts(), Some(dir.join("designs")));
    fs::create_dir_all(dir.join("layout")).map_err(|e| e.to_string())?;
    assert_eq!(layouts(), Some(dir.join("layout")));

    let saved = dir.join("designs/fresh.lsch");
    fs::write(&saved, "(lunarschem_sch (version 1))\n").map_err(|e| e.to_string())?;
    refresh_if_inside_workspace(&mut ui, &saved);
    assert!(
        ui.workspace_ui
            .files
            .contains(&"designs/fresh.lsch".to_owned())
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// A design opened through a link into its workspace stays in front, and an agent can
/// simulate in its tab as in the first one.
#[cfg(unix)]
#[test]
fn a_design_opened_through_a_link_stays_in_front_with_a_simulator() -> Result<(), String> {
    let dir = temp_workspace("link")?;
    let link = dir.with_extension("link");
    std::os::unix::fs::symlink(&dir, &link).map_err(|e| e.to_string())?;
    let mut ui = LunarSchemUi::new();
    ui.set_sim_backend(|| Box::new(lunarschem_sim::NativeNgspiceBackend::default()));
    super::super::load_file_into_ui(&mut ui, &link.join("designs/amp.sch"), &[], true)?;
    open_workspace(&mut ui, &link, &[])?;
    let _ = fs::remove_file(&link);
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(ui.session.document_name.as_deref(), Some("amp.sch"));
    let config = ui
        .session
        .execute("sim.config.get", &serde_json::json!({}))
        .map_err(|e| e.to_string())?;
    assert_eq!(config["has_backend"], true);
    Ok(())
}

/// A workspace inside another one finds its own Verilog sources, by the names its patterns use.
#[test]
fn a_member_workspace_reads_its_own_digital_sources() -> Result<(), String> {
    let parent = temp_workspace("digital_member")?;
    let member = parent.join("pwm");
    fs::create_dir_all(member.join("rtl")).map_err(|e| e.to_string())?;
    let source = member.join("rtl/pwm.v");
    for (path, text) in [
        (
            parent.join("lunarschem.toml"),
            "[workspace]\nmembers = [\"pwm\"]\n",
        ),
        (
            member.join("lunarschem.toml"),
            "[digital]\nsources = [\"rtl/*.v\"]\n",
        ),
        (source.clone(), "module pwm; endmodule\n"),
    ] {
        fs::write(path, text).map_err(|e| e.to_string())?;
    }
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &member, &[])?;
    super::super::hdl_files::open_picked(&mut ui, &[source])?;
    let dir = ui.session.digital_folder().ok_or("no folder")?;
    super::super::hdl_files::load_project(&mut ui, Path::new(&dir), &["rtl/*.v".to_owned()], &[])?;
    let _ = fs::remove_dir_all(&parent);
    let names: Vec<&str> = ui.digital.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["rtl/pwm.v"]);
    Ok(())
}

/// A SPICE file of the workspace opens as text, which no simulator gets. When an open file is
/// renamed, its tab goes with it, so that Save does not bring the old file back.
#[test]
fn a_netlist_opens_as_text_and_open_files_follow_a_rename() -> Result<(), String> {
    let dir = temp_workspace("netlist")?;
    fs::create_dir_all(dir.join("rtl")).map_err(|e| e.to_string())?;
    fs::write(dir.join("rtl/inv.spice"), "* inverter\n.end\n").map_err(|e| e.to_string())?;
    let root = dir.to_string_lossy().into_owned();
    // Tabs name a file as the system does, a workspace always with `/`.
    let plain = |path: String| match cfg!(windows) {
        true => path.replace('\\', "/"),
        false => path,
    };
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    ops::open_workspace_file(&mut ui, &root, "rtl/inv.spice", &[])?;
    assert_eq!(
        ui.front_path().map(plain),
        Some(format!("{root}/rtl/inv.spice"))
    );
    assert!(!ui.digital.has_sources());

    ops::create_workspace_file(&mut ui, &root, "rtl/pwm.v", NewFileKind::Verilog, &[])?;
    assert!(ui.digital.has_sources());
    ops::rename_workspace_entry(&mut ui, &root, "rtl/pwm.v", "rtl/timer.v")?;
    assert_eq!(
        ui.front_path().map(plain),
        Some(format!("{root}/rtl/timer.v"))
    );
    ops::rename_workspace_entry(&mut ui, &root, "rtl", "hdl")?;

    // So does a subcircuit sheet that is shown inside its design, which keeps its name.
    let top = "v {xschem version=3.4.8 file_version=1.2}\nC {cell.sym} 0 0 0 0 {name=x1}\n";
    fs::write(dir.join("chip.sch"), top).map_err(|e| e.to_string())?;
    fs::write(dir.join("cell.sch"), "N 0 0 40 0 {lab=A}\n").map_err(|e| e.to_string())?;
    super::super::load_file_into_ui(&mut ui, &dir.join("chip.sch"), &[], true)?;
    ui.descend_hierarchy("x1")?;
    ops::rename_workspace_entry(&mut ui, &root, "cell.sch", "part.sch")?;
    ops::rename_workspace_entry(&mut ui, &root, "chip.sch", "soc.sch")?;
    let source = ui.sheet_source(ui.active_tab_id(), "cell.sch");
    assert!(source.is_some_and(|path| plain(path.to_owned()).ends_with("/part.sch")));
    let shown = ui.session.document_name.clone();
    assert_ne!(shown.as_deref(), Some("soc.sch"), "the sheet is shown");
    assert_eq!(ui.front_path().map(plain), Some(format!("{root}/soc.sch")));
    let _ = fs::remove_dir_all(&dir);
    let files = ui.digital.files.iter();
    let files: Vec<_> = files
        .map(|f| {
            (
                f.path.clone(),
                plain(f.disk_path.clone().unwrap_or_default()),
            )
        })
        .collect();
    let at = |name: &str| (format!("hdl/{name}"), format!("{root}/hdl/{name}"));
    assert_eq!(files, [at("inv.spice"), at("timer.v")]);
    Ok(())
}

#[test]
fn deleting_digital_source_removes_it_from_modules_and_run_list() -> Result<(), String> {
    let dir = temp_workspace("delete_hdl")?;
    fs::create_dir_all(dir.join("rtl")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join("tb")).map_err(|e| e.to_string())?;
    fs::write(dir.join("rtl/pwm.v"), "module pwm(input clk);\nendmodule\n")
        .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("tb/tb_counter.v"),
        "module tb_counter;\n  initial $finish;\nendmodule\n",
    )
    .map_err(|e| e.to_string())?;
    let root = dir.to_string_lossy().into_owned();

    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    super::super::hdl_files::open_picked(&mut ui, &[dir.join("rtl/pwm.v")])?;
    super::super::hdl_files::load_project(
        &mut ui,
        &dir,
        &["rtl/*.v".to_owned(), "tb/*.v".to_owned()],
        &[],
    )?;
    ui.digital.top = Some("tb_counter".to_owned());
    let listed = ui.hdl_sources_listing()?;
    assert!(listed.to_string().contains("tb_counter"));

    // Deleting tb_counter.v from the workspace removes it from digital sources and clears top.
    ops::delete_workspace_entry(&mut ui, &root, "tb/tb_counter.v", false)?;
    let paths: Vec<&str> = ui.digital.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["rtl/pwm.v"]);
    assert_eq!(ui.digital.top, None);
    let listed = ui.hdl_sources_listing()?;
    assert!(!listed.to_string().contains("tb_counter"));

    // External deletion picked up by refresh_workspace_files also prunes clean HDL sources.
    fs::remove_file(dir.join("rtl/pwm.v")).map_err(|e| e.to_string())?;
    refresh_workspace_files(&mut ui, Some(&root));
    assert!(ui.digital.files.is_empty());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
