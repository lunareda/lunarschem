// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for M5 Phase 4: multi-doc `WorkspaceTab`s,
//! Top App Bar `File` menu, keyboard shortcuts, dirty `*` tracking, and `PlatformRequest`s.

use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect};
use ferroschem_core::Document;
use ferroschem_core::Point;
use ferroschem_ui_egui::{
    AppView, BuiltinSample, FerroSchemUi, NetlistExportFormat, PersistenceStatus, PlatformRequest,
    WireElbowMode, builtin_samples,
};

fn run_frame(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
}

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn press_shortcut(ui_state: &mut FerroSchemUi, ctx: &egui::Context, key: Key, mods: Modifiers) {
    let mut input = default_input(1280.0, 800.0);
    input.modifiers = mods;
    input.events.push(Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: mods,
    });
    run_frame(ui_state, ctx, input);
}

#[test]
fn top_bar_registers_file_menu_save_and_multi_doc_tabs() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    for control in [
        "top.home",
        "top.file",
        "top.save",
        "top.tab.0",
        "top.tab.active",
        "top.tab.new",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(control),
            "missing top bar control `{control}`"
        );
    }
    assert!(
        !app.last_layout
            .registered_controls
            .contains("top.tab.close.0")
    );

    // Cmd/Ctrl+N opens a second tab and shows per-tab close controls.
    press_shortcut(&mut app, &ctx, Key::N, Modifiers::COMMAND);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(app.tab_count(), 2);
    assert_eq!(app.active_tab_index(), 1);
    for control in [
        "top.tab.0",
        "top.tab.1",
        "top.tab.close.0",
        "top.tab.close.1",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(control),
            "missing multi-tab control `{control}`"
        );
    }
}

#[test]
fn file_shortcuts_and_export_spice_emit_platform_requests_without_dialogs() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();
    let tab1_id = app.active_tab_id();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Cmd/Ctrl+O -> OpenFileDialog
    press_shortcut(&mut app, &ctx, Key::O, Modifiers::COMMAND);
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenFileDialog]
    );

    // Cmd/Ctrl+S on a tab without source_path -> SaveFileAsDialog
    press_shortcut(&mut app, &ctx, Key::S, Modifiers::COMMAND);
    assert!(matches!(
        app.drain_platform_requests().as_slice(),
        [PlatformRequest::SaveFileAsDialog {
            tab_id,
            suggested_name,
            is_symbol: false
        }] if *tab_id == tab1_id && suggested_name == "rc_lowpass.sch"
    ));

    // Once saved with a .sch path, Cmd/Ctrl+S emits direct SaveFile in xschem format,
    // while Shift+Cmd/Ctrl+S still emits SaveFileAsDialog.
    assert!(app.mark_tab_saved(tab1_id, Some("/tmp/filter.sch".to_owned())));
    app.commit_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        WireElbowMode::HorizontalFirst,
    );
    assert!(app.is_active_dirty());

    press_shortcut(&mut app, &ctx, Key::S, Modifiers::COMMAND);
    let save_reqs = app.drain_platform_requests();
    assert!(matches!(
        save_reqs.as_slice(),
        [PlatformRequest::SaveFile {
            tab_id,
            path,
            format,
            text
        }] if *tab_id == tab1_id
            && path == "/tmp/filter.sch"
            && format == "xschem"
            && text.contains("v {xschem version=")
    ));

    let shift_cmd = Modifiers::COMMAND | Modifiers::SHIFT;
    press_shortcut(&mut app, &ctx, Key::S, shift_cmd);
    assert!(matches!(
        app.drain_platform_requests().as_slice(),
        [PlatformRequest::SaveFileAsDialog { tab_id, .. }] if *tab_id == tab1_id
    ));

    // Export SPICE generates a real SPICE payload and suggests `<stem>.cir`.
    app.request_export_netlist(NetlistExportFormat::Spice);
    let spice_reqs = app.drain_platform_requests();
    assert!(matches!(
        spice_reqs.as_slice(),
        [PlatformRequest::ExportNetlistDialog {
            format: NetlistExportFormat::Spice,
            suggested_name,
            content
        }] if suggested_name == "filter.cir" && content.contains("R1")
    ));

    // Open a second document in a new tab, then close it with Cmd/Ctrl+W -> returns to tab 1.
    let tab2_id = app.open_document_in_new_tab(
        "second.fsch",
        "(ferroschem_sch (version 1))\n",
        Some("/tmp/second.fsch".to_owned()),
    )?;
    assert_eq!(app.tab_count(), 2);
    assert_eq!(app.active_tab_id(), tab2_id);
    assert!(!app.is_active_dirty());

    press_shortcut(&mut app, &ctx, Key::W, Modifiers::COMMAND);
    assert_eq!(app.tab_count(), 1);
    assert_eq!(app.active_tab_id(), tab1_id);
    assert!(app.is_active_dirty());

    // Home page also exposes Open File... button control and clickable Recent entries.
    app.view = AppView::Home;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("home.open_file")
    );
    assert!(
        app.last_layout
            .registered_controls
            .contains("home.recent.0")
    );
    Ok(())
}

