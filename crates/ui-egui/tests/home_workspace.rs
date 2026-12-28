// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless `egui::Context` tests for workspaces: the question about a workspace's tool
//! paths, the Workspace page, the Start page's workspace list and Preferences > Tools.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_ui_egui::workspace::NewFileKind;
use lunarschem_ui_egui::{
    AppView, HomeSection, LunarSchemUi, PanelId, PlatformRequest, PrefsCategory, ToolPathRow,
    search_texts,
};
use serde_json::json;

const W: f32 = 1280.0;
const H: f32 = 800.0;

fn frame(app: &mut LunarSchemUi, ctx: &egui::Context, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(W, H))),
        events,
        ..RawInput::default()
    };
    let _ = ctx.run(input, |ctx| app.ui(ctx));
}

fn click(app: &mut LunarSchemUi, ctx: &egui::Context, id: &str) -> Result<(), String> {
    let pos = app
        .last_layout
        .control_rects
        .get(id)
        .copied()
        .ok_or_else(|| format!("missing control {id}"))?
        .center();
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(app, ctx, vec![Event::PointerMoved(pos)]);
    frame(app, ctx, vec![Event::PointerMoved(pos), button(true)]);
    frame(app, ctx, vec![Event::PointerMoved(pos), button(false)]);
    Ok(())
}

/// A window with the in-memory workspace `/amp` open, as the browser opens one.
fn open_amp(tools: bool) -> Result<LunarSchemUi, String> {
    let mut app = LunarSchemUi::new_on_home();
    let mut shared = "[pdk]\ncorner = \"tt\"\n".to_owned();
    if tools {
        shared.push_str("[tools]\nngspice = \"/opt/ngspice/bin/ngspice\"\n");
    }
    app.session
        .execute(
            "workspace.load",
            &json!({ "root": "/amp", "files": { "/amp/lunarschem.toml": shared } }),
        )
        .map_err(|e| e.to_string())?;
    app.workspace_opened("/amp", vec!["designs/amp.sch".to_owned()]);
    Ok(app)
}

#[test]
fn tool_paths_are_used_only_after_the_user_says_yes_once() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = open_amp(true)?;
    assert!(app.workspace_ui.trust_prompt.is_some());
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "modal.workspace_trust.trust")?;
    assert!(app.workspace_ui.trust_prompt.is_none());
    assert_eq!(app.session.workspace_info()["tools_trusted"], true);

    // Opening the same workspace again with the same paths asks nothing.
    app.check_workspace_trust();
    assert!(app.workspace_ui.trust_prompt.is_none());
    Ok(())
}

#[test]
fn the_workspace_page_lists_files_and_opens_one_on_click() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = open_amp(false)?;
    assert_eq!(app.home_section, HomeSection::Workspace);
    assert_eq!(app.window_title(), "amp - LunarSchem");
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    for id in [
        "workspace.close",
        "workspace.filter",
        "workspace.setting.save",
    ] {
        assert!(
            app.last_layout.control_rects.contains_key(id),
            "missing {id}"
        );
    }
    let _ = app.drain_platform_requests();
    click(&mut app, &ctx, "workspace.file.designs/amp.sch")?;
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenRecent {
            id: "/amp/designs/amp.sch".to_owned()
        }]
    );

    // The Start page offers it among the recent workspaces.
    app.home_section = HomeSection::Start;
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "home.open_workspace")?;
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenWorkspaceDialog]
    );
    Ok(())
}

#[test]
fn preferences_tools_lists_each_tool_with_browse_and_reset() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    app.env_status.tools = vec![ToolPathRow {
        key: "ngspice".to_owned(),
        label: "ngspice".to_owned(),
        found: true,
        path: "/usr/bin/ngspice".to_owned(),
        source: Some("found on PATH".to_owned()),
        version: Some("ngspice-42".to_owned()),
    }];
    app.home_section = HomeSection::Preferences;
    app.set_prefs_category(PrefsCategory::Tools);
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    assert!(
        app.last_layout
            .control_rects
            .contains_key("prefs.tools.detect")
    );
    assert!(
        !app.last_layout
            .control_rects
            .contains_key("prefs.tools.ngspice.reset"),
        "nothing to reset yet"
    );
    let _ = app.drain_platform_requests();
    click(&mut app, &ctx, "prefs.tools.ngspice.browse")?;
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::BrowseToolPath {
            tool: "ngspice".to_owned()
        }]
    );

    app.set_tool_override("ngspice", Some("/opt/ngspice/bin/ngspice".to_owned()));
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "prefs.tools.ngspice.reset")?;
    assert!(app.workspace_ui.prefs.tool_overrides.is_empty());
    Ok(())
}

