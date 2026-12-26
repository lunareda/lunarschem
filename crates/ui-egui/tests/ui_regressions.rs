// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` regression tests for Browser layer toggles,
//! Home-view toast visibility, SPICE preview layout clearance, and responsive Home views.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_core::LayerRole;
use lunarschem_ui_egui::{
    AppView, HomeSection, InputMode, LunarSchemUi, NetlistExportFormat, PlatformRequest, UiThemeId,
    WaveformViewMode, builtin_samples,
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

fn click_at(ui_state: &mut LunarSchemUi, ctx: &egui::Context, width: f32, height: f32, pos: Pos2) {
    let mut hover = default_input(width, height);
    hover.events.push(Event::PointerMoved(pos));
    run_frame(ui_state, ctx, hover);

    let mut press = default_input(width, height);
    press.events.push(Event::PointerMoved(pos));
    press.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, press);

    let mut release = default_input(width, height);
    release.events.push(Event::PointerMoved(pos));
    release.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, release);
}

#[test]
fn browser_layer_single_click_and_press_drag_toggle_reliably() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    // Run two warmup frames so floating `Area` rects settle.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let wires_rect = app
        .last_layout
        .control_rects
        .get("browser.layer.Wires")
        .copied()
        .ok_or("missing browser.layer.Wires rect")?;
    let body_rect = app
        .last_layout
        .control_rects
        .get("browser.layer.Symbol Body")
        .copied()
        .ok_or("missing browser.layer.Symbol Body rect")?;

    // 1. Multi-frame normal click on `Wires` must hide it and keep it hidden after release.
    click_at(&mut app, &ctx, 1280.0, 800.0, wires_rect.center());
    assert!(
        app.hidden_layers.contains(&LayerRole::Wire),
        "single click must hide Wires layer instead of double-toggling on release"
    );

    // 2. A second normal click restores `Wires`.
    click_at(&mut app, &ctx, 1280.0, 800.0, wires_rect.center());
    assert!(
        !app.hidden_layers.contains(&LayerRole::Wire),
        "second click must restore Wires layer"
    );

    // 3. Press on `Wires` and drag across `Symbol Body` while holding primary button
    //    must hide both layers and keep them hidden on release.
    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(wires_rect.center()));
    press.events.push(Event::PointerButton {
        pos: wires_rect.center(),
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, press);

    let mut sweep = default_input(1280.0, 800.0);
    sweep.events.push(Event::PointerMoved(body_rect.center()));
    run_frame(&mut app, &ctx, sweep);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(body_rect.center()));
    release.events.push(Event::PointerButton {
        pos: body_rect.center(),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, release);

    assert!(app.hidden_layers.contains(&LayerRole::Wire));
    assert!(app.hidden_layers.contains(&LayerRole::SymbolBody));
    Ok(())
}

#[test]
fn toast_notice_renders_and_dismisses_on_home_view() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    app.report_error("Browser file picker arrives in M7.".to_owned());

    run_frame(&mut app, &ctx, default_input(928.0, 740.0));
    run_frame(&mut app, &ctx, default_input(928.0, 740.0));

    assert_eq!(app.view, AppView::Home);
    let close_rect = app
        .last_layout
        .control_rects
        .get("toast.error.close")
        .copied()
        .ok_or("toast.error.close must render on Home view")?;
    assert!(
        close_rect.right() <= 928.0,
        "toast close button must stay inside viewport"
    );

    click_at(&mut app, &ctx, 928.0, 740.0, close_rect.center());
    assert!(
        app.last_error().is_none(),
        "clicking toast close on Home must dismiss the notice"
    );
    Ok(())
}