#[test]
fn clicking_recent_item_on_home_page_emits_open_recent_platform_request() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();
    app.record_recent("designs/amp.fsch", "amp.fsch");

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let rect = app
        .last_layout
        .control_rects
        .get("home.recent.0")
        .copied()
        .ok_or_else(|| "expected `home.recent.0` button rect on Home page".to_owned())?;
    let center = rect.center();

    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(center));
    press.events.push(Event::PointerButton {
        pos: center,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, press);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(center));
    release.events.push(Event::PointerButton {
        pos: center,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, release);

    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenRecent {
            id: "designs/amp.fsch".to_owned(),
        }]
    );
    Ok(())
}

#[test]
fn persistence_status_badge_renders_only_when_host_provides_it() {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new();

    // Desktop default leaves `persistence_status` as `None`.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .registered_controls
            .contains("top.persistence_status")
    );

    app.view = AppView::Home;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .registered_controls
            .contains("home.persistence_status")
    );

    // Web host populates `Some(PersistenceStatus::...)`.
    app.persistence_status = Some(PersistenceStatus::SavedLocal { offline: true });
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("home.persistence_status")
    );

    app.view = AppView::Workspace;
    run_frame(&mut app, &ctx, default_input(928.0, 740.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("top.persistence_status")
    );
}

fn sample(id: &str) -> Result<&'static BuiltinSample, String> {
    builtin_samples()
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("missing sample `{id}`"))
}

#[test]
fn opening_an_example_keeps_the_open_schematic_and_reopening_switches() -> Result<(), String> {
    let mut app = FerroSchemUi::new();
    let first = app.active_tab_id();
    let title = app.tab_summaries()[0].title.clone();

    app.open_sample(sample("divider_fsch")?);
    let second = app.active_tab_id();
    assert_eq!(app.tab_count(), 2);
    assert_eq!(app.tab_summaries()[0].id, first);
    assert_eq!(app.tab_summaries()[0].title, title);

    app.commit_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        WireElbowMode::HorizontalFirst,
    );
    assert!(app.switch_tab(0));
    app.open_sample(sample("divider_fsch")?);
    assert_eq!(app.tab_count(), 2);
    assert_eq!(app.active_tab_id(), second);
    assert!(app.is_active_dirty(), "edits of the open sample were lost");
    Ok(())
}

#[test]
fn only_a_blank_untitled_tab_is_reused() -> Result<(), String> {
    let mut app = FerroSchemUi::new();
    app.open_new_tab();
    app.open_sample(sample("divider_fsch")?);
    assert_eq!(app.tab_count(), 2, "blank tab not reused by an example");

    app.open_new_tab();
    app.open_document("a.sch", "v {xschem version=3.4.8}\n", None)?;
    assert_eq!(app.tab_count(), 3, "blank tab not reused by a file");
    assert_eq!(app.active_tab_index(), 2);
    assert_eq!(app.tab_summaries()[2].title, "a.sch");

    // Drawn on and undone, the tab is no longer untouched.
    app.open_new_tab();
    app.commit_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        WireElbowMode::HorizontalFirst,
    );
    app.undo()?;
    app.open_document("b.sch", "v {xschem version=3.4.8}\n", None)?;
    assert_eq!(app.tab_count(), 5);

    // A parse error leaves a blank tab as it was.
    let blank = app.open_new_tab();
    assert!(app.open_document("bad.fsch", "(nonsense", None).is_err());
    assert_eq!((app.tab_count(), app.active_tab_id()), (6, blank));
    Ok(())
}

#[test]
fn a_user_file_named_like_a_sample_is_not_the_sample() -> Result<(), String> {
    let divider = sample("divider_fsch")?;
    let mut app = FerroSchemUi::new();
    let path = "/home/me/divider.fsch".to_owned();
    app.open_document(divider.doc_name, divider.text, Some(path.clone()))?;
    let user = app.active_tab_id();
    app.open_sample(divider);
    assert_eq!(app.tab_count(), 3);
    assert_ne!(app.active_tab_id(), user);

    // And each is found again by what it is.
    app.open_document(divider.doc_name, "ignored: already open", Some(path))?;
    assert_eq!((app.tab_count(), app.active_tab_id()), (3, user));
    assert_eq!(app.find_open_recent(divider.id), Some(2));
    Ok(())
}

#[test]
fn an_untitled_tab_with_only_properties_or_text_is_not_blank() -> Result<(), String> {
    for part in ["props", "netlist_blocks", "comment"] {
        let mut app = FerroSchemUi::new();
        app.open_new_tab();
        let Document::Schematic(sch) = &mut app.session.document else {
            return Err("not a schematic".to_owned());
        };
        match part {
            "comment" => sch.comment = "mine".to_owned(),
            "props" => sch.props.set("k", "v"),
            _ => sch.netlist_blocks.set("spice", ".op"),
        }
        let before = app.tab_count();
        app.open_sample(sample("divider_fsch")?);
        assert_eq!(app.tab_count(), before + 1, "{part} was lost");
    }
    Ok(())
}