#[test]
fn the_workspace_picks_its_ai_provider_when_it_is_set_up() -> Result<(), String> {
    let mut app = LunarSchemUi::new_on_home();
    app.set_show_ai_features(true);
    let id = app.add_ai_endpoint();
    let second = app.add_ai_endpoint();
    if let Some(p) = app.assistant.settings.provider_mut(&id) {
        "Team Server".clone_into(&mut p.name);
        p.models = vec!["small".to_owned(), "large".to_owned()];
        p.show_in_chat = true;
    }
    if let Some(p) = app.assistant.settings.provider_mut(&second) {
        p.show_in_chat = true;
    }
    assert!(app.select_ai_provider(&second));
    app.session
        .execute(
            "workspace.load",
            &json!({ "root": "/amp", "files": {
                "/amp/lunarschem.toml": "[ai]\nprovider = \"team server\"\nmodel = \"large\"\n"
            } }),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(app.apply_workspace_ai(), None);
    assert_eq!(app.assistant.settings.active.as_deref(), Some(id.as_str()));
    let model = &app
        .assistant
        .settings
        .provider(&id)
        .ok_or("provider")?
        .model;
    assert_eq!(model, "large");

    app.session
        .execute(
            "workspace.load",
            &json!({ "root": "/amp", "files": {
                "/amp/lunarschem.toml": "[ai]\nprovider = \"elsewhere\"\n"
            } }),
        )
        .map_err(|e| e.to_string())?;
    let note = app.apply_workspace_ai().ok_or("a note")?;
    assert!(note.contains("elsewhere"), "{note}");
    Ok(())
}

#[test]
fn search_results_open_the_file_and_folders_group_the_files() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = open_amp(false)?;
    app.workspace_ui.files = vec!["designs/amp.sch".to_owned(), "top.sch".to_owned()];
    app.workspace_ui.filter = "vdd".to_owned();
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    let _ = app.drain_platform_requests();
    click(&mut app, &ctx, "workspace.search")?;
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::SearchWorkspace {
            root: "/amp".to_owned(),
            query: "vdd".to_owned()
        }]
    );
    let found = search_texts("vdd", [("top.sch", "N 0 0 VDD")]);
    app.set_workspace_search(found);
    app.workspace_ui.filter.clear();
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    assert!(
        app.last_layout
            .control_rects
            .contains_key("workspace.file.designs/amp.sch")
    );
    click(&mut app, &ctx, "workspace.hit.0")?;
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenRecent {
            id: "/amp/top.sch".to_owned()
        }]
    );
    Ok(())
}

#[test]
fn nested_explorer_tree_multi_root_and_quick_open_work() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.session
        .execute(
            "workspace.load",
            &json!({ "root": "/chip", "files": { "/chip/lunarschem.toml": "[project]\nname = \"chip\"\n" } }),
        )
        .map_err(|e| e.to_string())?;
    app.workspace_opened_with_dirs(
        "/chip",
        vec![
            "designs/blocks/alu/add.lsch".to_owned(),
            "top.lsch".to_owned(),
        ],
        vec![
            "designs".to_owned(),
            "designs/blocks".to_owned(),
            "designs/blocks/alu".to_owned(),
            "designs/empty".to_owned(),
        ],
    );
    app.attach_workspace_folder(
        "/ip_lib".to_owned(),
        vec!["cells/buf.lsym".to_owned()],
        vec!["cells".to_owned()],
    );
    assert_eq!(app.view, AppView::Workspace);
    assert!(app.panel_open_here(PanelId::Workspace));

    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    for id in [
        "workspace_explorer.filter",
        "workspace.folder.designs",
        "workspace.folder.designs/empty",
        "workspace.file.designs/blocks/alu/add.lsch",
        "workspace.extra.0.file.cells/buf.lsym",
    ] {
        assert!(
            app.last_layout.control_rects.contains_key(id),
            "missing {id}"
        );
    }

    // Cmd/Ctrl+P opens Quick Open and filters across both primary and attached roots.
    frame(
        &mut app,
        &ctx,
        vec![Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }],
    );
    assert!(app.workspace_ui.quick_open.open);
    app.workspace_ui.quick_open.query = "buf".to_owned();
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    let _ = app.drain_platform_requests();
    frame(
        &mut app,
        &ctx,
        vec![Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(!app.workspace_ui.quick_open.open);
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenRecent {
            id: "/ip_lib/cells/buf.lsym".to_owned()
        }]
    );
    Ok(())
}