#[test]
fn spice_preview_card_clears_browser_and_inspector_panels() -> Result<(), &'static str> {
    for (w, h) in [(928.0_f32, 740.0_f32), (1280.0_f32, 800.0_f32)] {
        let ctx = egui::Context::default();
        let mut app = LunarSchemUi::new();
        app.open_netlist_preview(NetlistExportFormat::Spice);

        // Two frames so floating `Window` panels converge to final rects.
        run_frame(&mut app, &ctx, default_input(w, h));
        run_frame(&mut app, &ctx, default_input(w, h));

        let browser = app.last_layout.browser_rect.ok_or("missing browser_rect")?;
        let inspector = app
            .last_layout
            .inspector_rect
            .ok_or("missing inspector_rect")?;
        let spice = app
            .last_layout
            .netlist_preview_rect
            .ok_or("missing netlist_preview_rect")?;

        assert!(
            spice.left() >= browser.right() - 1.0,
            "SPICE card left ({}) overlaps Browser right ({}) at {w}x{h}",
            spice.left(),
            browser.right()
        );
        assert!(
            spice.right() <= inspector.left() + 1.0,
            "SPICE card right ({}) overlaps Inspector left ({}) at {w}x{h}",
            spice.right(),
            inspector.left()
        );
    }
    Ok(())
}

#[test]
fn home_sample_cards_and_shortcuts_fit_within_narrow_viewport() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();

    // Start page at narrow 638x740 viewport: all 3 sample cards must stay inside 638px
    // and wrap vertically into multiple rows instead of overflowing horizontally.
    run_frame(&mut app, &ctx, default_input(638.0, 740.0));
    run_frame(&mut app, &ctx, default_input(638.0, 740.0));

    let mut card_tops = Vec::new();
    for id in [
        "home.sample.rc_lowpass",
        "home.sample.divider_lsch",
        "home.sample.res_sym",
    ] {
        let rect = app
            .last_layout
            .control_rects
            .get(id)
            .copied()
            .ok_or("missing sample card rect")?;
        assert!(
            rect.right() <= 638.0,
            "sample card `{id}` overflows 638px viewport (right = {})",
            rect.right()
        );
        card_tops.push(rect.top());
    }
    assert!(
        card_tops[2] > card_tops[0] + 20.0,
        "third sample card must wrap below first card at 638px width (tops = {card_tops:?})"
    );

    // Shortcuts page at narrow 638x740 viewport: no row may overflow 638px horizontally.
    app.home_section = HomeSection::Shortcuts;
    run_frame(&mut app, &ctx, default_input(638.0, 740.0));
    run_frame(&mut app, &ctx, default_input(638.0, 740.0));

    let shortcut_rects: Vec<_> = app
        .last_layout
        .control_rects
        .iter()
        .filter(|(k, _)| k.starts_with("home.shortcut."))
        .collect();
    assert!(!shortcut_rects.is_empty());
    for (id, rect) in shortcut_rects {
        assert!(
            rect.right() <= 638.0,
            "shortcut row `{id}` overflows 638px viewport (right = {})",
            rect.right()
        );
    }
    Ok(())
}

#[test]
fn spice_preview_card_clears_assistant_panel_and_exposes_export_button() -> Result<(), &'static str>
{
    for (w, h) in [(1280.0_f32, 800.0_f32), (1500.0_f32, 900.0_f32)] {
        let ctx = egui::Context::default();
        let mut app = LunarSchemUi::new();
        app.set_show_ai_features(true);
        app.toggle_assistant_panel();
        app.open_netlist_preview(NetlistExportFormat::Spice);

        // Two frames so floating `Window` panels converge to final rects.
        run_frame(&mut app, &ctx, default_input(w, h));
        run_frame(&mut app, &ctx, default_input(w, h));

        let browser = app.last_layout.browser_rect.ok_or("missing browser_rect")?;
        let assistant = app
            .last_layout
            .assistant_panel_rect
            .ok_or("missing assistant_panel_rect")?;
        let spice = app
            .last_layout
            .netlist_preview_rect
            .ok_or("missing netlist_preview_rect")?;

        assert!(
            spice.left() >= browser.right() - 1.0,
            "SPICE card left ({}) overlaps Browser right ({}) at {w}x{h}",
            spice.left(),
            browser.right()
        );
        assert!(
            spice.right() <= assistant.left() + 1.0,
            "SPICE card right ({}) overlaps Assistant left ({}) at {w}x{h}",
            spice.right(),
            assistant.left()
        );

        let export_rect = app
            .last_layout
            .control_rects
            .get("netlist_preview.export")
            .copied()
            .ok_or("missing netlist_preview.export rect")?;
        let _ = app.drain_platform_requests();
        click_at(&mut app, &ctx, w, h, export_rect.center());
        let reqs = app.drain_platform_requests();
        assert!(
            matches!(
                reqs.as_slice(),
                [PlatformRequest::ExportNetlistDialog { format: NetlistExportFormat::Spice, suggested_name, .. }]
                    if suggested_name.ends_with(".cir")
            ),
            "clicking Export .cir must emit ExportNetlistDialog, got {reqs:?}"
        );
    }
    Ok(())
}

