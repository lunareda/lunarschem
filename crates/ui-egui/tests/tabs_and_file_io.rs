// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for M5 Phase 4: multi-doc `WorkspaceTab`s,
//! Top App Bar `File` menu, keyboard shortcuts, dirty `*` tracking, and `PlatformRequest`s.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
use lunarschem_core::Document;
use lunarschem_core::Point;
use lunarschem_ui_egui::{
    AppView, BuiltinSample, LunarSchemUi, NetlistExportFormat, PanelId, PanelPlacement,
    PersistenceStatus, PlatformRequest, WireElbowMode, builtin_samples,
};

fn run_frame(
    ui_state: &mut LunarSchemUi,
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

fn press_shortcut(ui_state: &mut LunarSchemUi, ctx: &egui::Context, key: Key, mods: Modifiers) {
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
    let mut app = LunarSchemUi::new();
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
    // The lone tab holds a sample, so it can be closed; closing it leaves a
    // blank schematic, which has nothing to close.
    assert!(
        app.last_layout
            .registered_controls
            .contains("top.tab.close.0")
    );
    assert!(app.close_tab(0));
    app.last_layout = Default::default();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert_eq!(app.tab_count(), 1);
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
    let mut app = LunarSchemUi::new();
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
            is_symbol: false,
            ..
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
    // Undo changes the drawing, not the file it belongs to.
    for step in ["edit.undo", "edit.undo", "edit.redo", "edit.redo"] {
        let _ = app.session.execute(step, &serde_json::Value::Null);
        assert_eq!(app.session.top_document_name(), Some("filter.sch"));
    }

    press_shortcut(&mut app, &ctx, Key::S, Modifiers::COMMAND);
    let save_reqs = app.drain_platform_requests();
    assert!(matches!(
        save_reqs.as_slice(),
        [PlatformRequest::SaveFile {
            tab_id,
            path,
            format,
            text,
            ..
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
        "second.lsch",
        "(lunarschem_sch (version 1))\n",
        Some("/tmp/second.lsch".to_owned()),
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
    let mut app = LunarSchemUi::new_on_home();
    app.record_recent("designs/amp.lsch", "amp.lsch");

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
            id: "designs/amp.lsch".to_owned(),
        }]
    );
    Ok(())
}

#[test]
fn the_save_state_takes_room_in_the_top_bar_only_when_something_is_not_kept() {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();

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
    let mut shown = |status: PersistenceStatus| {
        app.persistence_status = Some(status);
        run_frame(&mut app, &ctx, default_input(928.0, 740.0));
        let controls = &app.last_layout.registered_controls;
        controls.contains("top.persistence_status")
    };
    assert!(!shown(PersistenceStatus::SavedLocal { offline: true }));
    assert!(shown(PersistenceStatus::Error {
        message: "full".to_owned(),
        offline: false,
    }));
}

fn sample(id: &str) -> Result<&'static BuiltinSample, String> {
    builtin_samples()
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("missing sample `{id}`"))
}

#[test]
fn opening_an_example_keeps_the_open_schematic_and_reopening_switches() -> Result<(), String> {
    let mut app = LunarSchemUi::new();
    let first = app.active_tab_id();
    let title = app.tab_summaries()[0].title.clone();

    app.open_sample(sample("divider_lsch")?);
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
    app.open_sample(sample("divider_lsch")?);
    assert_eq!(app.tab_count(), 2);
    assert_eq!(app.active_tab_id(), second);
    assert!(app.is_active_dirty(), "edits of the open sample were lost");
    Ok(())
}

#[test]
fn only_a_blank_untitled_tab_is_reused() -> Result<(), String> {
    let mut app = LunarSchemUi::new();
    app.open_new_tab();
    app.open_sample(sample("divider_lsch")?);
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
    assert!(app.open_document("bad.lsch", "(nonsense", None).is_err());
    assert_eq!((app.tab_count(), app.active_tab_id()), (6, blank));
    Ok(())
}

#[test]
fn a_user_file_named_like_a_sample_is_not_the_sample() -> Result<(), String> {
    let divider = sample("divider_lsch")?;
    let mut app = LunarSchemUi::new();
    let path = "/home/me/divider.lsch".to_owned();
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
        let mut app = LunarSchemUi::new();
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
        app.open_sample(sample("divider_lsch")?);
        assert_eq!(app.tab_count(), before + 1, "{part} was lost");
    }
    Ok(())
}