#[test]
fn top_switcher_and_workspace_dialogs_emit_requests_and_close_on_esc() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = open_amp(false)?;
    app.view = AppView::Workspace;
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    assert!(
        app.last_layout
            .control_rects
            .contains_key("top.workspace_switcher")
    );

    // The files button shows and hides the panel, and leads there from Home.
    let shown = |app: &LunarSchemUi| app.panels.is_shown(PanelId::Workspace, true);
    app.close_panel(PanelId::Workspace);
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "top.workspace_files")?;
    assert!(shown(&app));
    app.view = AppView::Home;
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "top.workspace_files")?;
    assert!(app.view == AppView::Workspace && shown(&app));
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "top.workspace_files")?;
    assert!(!shown(&app));

    // New File dialog creates a schematic in the chosen folder, and Esc closes an open dialog.
    app.open_new_file_dialog(
        "/amp".to_owned(),
        "designs".to_owned(),
        NewFileKind::Schematic,
    );
    for _ in 0..4 {
        frame(&mut app, &ctx, Vec::new());
    }
    // The name can be typed at once, also when the button behind it was double-clicked.
    let beside = Pos2::new(5.0, 5.0);
    for pressed in [true, false] {
        let click = Event::PointerButton {
            pos: beside,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, &ctx, vec![Event::PointerMoved(beside), click]);
    }
    frame(&mut app, &ctx, vec![Event::Text("inv_1".to_owned())]);
    frame(&mut app, &ctx, Vec::new());
    let _ = app.drain_platform_requests();
    click(&mut app, &ctx, "modal.workspace_dialog.confirm")?;
    assert!(app.workspace_ui.dialog.is_none());
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::CreateWorkspaceFile {
            root: "/amp".to_owned(),
            rel_path: "designs/inv_1.lsch".to_owned(),
            kind: NewFileKind::Schematic,
        }]
    );

    app.open_new_workspace_dialog();
    frame(&mut app, &ctx, Vec::new());
    assert!(app.workspace_ui.dialog.is_some());
    frame(
        &mut app,
        &ctx,
        vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(app.workspace_ui.dialog.is_none());

    // Issue #11: with no subfolder name, Enter creates the workspace in the chosen folder
    // itself; the dialog stays open until the host answers and shows a failure inside it.
    app.open_new_workspace_dialog();
    app.set_new_workspace_parent_dir("/proj/empty".to_owned());
    frame(&mut app, &ctx, Vec::new());
    frame(
        &mut app,
        &ctx,
        vec![Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::CreateNewWorkspace {
            parent_dir: Some("/proj/empty".to_owned()),
            starter: lunarschem_script::starter::Starter {
                designs_dir: true,
                ..Default::default()
            },
            init_git: true,
        }]
    );
    assert!(app.workspace_ui.dialog.is_some());
    assert_eq!(
        app.finish_new_workspace(Err("not empty".to_owned())),
        Ok(())
    );
    assert!(matches!(
        &app.workspace_ui.dialog,
        Some(lunarschem_ui_egui::WorkspaceDialogState::NewWorkspace { error: Some(e), .. }) if e == "not empty"
    ));
    // A click picks what it is for.
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "modal.workspace_dialog.digital")?;
    assert!(matches!(
        &app.workspace_ui.dialog,
        Some(lunarschem_ui_egui::WorkspaceDialogState::NewWorkspace {
            kind: lunarschem_script::starter::WorkspaceKind::Digital,
            ..
        })
    ));
    assert_eq!(app.finish_new_workspace(Ok(())), Ok(()));
    assert!(app.workspace_ui.dialog.is_none());
    Ok(())
}

#[test]
fn structured_settings_save_project_name_and_library_paths() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    app.session
        .execute(
            "workspace.load",
            &json!({
                "root": "/amp",
                "files": {
                    "/amp/lunarschem.toml": "[workspace]\nschema = 1\n[project]\nname = \"amp\"\n[libraries]\nsearch_paths = [\"designs\"]\n"
                }
            }),
        )
        .map_err(|e| e.to_string())?;
    app.workspace_opened("/amp", vec!["designs/amp.sch".to_owned()]);
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());

    for id in [
        "workspace.structured.name.save",
        "workspace.structured.lib.remove.0",
        "workspace.structured.lib.add",
        "workspace.setting.save",
    ] {
        assert!(
            app.last_layout.control_rects.contains_key(id),
            "missing {id}"
        );
    }

    let _ = app.drain_platform_requests();
    click(&mut app, &ctx, "workspace.structured.lib.remove.0")?;
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::SaveWorkspaceSetting {
            root: "/amp".to_owned(),
            key: "libraries.search_paths".to_owned(),
            value: None,
            local: false,
        }]
    );
    Ok(())
}