#[test]
fn spice_preview_clears_assistant_panel_at_1280x800_with_split_right() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let sample_raw = b"Title: test\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(vin)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n";
    app.deliver_raw_import("test.raw", sample_raw);
    app.set_waveform_mode(WaveformViewMode::SplitRight);
    app.set_show_ai_features(true);
    app.toggle_assistant_panel();
    app.open_netlist_preview(NetlistExportFormat::Spice);

    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    }

    let assistant = app
        .last_layout
        .assistant_panel_rect
        .ok_or("missing assistant_panel_rect")?;
    let spice = app
        .last_layout
        .netlist_preview_rect
        .ok_or("missing netlist_preview_rect")?;

    let intersection = assistant.intersect(spice);
    assert!(
        !intersection.is_positive(),
        "SPICE preview ({spice:?}) overlaps Assistant Panel ({assistant:?}) by {intersection:?}"
    );
    Ok(())
}

#[test]
fn narrow_638x740_workspace_auto_collapses_side_panels_leaving_usable_canvas()
-> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    assert!(!app.panels.browser.collapsed);
    assert!(!app.panels.inspector.collapsed);

    // Run two frames at narrow 638x740 mobile/split-screen viewport.
    run_frame(&mut app, &ctx, default_input(638.0, 740.0));
    run_frame(&mut app, &ctx, default_input(638.0, 740.0));

    assert!(
        app.panels.browser.collapsed,
        "Browser must auto-collapse when workspace narrows to 638px"
    );
    assert!(
        app.panels.inspector.collapsed,
        "Inspector must auto-collapse when workspace narrows to 638px"
    );

    let browser = app.last_layout.browser_rect.ok_or("missing browser_rect")?;
    let inspector = app
        .last_layout
        .inspector_rect
        .ok_or("missing inspector_rect")?;
    let visible_corridor = inspector.left() - browser.right();
    assert!(
        visible_corridor >= 340.0,
        "narrow workspace must leave >= 340px visible canvas corridor, got {visible_corridor} (browser={browser:?}, inspector={inspector:?})"
    );
    Ok(())
}

