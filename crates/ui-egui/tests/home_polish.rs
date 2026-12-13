// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the Home dashboard: Recents cards
//! open on click, and the Preferences two-pane page.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use ferroschem_ui_egui::{FerroSchemUi, HomeSection, PlatformRequest, UiThemeId};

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

fn click_at(ui_state: &mut FerroSchemUi, ctx: &egui::Context, width: f32, height: f32, pos: Pos2) {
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
    let mut app = FerroSchemUi::new_on_home();
    app.record_recent("rc_lowpass.sch", "rc_lowpass.sch");
    app.record_recent("divider.fsch", "divider.fsch");
    app.home_section = HomeSection::Recents;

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
            id: "divider.fsch".to_owned(),
        }]
    );
    Ok(())
}

#[test]
fn a_pinned_recent_comes_first_and_remove_takes_only_that_entry() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();
    for name in ["a.fsch", "b.fsch", "c.fsch"] {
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
    assert_eq!(order[..3], ["a.fsch", "c.fsch", "b.fsch"]);

    // A pin survives opening the file again; a newer file goes under it.
    app.record_recent("/d/a.fsch", "a.fsch");
    app.record_recent("/d/e.fsch", "e.fsch");
    app.remove_recent("/d/b.fsch");
    let order: Vec<String> = app
        .recents_in_display_order()
        .into_iter()
        .map(|(_, e)| e.name)
        .collect();
    assert_eq!(order[..3], ["a.fsch", "e.fsch", "c.fsch"]);
    assert!(!order.iter().any(|n| n == "b.fsch"));
    Ok(())
}

#[test]
fn preferences_two_pane_switches_categories_and_restores_defaults() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();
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
        .get("prefs.cat.Simulation & AI")
        .copied()
        .ok_or("missing prefs.cat.Simulation & AI")?;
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
