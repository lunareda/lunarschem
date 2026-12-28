// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the Home dashboard: Recents cards
//! open on click, and the Preferences two-pane page.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_ui_egui::{
    AppView, HomeSection, LunarSchemUi, PanelId, PlatformRequest, RecentDocEntry, RecentKind,
    UiThemeId,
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
fn recents_page_uses_multi_col_preview_cards_and_opens_on_click() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    app.record_recent("rc_lowpass.sch", "rc_lowpass.sch");
    app.record_recent("divider.lsch", "divider.lsch");
    app.home_section = HomeSection::Recents;

    // An example has no file on disk, and still is not "File not found".
    app.record_recent("/gone/old.lsch", "old.lsch");
    app.mark_missing_recents(|_| false);
    let missing: Vec<bool> = app.recent_docs.iter().map(|e| e.missing).collect();
    assert_eq!(missing, [true, false, false]);
    app.remove_recent("/gone/old.lsch");

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let r0 = app
        .last_layout
        .control_rects
        .get("home.recent.0")
        .copied()
        .ok_or("missing home.recent.0")?;
    let r1 = app
        .last_layout
        .control_rects
        .get("home.recent.1")
        .copied()
        .ok_or("missing home.recent.1")?;
    assert!(
        r1.left() > r0.right(),
        "expected Recents multi-column flex grid (`{r1:?}` right of `{r0:?}`)"
    );
    assert!(
        r0.height() > 140.0,
        "expected full PreviewCard height for recent entry, got {}",
        r0.height()
    );

    click_at(&mut app, &ctx, 1280.0, 800.0, r0.center());
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenRecent {
            id: "divider.lsch".to_owned(),
        }]
    );
    Ok(())
}

#[test]
fn a_pinned_recent_comes_first_and_remove_takes_only_that_entry() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    for name in ["a.lsch", "b.lsch", "c.lsch"] {
        app.record_recent(format!("/d/{name}"), name);
    }
    app.home_section = HomeSection::Recents;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Hovering the oldest card shows its pin button; pinning moves it to the top.
    let oldest = app
        .last_layout
        .control_rects
        .get("home.recent.2")
        .copied()
        .ok_or("missing home.recent.2")?;
    let mut hover = default_input(1280.0, 800.0);
    hover.events.push(Event::PointerMoved(oldest.center()));
    run_frame(&mut app, &ctx, hover);
    let pin = app
        .last_layout
        .control_rects
        .get("home.recent.2.pin")
        .copied()
        .ok_or("missing pin button")?;
    click_at(&mut app, &ctx, 1280.0, 800.0, pin.center());
    assert!(
        app.drain_platform_requests().is_empty(),
        "pinning opens nothing"
    );
    let order: Vec<String> = app
        .recents_in_display_order()
        .into_iter()
        .map(|(_, e)| e.name)
        .collect();
    assert_eq!(order[..3], ["a.lsch", "c.lsch", "b.lsch"]);

    // A pin survives opening the file again; a newer file goes under it.
    app.record_recent("/d/a.lsch", "a.lsch");
    app.record_recent("/d/e.lsch", "e.lsch");
    app.remove_recent("/d/b.lsch");
    let order: Vec<String> = app
        .recents_in_display_order()
        .into_iter()
        .map(|(_, e)| e.name)
        .collect();
    assert_eq!(order[..3], ["a.lsch", "e.lsch", "c.lsch"]);
    assert!(!order.iter().any(|n| n == "b.lsch"));
    Ok(())
}

#[test]
fn preferences_two_pane_switches_categories_and_restores_defaults() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    app.home_section = HomeSection::Preferences;
    app.set_theme(UiThemeId::Gruvbox);

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let cat_typo = app
        .last_layout
        .control_rects
        .get("prefs.cat.Typography")
        .copied()
        .ok_or("missing prefs.cat.Typography")?;
    let cat_sim = app
        .last_layout
        .control_rects
        .get("prefs.cat.Simulation")
        .copied()
        .ok_or("missing prefs.cat.Simulation")?;
    assert!(cat_sim.top() > cat_typo.bottom());

    // Clicking Typography renders font controls in the right detail pane.
    click_at(&mut app, &ctx, 1280.0, 800.0, cat_typo.center());
    assert!(
        app.last_layout
            .registered_controls
            .contains("prefs.font.ui"),
        "expected Typography detail controls after clicking category"
    );

    // Clicking Restore Defaults resets theme back to the default.
    let restore = app
        .last_layout
        .control_rects
        .get("prefs.restore_defaults")
        .copied()
        .ok_or("missing prefs.restore_defaults")?;
    click_at(&mut app, &ctx, 1280.0, 800.0, restore.center());
    assert_eq!(app.theme_id, UiThemeId::default());
    Ok(())
}