#[test]
fn narrow_640x740_top_bar_controls_and_tabs_do_not_overlap() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    app.open_new_tab();
    app.load_sample(rc);
    app.persistence_status = Some(lunarschem_ui_egui::PersistenceStatus::Error {
        message: "full".to_owned(),
        offline: false,
    });
    app.set_show_ai_features(true);

    run_frame(&mut app, &ctx, default_input(640.0, 740.0));
    run_frame(&mut app, &ctx, default_input(640.0, 740.0));

    let keys = [
        "top.tab.0",
        "top.tab.1",
        "top.persistence_status",
        "top.script_console",
        "top.ai_assistant",
        "top.theme",
        "top.shortcuts",
        "top.preferences",
    ];
    let rects: Vec<(&str, egui::Rect)> = keys
        .iter()
        .filter_map(|&k| {
            app.last_layout
                .control_rects
                .get(k)
                .copied()
                .map(|r| (k, r))
        })
        .collect();
    assert_eq!(
        rects.len(),
        keys.len(),
        "expected all top bar rects at 640x740, got {:?}",
        app.last_layout.control_rects.keys().collect::<Vec<_>>()
    );

    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            let (ka, ra) = rects[i];
            let (kb, rb) = rects[j];
            let overlap = ra.intersect(rb);
            assert!(
                !overlap.is_positive(),
                "top bar controls `{ka}` ({ra:?}) and `{kb}` ({rb:?}) overlap by {overlap:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn phone_top_bar_moves_its_right_buttons_into_more_and_keeps_new_tab_clear()
-> Result<(), &'static str> {
    // At 360 pt the tab's close button sat over Run and New Tab under the
    // console button, out of reach (2026-12-13).
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    app.set_show_ai_features(true);
    // A phone draws with touch sizes.
    app.input_mode = InputMode::Touch;
    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(360.0, 800.0));
    }

    let rects = &app.last_layout.control_rects;
    let more = rects.get("top.more").copied().ok_or("missing top.more")?;
    let new_tab = rects
        .get("top.tab.new")
        .copied()
        .ok_or("missing top.tab.new")?;
    let screen = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(360.0, 800.0));
    assert!(screen.contains_rect(more) && screen.contains_rect(new_tab));
    for (key, rect) in rects.iter().filter(|(k, _)| k.starts_with("top.")) {
        if key.starts_with("top.tab") || key.starts_with("top.theme.") {
            continue;
        }
        assert!(
            !rect.intersect(new_tab).is_positive(),
            "`{key}` ({rect:?}) covers New Tab ({new_tab:?})"
        );
    }
    // Their buttons live in the More menu on a phone.
    assert!(!rects.contains_key("top.theme"));
    assert!(!rects.contains_key("top.shortcuts"));
    assert!(!rects.contains_key("top.preferences"));
    Ok(())
}

#[test]
fn phone_more_menu_lists_themes_in_reach_and_picks_one() -> Result<(), &'static str> {
    // On an iPhone the Theme submenu opened under the More menu and no
    // theme could be picked (2026-12-13).
    let (w, h) = (390.0, 844.0);
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    // The clicks below are mouse clicks, which leave touch mode.
    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(w, h));
    }
    let more = app
        .last_layout
        .control_rects
        .get("top.more")
        .copied()
        .ok_or("missing top.more")?;
    click_at(&mut app, &ctx, w, h, more.center());
    run_frame(&mut app, &ctx, default_input(w, h));

    let rects = app.last_layout.control_rects.clone();
    let preferences = rects
        .get("top.preferences")
        .copied()
        .ok_or("the More menu did not open")?;
    let screen = Rect::from_min_max(Pos2::ZERO, Pos2::new(w, h));
    let target = UiThemeId::all()
        .into_iter()
        .find(|id| *id != app.theme_id)
        .ok_or("only one theme")?;
    for id in UiThemeId::all() {
        let rect = rects
            .get(&format!("top.theme.{}", id.slug()))
            .copied()
            .ok_or("a theme is missing from the More menu")?;
        assert!(screen.contains_rect(rect), "{} is off screen", id.slug());
        assert!(
            !rect.intersect(preferences).is_positive(),
            "{} sits under Preferences",
            id.slug()
        );
    }
    let pick = rects
        .get(&format!("top.theme.{}", target.slug()))
        .copied()
        .ok_or("missing theme")?;
    click_at(&mut app, &ctx, w, h, pick.center());
    assert_eq!(app.theme_id, target);
    Ok(())
}

#[test]
fn phone_tab_list_opens_rows_and_switches_tabs() -> Result<(), &'static str> {
    // On a phone the open files and pages sit in one dropdown, since the
    // strip was hard to scroll sideways with a finger (2026-12-13).
    let (w, h) = (390.0, 844.0);
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    app.open_new_tab();
    app.input_mode = InputMode::Touch;
    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(w, h));
    }
    let rects = app.last_layout.control_rects.clone();
    let menu = rects
        .get("top.tab.menu")
        .copied()
        .ok_or("missing top.tab.menu")?;
    let new_tab = rects
        .get("top.tab.new")
        .copied()
        .ok_or("missing top.tab.new")?;
    assert!(!menu.intersect(new_tab).is_positive());
    // The tabs themselves stay in the closed list.
    assert!(!rects.contains_key("top.tab.0"));

    click_at(&mut app, &ctx, w, h, menu.center());
    run_frame(&mut app, &ctx, default_input(w, h));
    let rects = app.last_layout.control_rects.clone();
    let first = rects
        .get("top.tab.0")
        .copied()
        .ok_or("the list did not open")?;
    let second = rects.get("top.tab.1").copied().ok_or("missing tab 1")?;
    // One tab to a row.
    assert!(second.top() >= first.bottom() - 0.5);
    assert!(app.tab_summaries()[1].active);

    click_at(&mut app, &ctx, w, h, first.center());
    run_frame(&mut app, &ctx, default_input(w, h));
    assert!(app.tab_summaries()[0].active);
    // Picking a tab closes the list.
    assert!(!app.last_layout.control_rects.contains_key("top.tab.1"));
    Ok(())
}

