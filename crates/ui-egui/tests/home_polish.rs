// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the polished Home dashboard, 6-item
//! navigation rail, multi-column flex `PreviewCard` grids (`Examples` & `Recents`),
//! bottom `Environment & Tools` + detailed `PDKs & Symbol Libraries` row, and
//! `PointingHand` hover cursor feedback.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{CursorIcon, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use ferroschem_core::{Schematic, Symbol};
use ferroschem_engine::{CatalogEntry, LibraryInfo, LibraryKind, LibraryProvider, PdkEnvironment};
use ferroschem_ui_egui::{
    AppView, FerroSchemUi, HomeSection, HostEnvironmentStatus, PersistenceStatus, PlatformRequest,
    ToolProbeStatus, UiThemeId,
};

#[derive(Debug)]
struct MockPdkProvider {
    libs: Vec<LibraryInfo>,
    pdk_env: PdkEnvironment,
}

impl LibraryProvider for MockPdkProvider {
    fn libraries(&self) -> &[LibraryInfo] {
        &self.libs
    }

    fn entries(&self) -> &[CatalogEntry] {
        &[]
    }

    fn load_symbol(&self, _symbol_ref: &str) -> Result<Option<(String, Symbol)>, String> {
        Ok(None)
    }

    fn load_schematic(&self, _schematic_ref: &str) -> Result<Option<(String, Schematic)>, String> {
        Ok(None)
    }

    fn pdk_environment(&self) -> PdkEnvironment {
        self.pdk_env.clone()
    }
}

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
fn home_six_item_rail_multi_col_flex_grid_and_bottom_env_with_pdk_row() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();
    let mut env = HostEnvironmentStatus::desktop_initial();
    env.ngspice = ToolProbeStatus::Ready {
        detail: "ngspice 43".to_owned(),
    };
    env.last_checked_label = Some("At startup".to_owned());
    app.set_environment_status(env);

    let mut vars = BTreeMap::new();
    vars.insert("PDK_ROOT".to_owned(), "/opt/pdk".to_owned());
    app.set_library_provider(Some(Arc::new(MockPdkProvider {
        libs: vec![LibraryInfo {
            name: "sky130A".to_owned(),
            kind: LibraryKind::Pdk,
            root_path: Some("/opt/pdk/sky130A/libs.tech/xschem".to_owned()),
            symbol_count: 512,
            model_dirs: vec!["/opt/pdk/sky130A/libs.tech/ngspice".to_owned()],
        }],
        pdk_env: PdkEnvironment {
            vars,
            model_dirs: vec!["/opt/pdk/sky130A/libs.tech/ngspice".to_owned()],
        },
    })));

    run_frame(&mut app, &ctx, default_input(1440.0, 1200.0));
    run_frame(&mut app, &ctx, default_input(1440.0, 1200.0));

    // All 6 rail items must be registered.
    for key in [
        "home.nav.Start",
        "home.nav.Recents",
        "home.nav.Examples",
        "home.nav.Preferences",
        "home.nav.Keyboard shortcuts",
        "home.nav.About FerroSchem",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(key),
            "missing Home nav item `{key}`"
        );
    }

    // Full-width multi-column flex grid on Start: second sample sits to the right of first.
    let sample_1 = app
        .last_layout
        .control_rects
        .get("home.sample.rc_lowpass")
        .copied()
        .ok_or("missing home.sample.rc_lowpass")?;
    let sample_2 = app
        .last_layout
        .control_rects
        .get("home.sample.divider_fsch")
        .copied()
        .ok_or("missing home.sample.divider_fsch")?;
    assert!(
        sample_2.left() > sample_1.right(),
        "expected multi-column flex grid (`{sample_2:?}` right of `{sample_1:?}`)"
    );

    // Environment & Tools + PDKs & Symbol Libraries sit below Featured Examples.
    let sim_status_rect = app
        .last_layout
        .control_rects
        .get("home.status.sim")
        .copied()
        .ok_or("missing home.status.sim")?;
    let pdk_rect = app
        .last_layout
        .control_rects
        .get("home.status.pdks")
        .copied()
        .ok_or("missing home.status.pdks")?;
    assert!(
        sim_status_rect.top() > sample_1.bottom(),
        "expected Environment & Tools (`{sim_status_rect:?}`) below Featured Examples (`{sample_1:?}`)"
    );
    assert!(
        pdk_rect.top() > sim_status_rect.bottom(),
        "expected detailed PDKs row (`{pdk_rect:?}`) below Environment & Tools (`{sim_status_rect:?}`)"
    );

    // Hovering a clickable preview card sets CursorIcon::PointingHand.
    let mut hover_in = default_input(1440.0, 1200.0);
    hover_in.events.push(Event::PointerMoved(sample_1.center()));
    let hover_out = run_frame(&mut app, &ctx, hover_in);
    assert_eq!(
        hover_out.platform_output.cursor_icon,
        CursorIcon::PointingHand
    );

    // Clicking Refresh emits PlatformRequest::RefreshEnvironmentStatus.
    let refresh_rect = app
        .last_layout
        .control_rects
        .get("home.status.refresh")
        .copied()
        .ok_or("missing home.status.refresh")?;
    click_at(&mut app, &ctx, 1440.0, 1200.0, refresh_rect.center());
    assert!(app.env_status.probing);
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::RefreshEnvironmentStatus]
    );

    // Click through Recents, Examples, Preferences, Shortcuts, About via rail.
    for (nav_id, expected) in [
        ("home.nav.Recents", HomeSection::Recents),
        ("home.nav.Examples", HomeSection::Examples),
        ("home.nav.Preferences", HomeSection::Preferences),
        ("home.nav.Keyboard shortcuts", HomeSection::Shortcuts),
        ("home.nav.About FerroSchem", HomeSection::About),
    ] {
        let rect = app
            .last_layout
            .control_rects
            .get(nav_id)
            .copied()
            .ok_or_else(|| format!("missing `{nav_id}` rect"))?;
        click_at(&mut app, &ctx, 1440.0, 1200.0, rect.center());
        assert_eq!(app.home_section, expected);
    }

    Ok(())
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
fn narrow_640x740_home_switches_to_top_bar_and_fits_status_cards() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();
    app.enable_web_sim();
    app.persistence_status = Some(PersistenceStatus::SavedLocal { offline: false });

    run_frame(&mut app, &ctx, default_input(640.0, 740.0));
    run_frame(&mut app, &ctx, default_input(640.0, 740.0));

    assert!(
        app.last_layout
            .registered_controls
            .contains("home.persistence_status")
    );
    for id in [
        "home.back",
        "home.nav.Start",
        "home.nav.Examples",
        "home.status.sim",
        "home.status.storage",
        "home.status.pdks",
    ] {
        let rect = app
            .last_layout
            .control_rects
            .get(id)
            .copied()
            .ok_or_else(|| format!("missing narrow control `{id}`"))?;
        assert!(
            rect.right() <= 640.0,
            "`{id}` overflows 640px narrow viewport (right = {})",
            rect.right()
        );
    }
    Ok(())
}

