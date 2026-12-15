// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless `egui::Context` tests for workspaces: the question about a workspace's tool
//! paths, the Workspace page, the Start page's workspace list and Preferences > Tools.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use ferroschem_ui_egui::{
    FerroSchemUi, HomeSection, PlatformRequest, PrefsCategory, ToolPathRow, search_texts,
};
use serde_json::json;

const W: f32 = 1280.0;
const H: f32 = 800.0;

fn frame(app: &mut FerroSchemUi, ctx: &egui::Context, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(W, H))),
        events,
        ..RawInput::default()
    };
    let _ = ctx.run(input, |ctx| app.ui(ctx));
}

fn click(app: &mut FerroSchemUi, ctx: &egui::Context, id: &str) -> Result<(), String> {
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
fn open_amp(tools: bool) -> Result<FerroSchemUi, String> {
    let mut app = FerroSchemUi::new_on_home();
    let mut shared = "[pdk]\ncorner = \"tt\"\n".to_owned();
    if tools {
        shared.push_str("[tools]\nngspice = \"/opt/ngspice/bin/ngspice\"\n");
    }
    app.session
        .execute(
            "workspace.load",
            &json!({ "root": "/amp", "files": { "/amp/ferroschem.toml": shared } }),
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
    assert_eq!(app.window_title(), "amp - FerroSchem");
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
    let mut app = FerroSchemUi::new_on_home();
    app.env_status.tools = vec![ToolPathRow {
        key: "ngspice".to_owned(),
        label: "ngspice".to_owned(),
        found: true,
        path: "/usr/bin/ngspice".to_owned(),
        source: "found on PATH".to_owned(),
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
    let mut app = FerroSchemUi::new_on_home();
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
                "/amp/ferroschem.toml": "[ai]\nprovider = \"team server\"\nmodel = \"large\"\n"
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
                "/amp/ferroschem.toml": "[ai]\nprovider = \"elsewhere\"\n"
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