#[test]
fn desktop_tabs_that_overflow_get_a_list_of_every_tab() -> Result<(), &'static str> {
    // With many files open the strip could not be scrolled and later tabs
    // were out of reach (2026-12-21).
    let (w, h) = (1280.0, 800.0);
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    for _ in 0..24 {
        app.load_sample(rc);
        app.open_new_tab();
    }
    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(w, h));
    }
    let list = app
        .last_layout
        .control_rects
        .get("top.tab.overflow")
        .copied()
        .ok_or("no list of tabs beside a full strip")?;
    click_at(&mut app, &ctx, w, h, list.center());
    run_frame(&mut app, &ctx, default_input(w, h));
    let rects = app.last_layout.control_rects.clone();
    let first = rects.get("top.tab.0").copied().ok_or("missing tab 0")?;
    assert!(rects.contains_key("top.tab.list"), "the list did not open");
    click_at(&mut app, &ctx, w, h, first.center());
    run_frame(&mut app, &ctx, default_input(w, h));
    assert!(app.tab_summaries()[0].active);
    Ok(())
}

#[test]
fn phone_tab_list_is_narrow_and_shows_every_row() -> Result<(), &'static str> {
    // The list took nearly the whole width and showed only two and a half
    // rows on an iPhone (2026-12-13).
    let (w, h) = (390.0, 844.0);
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    for _ in 0..4 {
        app.open_new_tab();
    }
    app.input_mode = InputMode::Touch;
    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(w, h));
    }
    let menu = app
        .last_layout
        .control_rects
        .get("top.tab.menu")
        .copied()
        .ok_or("missing top.tab.menu")?;
    click_at(&mut app, &ctx, w, h, menu.center());
    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(w, h));
    }
    let rects = app.last_layout.control_rects.clone();
    let list = rects
        .get("top.tab.list")
        .copied()
        .ok_or("the list did not open")?;
    assert!(list.width() <= w * 0.75, "list is {} wide", list.width());
    let count = app.tab_summaries().len();
    assert!(count >= 5);
    for i in 0..count {
        let row = rects
            .get(&format!("top.tab.{i}"))
            .copied()
            .ok_or("missing a tab row")?;
        assert!(
            row.bottom() <= list.bottom() + 0.5 && row.top() >= list.top() - 0.5,
            "row {i} at {row:?} is cut off by {list:?}"
        );
    }
    Ok(())
}

#[test]
fn sideways_phone_collapses_both_side_cards() -> Result<(), &'static str> {
    // An 844x390 phone is wider than the narrow-canvas limit, so both cards
    // opened over a canvas only 316 pt tall (2026-12-13).
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    run_frame(&mut app, &ctx, default_input(844.0, 390.0));
    run_frame(&mut app, &ctx, default_input(844.0, 390.0));
    assert!(
        app.panels.browser.collapsed,
        "Browser must collapse on a sideways phone"
    );
    assert!(
        app.panels.inspector.collapsed,
        "Inspector must collapse on a sideways phone"
    );
    Ok(())
}