#[test]
fn start_opens_layouts_and_waveforms_and_lists_them_without_reading_them_as_schematics()
-> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new_on_home();
    // As stored from an earlier run: no previews yet.
    app.set_recent_docs(
        [
            ("/d/top.gds.gz", "top.gds.gz"),
            ("/d/tran.raw", "tran.raw"),
            ("/d/amp.lsch", "amp.lsch"),
        ]
        .into_iter()
        .map(|(id, name)| RecentDocEntry::new(id, name))
        .collect(),
    );
    // A layout is open in its tab, as after "LunarLayout", then the user went back to Start.
    app.open_panel(PanelId::Layout);
    app.view = AppView::Home;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // A binary layout or a large results file is never sent back to be read as schematic text.
    let asked: Vec<String> = app
        .take_recent_preview_requests()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(asked, ["/d/amp.lsch"]);
    assert_eq!(RecentKind::of("top.gds.gz"), RecentKind::Layout);
    assert_eq!(RecentKind::of("tran.raw"), RecentKind::Waveform);

    for (control, expected) in [
        ("home.open_layout", PlatformRequest::OpenLayoutDialog),
        ("home.open_waveforms", PlatformRequest::OpenWaveformsDialog),
    ] {
        let at = app
            .last_layout
            .control_rects
            .get(control)
            .copied()
            .ok_or(format!("missing {control}"))?;
        click_at(&mut app, &ctx, 1280.0, 800.0, at.center());
        assert_eq!(app.drain_platform_requests(), vec![expected]);
    }
    Ok(())
}

/// On Windows with a PDK found, the buttons lay over the summary in a window 1050 points wide.
#[test]
fn the_buttons_of_the_libraries_page_never_cover_its_heading() -> Result<(), String> {
    let mut beside = 0;
    let mut below = 0;
    for width in (400..1400).step_by(20) {
        let ctx = egui::Context::default();
        let mut app = LunarSchemUi::new();
        app.view = AppView::Home;
        app.home_section = HomeSection::Libraries;
        for _ in 0..3 {
            run_frame(&mut app, &ctx, default_input(width as f32, 800.0));
        }
        let rect = |name: &str| {
            let rect = app.last_layout.control_rects.get(name).copied();
            rect.ok_or(format!("no {name} at {width}"))
        };
        let summary = rect("home.libraries.summary")?;
        let actions = rect("home.libraries.actions")?;
        if actions.left() >= summary.right() {
            beside += 1;
        } else if actions.top() >= summary.bottom() {
            below += 1;
        } else {
            return Err(format!("at {width}: {actions:?} covers {summary:?}"));
        }
    }
    assert!(beside > 0 && below > 0, "{beside} beside, {below} below");
    Ok(())
}

/// Found on macOS with 0.0.1: a screen reader read the entries of the side menus as nameless.
#[test]
fn the_side_menus_have_names_for_screen_readers() {
    for folded in [false, true] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = LunarSchemUi::new_on_home();
        app.home_section = HomeSection::Preferences;
        app.home_menu_collapsed = folded;
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        let output = run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
        let update = output.platform_output.accesskit_update;
        let nodes = update.map(|u| u.nodes).unwrap_or_default();
        let names: Vec<&str> = nodes.iter().filter_map(|(_, node)| node.label()).collect();
        for name in [
            "Back to Schematic",
            "Recents",
            "Libraries",
            "Simulation",
            "Updates",
        ] {
            assert!(
                names.contains(&name),
                "{name} (folded: {folded}): {names:?}"
            );
        }
    }
}