#[test]
fn examples_page_renders_all_six_samples_and_workspace_theme_pill_is_unified() -> Result<(), String>
{
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();
    app.home_section = HomeSection::Examples;
    app.set_theme(UiThemeId::FerroLight);

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    for id in [
        "home.sample.rc_lowpass",
        "home.sample.divider_fsch",
        "home.sample.rlc_bandpass",
        "home.sample.opamp_inverting",
        "home.sample.nmos_common_source",
        "home.sample.res_sym",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(id),
            "Examples page missing `{id}`"
        );
    }

    // Switch to Workspace and confirm unified Palette + Theme label button (`top.theme`).
    app.view = AppView::Workspace;
    app.persistence_status = Some(PersistenceStatus::SavedLocal { offline: false });
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let theme_rect = app
        .last_layout
        .control_rects
        .get("top.theme")
        .copied()
        .ok_or("missing top.theme")?;
    assert!(
        theme_rect.width() > 48.0,
        "expected unified icon+label theme button at 1280px, got width {}",
        theme_rect.width()
    );
    Ok(())
}

#[test]
fn pdk_env_vars_render_line_by_line_without_single_line_squish() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = FerroSchemUi::new_on_home();
    app.home_section = HomeSection::Start;
    let mut vars = std::collections::BTreeMap::new();
    for (k, v) in [
        (
            "GF180MCU_MODELS",
            "/Users/me/pdks/gf180mcuD/libs.tech/ngspice",
        ),
        (
            "IHP_MODELS",
            "/Users/me/pdks/ihp-sg13g2/libs.tech/ngspice/models",
        ),
        ("PDK_ROOT", "/Users/me/pdks"),
        (
            "SKYWATER_MODELS",
            "/Users/me/pdks/sky130A/libs.tech/ngspice",
        ),
    ] {
        vars.insert(k.to_owned(), v.to_owned());
    }
    app.sync_pdk_vars(&vars, true);

    run_frame(&mut app, &ctx, default_input(1100.0, 1400.0));
    run_frame(&mut app, &ctx, default_input(1100.0, 1400.0));

    let mut prev_bottom = 0.0_f32;
    for idx in 0..4 {
        let key = format!("home.status.pdk_env.{idx}");
        let rect = app
            .last_layout
            .control_rects
            .get(&key)
            .copied()
            .ok_or_else(|| format!("missing `{key}` rect"))?;
        assert!(
            rect.top() >= prev_bottom,
            "expected `{key}` ({rect:?}) on its own line below y={prev_bottom}"
        );
        assert!(
            rect.height() <= 45.0,
            "expected `{key}` ({rect:?}) not to squish into a tall narrow strip"
        );
        assert!(
            rect.right() <= 1100.0,
            "`{key}` overflowed 1100px window (right={})",
            rect.right()
        );
        prev_bottom = rect.bottom();
    }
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
            .contains("prefs.font.ui.inter"),
        "expected Typography detail controls after clicking category"
    );

    // Clicking Restore Defaults resets theme back to FerroDark.
    let restore = app
        .last_layout
        .control_rects
        .get("prefs.restore_defaults")
        .copied()
        .ok_or("missing prefs.restore_defaults")?;
    click_at(&mut app, &ctx, 1280.0, 800.0, restore.center());
    assert_eq!(app.theme_id, UiThemeId::FerroDark);
    Ok(())
}