#[test]
fn a_touch_switches_to_touch_mode_and_a_mouse_move_switches_back() {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    run_frame(&mut app, &ctx, default_input(800.0, 600.0));
    assert_eq!(app.input_mode, InputMode::Pointer);

    let mut touch = default_input(800.0, 600.0);
    touch.events.push(Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(1),
        phase: egui::TouchPhase::Start,
        pos: Pos2::new(400.0, 300.0),
        force: None,
    });
    touch
        .events
        .push(Event::PointerMoved(Pos2::new(400.0, 300.0)));
    run_frame(&mut app, &ctx, touch);
    assert_eq!(app.input_mode, InputMode::Touch);
    assert!(app.typography.touch, "touch mode must reach the typography");
    assert!(app.typography.base_size() > app.typography.sanitized().ui_size);

    let mut mouse = default_input(800.0, 600.0);
    mouse
        .events
        .push(Event::PointerMoved(Pos2::new(410.0, 300.0)));
    run_frame(&mut app, &ctx, mouse);
    assert_eq!(app.input_mode, InputMode::Pointer);
    assert!(!app.typography.touch);
}

#[test]
fn home_sample_preserves_dirty_tab_in_new_tab() -> Result<(), &'static str> {
    let mut app = LunarSchemUi::new();
    let divider = builtin_samples()
        .iter()
        .find(|s| s.id == "divider_lsch")
        .ok_or("missing divider_lsch sample")?;

    // Make the initial active tab dirty.
    app.commit_wire(
        lunarschem_core::Point::new(0.0, 0.0),
        lunarschem_core::Point::new(40.0, 0.0),
        lunarschem_ui_egui::WireElbowMode::HorizontalFirst,
    );
    assert!(app.is_active_dirty());
    let dirty_tab_id = app.active_tab_id();
    let initial_tabs = app.tab_count();

    // Opening a sample safely must preserve the dirty tab and open the sample in a new tab.
    app.open_sample(divider);
    assert_eq!(app.tab_count(), initial_tabs + 1);
    assert_ne!(app.active_tab_id(), dirty_tab_id);
    assert!(!app.is_active_dirty());
    let summaries = app.tab_summaries();
    assert!(
        summaries.iter().any(|t| t.id == dirty_tab_id && t.dirty),
        "original dirty tab must stay open and dirty"
    );

    Ok(())
}

#[test]
fn closing_dirty_tab_prompts_confirmation_and_discard_or_cancel_works() -> Result<(), &'static str>
{
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let tab1_id = app.active_tab_id();
    let tab2_id = app.open_new_tab();
    app.commit_wire(
        lunarschem_core::Point::new(0.0, 0.0),
        lunarschem_core::Point::new(40.0, 0.0),
        lunarschem_ui_egui::WireElbowMode::HorizontalFirst,
    );
    assert!(app.is_active_dirty());
    assert_eq!(app.tab_count(), 2);

    // Requesting close on a dirty tab opens the modal without discarding edits.
    assert!(!app.request_close_tab(1));
    assert_eq!(app.tab_count(), 2);
    let pending = app
        .pending_tab_close
        .as_ref()
        .ok_or("expected pending_tab_close modal state")?;
    assert_eq!(pending.tab_id, tab2_id);

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .control_rects
            .contains_key("modal.close_tab.discard")
    );
    assert!(
        app.last_layout
            .control_rects
            .contains_key("modal.close_tab.cancel")
    );

    // Cancel keeps the dirty tab intact.
    app.cancel_pending_tab_close();
    assert!(app.pending_tab_close.is_none());
    assert_eq!(app.tab_count(), 2);

    // Re-request and confirm discard removes the dirty tab and restores tab 1.
    assert!(!app.request_close_tab(1));
    assert!(app.confirm_discard_pending_tab_close());
    assert!(app.pending_tab_close.is_none());
    assert_eq!(app.tab_count(), 1);
    assert_eq!(app.active_tab_id(), tab1_id);
    Ok(())
}