#[test]
fn the_integration_method_is_saved_in_the_workspace_or_kept_in_the_session() -> Result<(), String> {
    let mut app = LunarSchemUi::new_on_home();
    app.set_solver_option("method", "gear")?;
    assert_eq!(app.session.solver_in_effect().0.id(), "gear");
    assert!(app.drain_platform_requests().is_empty());

    app.session
        .execute(
            "workspace.load",
            &json!({
                "root": "/amp",
                "files": { "/amp/lunarschem.toml": "[workspace]\nschema = 1\n" }
            }),
        )
        .map_err(|e| e.to_string())?;
    app.set_solver_option("method", "gear")?;
    app.set_solver_option("trtol", "1")?;
    assert!(app.set_solver_option("trtol", "none").is_err());
    let save = |key: &str, value: &str| PlatformRequest::SaveWorkspaceSetting {
        root: "/amp".to_owned(),
        key: key.to_owned(),
        value: Some(value.to_owned()),
        local: false,
    };
    assert_eq!(
        app.drain_platform_requests(),
        vec![save("sim.method", "gear"), save("sim.trtol", "1")]
    );
    // The file has the say from now on, and the panel shows what it says.
    assert_eq!(app.session.solver_in_effect().0.id(), "trap");
    app.sync_sim_drafts_from_session();
    app.session
        .execute(
            "workspace.load",
            &json!({
                "root": "/amp",
                "files": { "/amp/lunarschem.toml": "[workspace]\nschema = 1\n[sim]\ntrtol = 1\n" }
            }),
        )
        .map_err(|e| e.to_string())?;
    app.sync_sim_drafts_from_session();
    assert_eq!(app.sim_ui.trtol, "1");
    Ok(())
}

/// A run used to write the `trtol` that a field had shown before the workspace was opened.
#[test]
fn a_run_leaves_the_trtol_of_the_workspace_alone() -> Result<(), String> {
    let mut app = LunarSchemUi::new_on_home();
    app.session
        .execute(
            "workspace.load",
            &json!({
                "root": "/amp",
                "files": { "/amp/lunarschem.toml": "[workspace]\nschema = 1\n[sim]\ntrtol = 1\n" }
            }),
        )
        .map_err(|e| e.to_string())?;
    let saves = |app: &mut LunarSchemUi| {
        let asked = app.drain_platform_requests();
        asked
            .into_iter()
            .filter_map(|r| match r {
                PlatformRequest::SaveWorkspaceSetting { value, .. } => value,
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    app.trigger_run_sim();
    app.apply_sim_config_drafts()?;
    assert!(saves(&mut app).is_empty());
    assert_eq!(app.session.solver_in_effect().1, "1");

    app.sim_ui.trtol = "3".to_owned();
    app.apply_sim_config_drafts()?;
    assert_eq!(saves(&mut app), ["3"]);
    Ok(())
}

/// The command search opens on the Home page too, and what is chosen there shows the workspace.
#[test]
fn the_command_search_works_from_home() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = open_amp(false)?;
    app.view = AppView::Home;
    app.toggle_command_palette();
    frame(&mut app, &ctx, Vec::new());
    frame(
        &mut app,
        &ctx,
        vec![Event::Text("Digital Sources".to_owned())],
    );
    frame(&mut app, &ctx, Vec::new());
    assert!(app.last_layout.control_rects.contains_key("palette.input"));
    let enter = |pressed| Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    frame(&mut app, &ctx, vec![enter(true), enter(false)]);
    frame(&mut app, &ctx, Vec::new());
    assert!(!app.command_palette_open);
    assert_eq!(app.view, AppView::Workspace);
    Ok(())
}

#[test]
fn recent_workspace_can_be_removed_from_explorer_and_home() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.workspace_ui.prefs.recent = vec!["/work/my-pwm".to_owned(), "/work/my-amp".to_owned()];
    app.open_panel(lunarschem_ui_egui::PanelId::Workspace);
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());

    let r0 = app
        .last_layout
        .control_rects
        .get("workspace_explorer.recent.remove.0")
        .copied()
        .ok_or("missing remove.0")?;
    let r1 = app
        .last_layout
        .control_rects
        .get("workspace_explorer.recent.remove.1")
        .copied()
        .ok_or("missing remove.1")?;
    assert!(
        (r0.center().x - r1.center().x).abs() < 0.5,
        "remove buttons must align in the same column: r0={r0:?}, r1={r1:?}"
    );

    // Remove first recent entry from the Workspace Explorer sidebar.
    click(&mut app, &ctx, "workspace_explorer.recent.remove.0")?;
    assert_eq!(app.workspace_ui.prefs.recent, ["/work/my-amp"]);

    // Remove the remaining entry from Home -> Workspace.
    app.view = AppView::Home;
    app.home_section = HomeSection::Workspace;
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, "workspace.recent.remove./work/my-amp")?;
    assert!(app.workspace_ui.prefs.recent.is_empty());
    Ok(())
}