fn check(h: &Harness, names: &[String]) -> Result<(), String> {
    let bar = h.app.last_layout.top_bar_rect.ok_or("no top bar")?;
    let rects = names
        .iter()
        .map(|n| h.control(n).map(|r| (n, r)))
        .collect::<Result<Vec<(&String, Rect)>, _>>()?;
    for (i, (name, rect)) in rects.iter().enumerate() {
        if !(rect.width() >= 16.0 && bar.contains_rect(rect.shrink(0.5))) {
            return Err(format!("{name} {rect:?} not inside {bar:?}"));
        }
        for (other, b) in rects.iter().skip(i + 1) {
            if rect.shrink(0.5).intersects(b.shrink(0.5)) {
                return Err(format!("{name} overlaps {other}: {rect:?} {b:?}"));
            }
        }
    }
    Ok(())
}

#[test]
fn many_documents_and_panel_tabs_share_one_reachable_strip() -> Result<(), String> {
    let tabbed = [
        PanelId::Netlist,
        PanelId::Waveforms,
        PanelId::Erc,
        PanelId::SimSetup,
    ];
    for width in [1280.0, 640.0] {
        let mut h = Harness::new();
        h.size = Vec2::new(width, 740.0);
        for _ in 0..19 {
            h.app.open_new_tab();
        }
        for id in tabbed {
            h.open(id, PanelPlacement::FullTab);
        }
        let fixed = ["top.tab.new", "top.home", "top.theme", "top.script_console"];
        let in_reach = |h: &Harness, tab: String, close: String| {
            let mut names: Vec<String> = fixed.map(str::to_owned).to_vec();
            names.extend([tab, close.clone()]);
            check(h, &names).map_err(|e| format!("{width}: {e}"))?;
            if h.control(&close)?.right() > h.control("top.tab.new")?.left() {
                return Err(format!("{width}: {close} is past New Tab"));
            }
            Ok::<(), String>(())
        };
        for id in tabbed {
            h.app.open_panel(id);
            h.idle(40);
            let tab = format!("{}.top_tab", dock_support::prefix(id));
            let close = format!("{tab}.close");
            in_reach(&h, tab, close)?;
        }
        for index in [0, 19, 10] {
            h.app.switch_tab(index);
            h.idle(40);
            in_reach(
                &h,
                format!("top.tab.{index}"),
                format!("top.tab.close.{index}"),
            )?;
        }
        h.click("top.tab.new")?;
        assert_eq!(h.app.tab_summaries().len(), 21, "{width}");
    }
    Ok(())
}

#[test]
fn a_waveforms_tab_exists_only_while_it_is_open() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.idle(10);
    assert!(!h.has("top.tab.waveforms"), "results alone made a tab");

    h.key(Key::W, Modifiers::SHIFT);
    h.idle(10);
    h.control("top.tab.waveforms")?;
    h.click("waveform.top_tab.close")?;
    assert!(!h.has("top.tab.waveforms"));
    assert!(h.rect(PanelId::Waveforms).is_none());
    h.canvas()?;
    assert!(
        h.app.session.sim_dataset().is_some(),
        "results were dropped"
    );

    h.key(Key::W, Modifiers::SHIFT);
    h.idle(10);
    assert!(h.rect(PanelId::Waveforms).is_some());
    h.control("top.tab.waveforms")?;
    Ok(())
}

#[test]
fn ctrl_w_closes_the_panel_tab_and_then_the_document() {
    let mut h = Harness::new();
    h.app.open_new_tab();
    h.open(PanelId::Netlist, PanelPlacement::FullTab);
    h.key(Key::W, Modifiers::COMMAND);
    assert!(!h.app.panels.netlist.open);
    assert_eq!(h.app.tab_count(), 2);
    h.key(Key::W, Modifiers::COMMAND);
    assert_eq!(h.app.tab_count(), 1);
}

/// A run has a subcircuit as its file is. Edits that wait in another tab are not in it.
#[test]
fn a_run_says_that_a_part_open_beside_it_is_not_saved() -> Result<(), String> {
    let mut app = LunarSchemUi::new();
    let path = "C:\\design\\amp.lsch".to_owned();
    app.session
        .sheet_sources
        .insert("amp.lsch".to_owned(), "C:/design/amp.lsch".to_owned());
    let warned = |app: &LunarSchemUi| app.toasts.texts().any(|t| t.starts_with("amp.lsch has"));
    app.open_document_in_new_tab("amp.lsch", "(lunarschem_sch (version 1))\n", Some(path))?;
    for edited in [false, true] {
        if edited {
            app.switch_tab(1);
            app.commit_wire(
                Point::new(0.0, 0.0),
                Point::new(40.0, 0.0),
                WireElbowMode::HorizontalFirst,
            );
        }
        app.switch_tab(0);
        app.trigger_run_sim_interactive();
        assert_eq!(warned(&app), edited);
        app.cancel_running_sim();
    }
    Ok(())
}