#[test]
fn preferences_typography_controls_register_and_scale_workspace_chrome() -> Result<(), &'static str>
{
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    app.home_section = lunarschem_ui_egui::HomeSection::Preferences;
    app.set_prefs_category(lunarschem_ui_egui::PrefsCategory::Typography);

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    for key in [
        "prefs.font.ui",
        "prefs.font.code.jetbrains_mono",
        "prefs.font.code.hack",
        "prefs.font.ui_size",
        "prefs.font.code_size",
        "prefs.font.reset",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(key),
            "missing preferences font control `{key}`"
        );
    }

    app.set_ui_font(lunarschem_ui_egui::UiFontFamily::IbmPlexSans);
    app.set_ui_font_size(15.0);
    app.view = lunarschem_ui_egui::AppView::Workspace;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let top_rect = app.last_layout.top_bar_rect.ok_or("missing top_bar_rect")?;
    let hist_rect = app
        .last_layout
        .history_bar_rect
        .ok_or("missing history_bar_rect")?;
    assert!(
        top_rect.height() >= 36.0,
        "expected top bar to grow cleanly for 15pt UI font, got {}",
        top_rect.height()
    );
    assert!(
        hist_rect.height() >= 36.0,
        "expected history bar to grow cleanly for 15pt UI font, got {}",
        hist_rect.height()
    );
    Ok(())
}

/// At 640 points and wider the toolbars keep their labels, hint and coordinates.
#[test]
fn toolbars_at_640_points_and_wider_keep_labels_and_readout() -> Result<(), &'static str> {
    for width in [640.0_f32, 700.0, 900.0, 1280.0] {
        let ctx = egui::Context::default();
        let mut app = LunarSchemUi::new();
        run_frame(&mut app, &ctx, default_input(width, 740.0));
        let out = run_frame(&mut app, &ctx, default_input(width, 740.0));
        let rects = &app.last_layout.control_rects;
        let fit = rects.get("nav.fit").ok_or("no nav.fit")?;
        assert!(fit.width() > 40.0, "{width}: Fit lost its label");
        assert!(
            rects.contains_key("nav.grid.spacing"),
            "{width}: no grid step"
        );
        assert!(
            rects.contains_key("ribbon.search_commands"),
            "{width}: no search"
        );
        let readout = out.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Text(t) => {
                t.galley.job.text.contains('·') || t.galley.job.text.contains("---")
            }
            _ => false,
        });
        assert!(readout, "{width}: the hint and coordinates are gone");
    }
    Ok(())
}

#[test]
fn top_shortcuts_button_opens_centred_overlay_even_with_docked_waveforms()
-> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let rc = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("missing rc_lowpass sample")?;
    app.load_sample(rc);
    app.set_waveform_mode(lunarschem_ui_egui::WaveformViewMode::SplitRight);
    app.open_panel(lunarschem_ui_egui::PanelId::Waveforms);

    let (w, h) = (1280.0_f32, 800.0_f32);
    run_frame(&mut app, &ctx, default_input(w, h));
    run_frame(&mut app, &ctx, default_input(w, h));

    let btn = app
        .last_layout
        .control_rects
        .get("top.shortcuts")
        .copied()
        .ok_or("missing top.shortcuts")?;
    click_at(&mut app, &ctx, w, h, btn.center());
    run_frame(&mut app, &ctx, default_input(w, h));
    assert!(app.shortcuts_overlay_open);

    let overlay = app
        .last_layout
        .control_rects
        .get("shortcuts.overlay")
        .copied()
        .ok_or("missing shortcuts.overlay")?;
    assert!(
        (overlay.center().x - w * 0.5).abs() < 20.0,
        "expected shortcuts overlay centred in window (x~{}), got {:?}",
        w * 0.5,
        overlay
    );
    assert!(
        overlay.width() >= 600.0,
        "expected full-width shortcuts overlay, got {}",
        overlay.width()
    );

    // On Home, the top-right shortcuts icon opens the Home Shortcuts page.
    app.shortcuts_overlay_open = false;
    app.view = lunarschem_ui_egui::AppView::Home;
    app.home_section = lunarschem_ui_egui::HomeSection::Start;
    run_frame(&mut app, &ctx, default_input(w, h));
    let home_btn = app
        .last_layout
        .control_rects
        .get("top.shortcuts")
        .copied()
        .ok_or("missing top.shortcuts on Home")?;
    click_at(&mut app, &ctx, w, h, home_btn.center());
    assert_eq!(app.home_section, lunarschem_ui_egui::HomeSection::Shortcuts);
    Ok(())
}
