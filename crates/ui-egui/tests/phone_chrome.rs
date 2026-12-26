// SPDX-License-Identifier: GPL-3.0-or-later
//! The phone's own controls (plan/mobile-browser-layout.md, phases 3 to 5): the
//! bottom tool dock in place of the toolbar card, the Tools sheet, the
//! selection bar, side panels, ERC and Find as sheets, one at a time, the
//! floating windows and Preferences as pages, and Home with tabs; and, held
//! sideways (phase 7), the rail, the selection column and side sheets.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_ui_egui::{ActiveTool, InputMode, LunarSchemUi, PanelId, builtin_samples};

const W: f32 = 390.0;
const H: f32 = 844.0;

struct Screen {
    ctx: egui::Context,
    app: LunarSchemUi,
    size: (f32, f32),
}

impl Screen {
    fn new(width: f32, height: f32) -> Result<Self, &'static str> {
        let mut screen = Self {
            ctx: egui::Context::default(),
            app: LunarSchemUi::new(),
            size: (width, height),
        };
        let rc = builtin_samples()
            .iter()
            .find(|s| s.id == "rc_lowpass")
            .ok_or("missing rc_lowpass sample")?;
        screen.app.load_sample(rc);
        screen.frames(3);
        Ok(screen)
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(
                Pos2::ZERO,
                Pos2::new(self.size.0, self.size.1),
            )),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| app.ui(ctx));
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame(Vec::new());
        }
    }

    fn rect(&self, name: &str) -> Option<Rect> {
        self.app.last_layout.control_rects.get(name).copied()
    }

    fn has(&self, name: &str) -> bool {
        self.rect(name).is_some()
    }

    /// Press and release on the control `name`, then let the screen settle.
    fn tap(&mut self, name: &str) -> Result<(), String> {
        let pos = self
            .rect(name)
            .ok_or_else(|| format!("missing {name}"))?
            .center();
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.frames(2);
        Ok(())
    }
}

#[test]
fn a_phone_gets_the_tool_dock_and_no_toolbar_card() -> Result<(), String> {
    let phone = Screen::new(W, H)?;
    for name in [
        "phone.dock.tool.select",
        "phone.dock.tool.wire",
        "phone.dock.part",
        "phone.dock.undo",
        "phone.dock.files",
        "phone.dock.tools",
        "nav.fit",
    ] {
        assert!(phone.has(name), "{name} missing on a phone");
    }
    assert!(phone.app.last_layout.ribbon_rect.is_none());
    assert!(!phone.has("nav.zoom_in"), "the zoom pill stays off a phone");
    // The dock sits below the canvas, not over it.
    let canvas = phone.app.last_layout.canvas_rect.ok_or("no canvas")?;
    let dock = phone.rect("phone.dock.tools").ok_or("no dock")?;
    assert!(dock.top() >= canvas.bottom() - 0.5);

    let laptop = Screen::new(1280.0, 800.0)?;
    assert!(laptop.app.last_layout.ribbon_rect.is_some());
    assert!(!laptop.has("phone.dock.tools"));
    Ok(())
}

#[test]
fn the_dock_switches_tools_and_the_bar_cancels_a_wire() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.tap("phone.dock.tool.wire")?;
    assert_eq!(phone.app.active_tool, ActiveTool::Wire);
    assert!(phone.has("phone.bar.done"));
    phone.tap("phone.bar.cancel")?;
    assert_eq!(phone.app.active_tool, ActiveTool::Select);
    assert!(!phone.has("phone.bar"), "nothing is selected, so no bar");
    Ok(())
}

#[test]
fn the_selection_bar_acts_on_the_selection() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.execute_palette_command("sel.all");
    phone.frames(2);
    let before = phone.app.session.selection.len();
    assert!(before > 0);
    for name in [
        "phone.bar.edit.rotate",
        "phone.bar.edit.mirror",
        "phone.bar.edit.move",
        "phone.bar.edit.copy",
        "phone.bar.edit.delete",
        "phone.bar.properties",
    ] {
        assert!(phone.has(name), "{name} missing from the selection bar");
    }
    // The Fit button moves up out of the bar's way.
    let bar = phone.rect("phone.bar").ok_or("no bar")?;
    let fit = phone.rect("nav.fit").ok_or("no fit")?;
    assert!(!bar.intersects(fit));

    phone.tap("phone.bar.properties")?;
    assert!(phone.has("phone.sheet.inspector"));
    assert!(
        !phone.has("phone.bar"),
        "the bar waits while a sheet is open"
    );
    phone.tap("phone.sheet.inspector.close")?;
    assert!(!phone.has("phone.sheet.inspector"));
    assert!(phone.has("phone.bar"));

    phone.tap("phone.bar.edit.delete")?;
    assert!(phone.app.session.selection.is_empty());
    assert!(!phone.has("phone.bar"));
    Ok(())
}

#[test]
fn the_tools_sheet_opens_browser_as_a_sheet_one_at_a_time() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.tap("phone.dock.tools")?;
    assert!(phone.app.phone_tools_open);
    for name in [
        "phone.tools.search",
        "phone.tools.view.fit",
        "phone.tools.panel.browser",
    ] {
        assert!(phone.has(name), "{name} missing from the Tools sheet");
    }
    phone.app.phone_tools_query = "browser".to_owned();
    phone.frames(2);
    phone.tap("phone.tools.panel.browser")?;
    assert!(
        !phone.app.phone_tools_open,
        "picking a command closes Tools"
    );
    assert!(phone.has("phone.sheet.browser"));
    // No side card or edge tab on a phone.
    assert!(phone.app.last_layout.browser_rect.is_none());

    // Files are one tap away, and with no workspace open that tap offers to open one.
    phone.tap("phone.sheet.browser.close")?;
    phone.tap("phone.dock.files")?;
    assert!(phone.has("phone.sheet.workspace"));
    assert!(phone.has("workspace_explorer.open"));

    phone.app.open_panel(PanelId::Browser);
    phone.frames(2);
    assert!(!phone.has("phone.sheet.workspace"));
    // Opening the Inspector puts the Browser away.
    phone.app.open_panel(PanelId::Inspector);
    phone.frames(2);
    assert!(phone.has("phone.sheet.inspector"));
    assert!(!phone.has("phone.sheet.browser"));
    assert!(phone.app.panels.browser.collapsed);
    Ok(())
}

#[test]
fn dragging_a_sheet_down_by_its_grip_closes_it() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.open_panel(PanelId::Browser);
    phone.frames(2);
    let grip = phone.rect("phone.sheet.browser.grip").ok_or("no grip")?;
    let start = grip.center();
    let end = Pos2::new(start.x, H - 4.0);
    phone.frame(vec![Event::PointerMoved(start)]);
    phone.frame(vec![
        Event::PointerMoved(start),
        Event::PointerButton {
            pos: start,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ]);
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        phone.frame(vec![Event::PointerMoved(start.lerp(end, t))]);
    }
    phone.frame(vec![Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    phone.frames(2);
    assert!(!phone.has("phone.sheet.browser"));
    assert!(phone.app.panels.browser.collapsed);
    Ok(())
}

#[test]
fn sheets_stay_above_the_phone_keyboard() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.execute_palette_command("sel.all");
    phone.frames(2);
    phone.tap("phone.bar.properties")?;
    let sheet = phone.rect("phone.sheet.inspector").ok_or("no sheet")?;
    assert!(
        sheet.bottom() > H - 2.0,
        "the sheet does not reach the bottom"
    );

    // The web app reports a keyboard over the bottom 320 pt.
    phone.app.keyboard_inset = 320.0;
    phone.frames(2);
    let sheet = phone.rect("phone.sheet.inspector").ok_or("no sheet")?;
    assert!(
        sheet.bottom() <= H - 320.0 + 1.0,
        "the sheet sits under the keyboard: {sheet:?}"
    );
    Ok(())
}

#[test]
fn floating_windows_open_as_pages_with_a_tab_strip() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    assert!(!phone.has("phone.pages"), "no strip without a page");
    phone.app.open_panel(PanelId::ScriptConsole);
    phone.frames(3);
    assert_eq!(
        phone.app.panels.active_tab(true),
        Some(PanelId::ScriptConsole)
    );
    for name in [
        "phone.pages.canvas",
        "phone.pages.script_console",
        "phone.pages.script_console.close",
        "script_console.page.back",
    ] {
        assert!(phone.has(name), "{name} missing");
    }
    assert!(
        !phone.has("phone.dock.tools"),
        "the page covers the canvas and its dock"
    );
    // The page fills the width below the strip.
    let page = phone.app.last_layout.script_console_rect.ok_or("no page")?;
    let strip = phone.rect("phone.pages").ok_or("no strip")?;
    assert!(page.width() >= W - 1.0 && page.top() >= strip.bottom() - 0.5);

    // A second page joins the strip; Back shows the canvas and keeps both.
    phone.app.open_panel(PanelId::SimSetup);
    phone.frames(3);
    assert_eq!(phone.app.panels.active_tab(true), Some(PanelId::SimSetup));
    assert!(phone.has("phone.pages.script_console"));
    phone.tap("sim.drawer.page.back")?;
    assert_eq!(phone.app.panels.active_tab(true), None);
    assert!(phone.has("phone.dock.tools"));
    assert!(phone.has("phone.pages.sim.drawer"));

    // The strip goes back to a page, and closes one.
    phone.tap("phone.pages.script_console")?;
    assert_eq!(
        phone.app.panels.active_tab(true),
        Some(PanelId::ScriptConsole)
    );
    phone.tap("phone.pages.sim.drawer.close")?;
    assert!(!phone.app.panels.get(PanelId::SimSetup).open);
    assert!(!phone.has("phone.pages.sim.drawer"));
    phone.tap("phone.pages.script_console.close")?;
    assert!(
        !phone.has("phone.pages"),
        "the strip goes with the last page"
    );

    // A larger window keeps where the user put the console.
    let placement = phone.app.panels.get(PanelId::ScriptConsole).placement;
    assert_ne!(placement, lunarschem_ui_egui::PanelPlacement::FullTab);
    Ok(())
}

#[test]
fn page_tabs_and_their_close_marks_share_one_row() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.open_panel(PanelId::Waveforms);
    phone.app.open_panel(PanelId::ScriptConsole);
    phone.frames(3);
    let strip = phone.rect("phone.pages").ok_or("no strip")?;
    let canvas = phone.rect("phone.pages.canvas").ok_or("no canvas tab")?;
    // Both pages fit, so nothing scrolls the canvas tab out of view.
    assert!(
        canvas.left() >= strip.left() - 0.5,
        "canvas tab {canvas:?} cut by {strip:?}"
    );
    for prefix in ["script_console", "waveform"] {
        let tab = phone
            .rect(&format!("phone.pages.{prefix}"))
            .ok_or("no tab")?;
        let close = phone
            .rect(&format!("phone.pages.{prefix}.close"))
            .ok_or("no close")?;
        assert!(
            tab.contains_rect(close),
            "{prefix}: {close:?} outside {tab:?}"
        );
        assert!(
            (tab.center().y - canvas.center().y).abs() < 0.5,
            "{prefix} sits off the row"
        );
        assert!(tab.bottom() <= strip.bottom() + 0.5 && tab.top() >= strip.top() - 0.5);
        assert!(close.height() >= 36.0, "{prefix} close is {close:?}");
    }
    Ok(())
}

#[test]
fn erc_opens_as_a_sheet_and_preferences_as_a_page() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.open_panel(PanelId::Erc);
    phone.frames(3);
    assert!(phone.has("phone.sheet.erc"), "ERC is a sheet on a phone");
    assert!(
        phone.has("erc.rerun"),
        "the sheet keeps the header's Re-run"
    );
    assert_eq!(
        phone.app.panels.active_tab(true),
        None,
        "the canvas stays in view"
    );
    phone.tap("phone.sheet.erc.close")?;
    assert!(!phone.app.panels.get(PanelId::Erc).open);

    phone.app.preferences_open = true;
    phone.frames(3);
    let page = phone.rect("prefs.panel").ok_or("no Preferences page")?;
    assert!(page.width() >= W - 1.0, "Preferences take the width");
    phone.tap("prefs.page.back")?;
    assert!(!phone.app.preferences_open);
    Ok(())
}

#[test]
fn home_on_a_phone_has_tabs_instead_of_the_menu() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.view = lunarschem_ui_egui::AppView::Home;
    phone.frames(3);
    for name in [
        "home.tab.Start",
        "home.tab.Recents",
        "home.tab.Examples",
        "home.tab.More",
    ] {
        assert!(phone.has(name), "{name} missing");
    }
    assert!(!phone.has("home.nav.Start"), "no side menu on a phone");
    phone.tap("home.tab.Examples")?;
    assert_eq!(
        phone.app.home_section,
        lunarschem_ui_egui::HomeSection::Examples
    );
    // With a document open, the Home button turns into the way back to it.
    assert!(!phone.has("top.home"), "Home shows Back on a phone's Home");
    phone.tap("top.back")?;
    assert_eq!(phone.app.view, lunarschem_ui_egui::AppView::Workspace);
    assert!(phone.has("top.home"));
    phone.app.view = lunarschem_ui_egui::AppView::Home;
    phone.frames(2);

    phone.tap("home.tab.More")?;
    phone.tap("home.more.Libraries")?;
    assert_eq!(
        phone.app.home_section,
        lunarschem_ui_egui::HomeSection::Libraries
    );
    Ok(())
}

/// A phone held sideways (plan section 3, phase 7).
const SW: f32 = 844.0;
const SH: f32 = 390.0;

#[test]
fn a_sideways_phone_gets_a_rail_on_the_right_and_a_shorter_top_bar() -> Result<(), String> {
    let mut phone = Screen::new(SW, SH)?;
    // Fingers make every bar taller, except a sideways phone's top bar.
    phone.app.input_mode = InputMode::Touch;
    phone.frames(2);
    let rail = phone.rect("phone.rail").ok_or("no rail")?;
    let canvas = phone.app.last_layout.canvas_rect.ok_or("no canvas")?;
    assert!(
        canvas.right() <= rail.left() + 0.5,
        "the rail sits beside the canvas, not over it"
    );
    assert!(rail.right() >= SW - 0.5, "the rail is on the right edge");
    // The dock's slots, one under another; Undo is in the top bar.
    assert!(!phone.has("phone.dock.undo"));
    assert!(
        phone
            .app
            .last_layout
            .registered_controls
            .contains("top.undo")
    );
    let slots = [
        "phone.dock.tool.select",
        "phone.dock.tool.wire",
        "phone.dock.part",
        "phone.dock.files",
        "phone.dock.tools",
    ];
    for pair in slots.windows(2) {
        let upper = phone.rect(pair[0]).ok_or("missing slot")?;
        let lower = phone.rect(pair[1]).ok_or("missing slot")?;
        assert!(upper.bottom() <= lower.top() + 0.5, "{pair:?} not stacked");
        assert!(rail.contains_rect(lower), "{} outside the rail", pair[1]);
    }

    let mut upright = Screen::new(W, H)?;
    upright.app.input_mode = InputMode::Touch;
    upright.frames(2);
    assert!(
        !upright.has("phone.rail"),
        "an upright phone keeps the dock"
    );
    let tall = upright.app.last_layout.top_bar_rect.ok_or("no top bar")?;
    let short = phone.app.last_layout.top_bar_rect.ok_or("no top bar")?;
    assert!(
        short.height() < tall.height(),
        "the top bar gives up height sideways"
    );
    Ok(())
}

#[test]
fn the_selection_bar_runs_down_beside_the_rail() -> Result<(), String> {
    let mut phone = Screen::new(SW, SH)?;
    phone.app.execute_palette_command("sel.all");
    phone.frames(2);
    let bar = phone.rect("phone.bar").ok_or("no bar")?;
    let rail = phone.rect("phone.rail").ok_or("no rail")?;
    assert!(bar.height() > bar.width(), "the bar is a column: {bar:?}");
    assert!(
        bar.right() <= rail.left() + 0.5,
        "the bar overlaps the rail"
    );
    let rotate = phone.rect("phone.bar.edit.rotate").ok_or("no rotate")?;
    let mirror = phone.rect("phone.bar.edit.mirror").ok_or("no mirror")?;
    assert!(rotate.bottom() <= mirror.top() + 0.5);
    let fit = phone.rect("nav.fit").ok_or("no fit")?;
    assert!(!bar.intersects(fit), "Fit stays clear of the bar");

    phone.tap("phone.bar.edit.delete")?;
    assert!(phone.app.session.selection.is_empty());
    Ok(())
}

#[test]
fn sheets_open_from_the_right_on_a_sideways_phone() -> Result<(), String> {
    let mut phone = Screen::new(SW, SH)?;
    phone.app.open_panel(PanelId::Browser);
    phone.frames(2);
    let sheet = phone.rect("phone.sheet.browser").ok_or("no sheet")?;
    let canvas = phone.app.last_layout.canvas_rect.ok_or("no canvas")?;
    assert!(sheet.width() <= 360.5, "too wide: {sheet:?}");
    assert!(
        sheet.right() >= SW - 0.5,
        "the sheet reaches the right edge"
    );
    assert!(
        sheet.top() <= canvas.top() + 0.5 && sheet.bottom() >= SH - 0.5,
        "a side sheet is as tall as the space below the top bar: {sheet:?}"
    );

    // Dragged right by its grip, it closes.
    let grip = phone.rect("phone.sheet.browser.grip").ok_or("no grip")?;
    let start = grip.center();
    let end = Pos2::new(SW - 4.0, start.y);
    phone.frame(vec![Event::PointerMoved(start)]);
    phone.frame(vec![
        Event::PointerMoved(start),
        Event::PointerButton {
            pos: start,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ]);
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        phone.frame(vec![Event::PointerMoved(start.lerp(end, t))]);
    }
    phone.frame(vec![Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    phone.frames(2);
    assert!(!phone.has("phone.sheet.browser"));

    // The Tools sheet opens from the right too.
    phone.tap("phone.dock.tools")?;
    let tools = phone.rect("phone.tools").ok_or("no Tools sheet")?;
    assert!(tools.width() <= 360.5 && tools.right() >= SW - 0.5);
    Ok(())
}

#[test]
fn workspace_opens_as_a_phone_sheet_and_tapping_a_file_closes_it() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.workspace_opened_with_dirs(
        "/tmp/demo-ws",
        vec!["designs/nand.lsch".to_owned(), "tb/tb.sch".to_owned()],
        vec!["designs".to_owned(), "tb".to_owned()],
    );
    phone.app.open_panel(PanelId::Workspace);
    phone.frames(3);
    assert!(phone.has("phone.sheet.workspace"));

    // Sideways (landscape) opens the Workspace sheet from the right edge too.
    phone.size = (SW, SH);
    phone.frames(2);
    let side = phone
        .rect("phone.sheet.workspace")
        .ok_or("no landscape workspace sheet")?;
    assert!(side.right() >= SW - 0.5 && side.width() <= 360.5);

    // Switching back to portrait and opening Inspector puts Workspace away.
    phone.size = (W, H);
    phone.app.open_panel(PanelId::Inspector);
    phone.frames(2);
    assert!(phone.has("phone.sheet.inspector"));
    assert!(!phone.has("phone.sheet.workspace"));

    // Opening Workspace again and tapping a file emits OpenWorkspaceFile and closes the sheet.
    phone.app.open_panel(PanelId::Workspace);
    phone.frames(3);
    let _ = phone.app.drain_platform_requests();
    phone.tap("workspace.file.designs/nand.lsch")?;
    assert!(!phone.has("phone.sheet.workspace"));
    let reqs = phone.app.drain_platform_requests();
    assert!(reqs.iter().any(|r| matches!(
        r,
        lunarschem_ui_egui::PlatformRequest::OpenRecent { id }
            if id == "/tmp/demo-ws/designs/nand.lsch"
    )));
    Ok(())
}

#[test]
fn quick_open_renders_as_a_phone_sheet_above_the_keyboard() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.app.workspace_opened_with_dirs(
        "/tmp/demo-ws",
        vec!["designs/inv.lsch".to_owned()],
        vec!["designs".to_owned()],
    );
    phone.app.attach_workspace_folder(
        "/tmp/ip-lib".to_owned(),
        vec!["cells/buf.lsym".to_owned()],
        vec!["cells".to_owned()],
    );
    phone.frames(2);

    // Reach Quick Open from the phone top-bar More menu without keyboard shortcuts.
    phone.tap("top.more")?;
    phone.tap("top.more.quick_open")?;
    phone.app.keyboard_inset = 280.0;
    phone.frames(3);

    let sheet = phone
        .rect("phone.sheet.quick_open")
        .ok_or("missing phone Quick Open sheet")?;
    assert!(
        sheet.bottom() <= H - 280.0 + 0.5,
        "Quick Open sheet overlaps keyboard: {sheet:?}"
    );

    let _ = phone.app.drain_platform_requests();
    phone.tap("quick_open.item.cells/buf.lsym")?;
    assert!(!phone.app.workspace_ui.quick_open.open);
    let reqs = phone.app.drain_platform_requests();
    assert!(reqs.iter().any(|r| matches!(
        r,
        lunarschem_ui_egui::PlatformRequest::OpenRecent { id }
            if id == "/tmp/ip-lib/cells/buf.lsym"
    )));
    Ok(())
}

#[test]
fn phone_quick_parts_and_shortcuts_sheet_fit_and_work() -> Result<(), String> {
    let mut phone = Screen::new(W, H)?;
    phone.frames(2);

    // Part picker shows Quick Parts strip and 1-tap arms placement.
    phone.tap("phone.dock.part")?;
    assert!(phone.has("picker.quick.vsource"));
    assert!(phone.has("picker.quick.nmos"));
    phone.tap("picker.quick.vsource")?;
    assert_eq!(phone.app.active_tool, ActiveTool::Place);
    assert_eq!(phone.app.place_tool.symbol, "devices/vsource.sym");
    assert!(!phone.app.component_picker.open);

    // More -> Keyboard Shortcuts opens the phone shortcuts sheet clear of keyboard_inset.
    phone.tap("top.more")?;
    phone.tap("top.more.shortcuts")?;
    phone.app.keyboard_inset = 260.0;
    phone.frames(3);
    let sheet = phone
        .rect("shortcuts.overlay")
        .ok_or("missing phone shortcuts sheet")?;
    assert!(
        sheet.bottom() <= H - 260.0 + 0.5,
        "shortcuts sheet overlaps keyboard: {sheet:?}"
    );
    phone.tap("shortcuts.close")?;
    assert!(!phone.app.shortcuts_overlay_open);
    Ok(())
}

#[test]
fn phone_hides_bottom_history_bar_and_opens_history_sheet_in_portrait_and_landscape()
-> Result<(), String> {
    let mut portrait = Screen::new(W, H)?;
    assert!(
        portrait.app.last_layout.history_bar_rect.is_none(),
        "phone portrait should hide bottom history bar"
    );

    portrait
        .app
        .session
        .execute("sel.set", &serde_json::json!({ "instances": [0] }))
        .map_err(|e| e.to_string())?;
    portrait.app.rotate_selected_instances(1)?;
    portrait.frames(2);

    portrait.tap("top.more")?;
    portrait.tap("top.more.history")?;
    assert!(portrait.has("phone.sheet.history"));
    assert!(portrait.has("history.panel.search"));

    portrait.tap("history.panel.prev")?;
    assert_eq!(portrait.app.session.history().cursor(), 0);
    assert!(portrait.has("history.panel.jump_latest"));

    portrait.tap("history.panel.jump_latest")?;
    assert_eq!(portrait.app.session.history().cursor(), 1);

    let mut landscape = Screen::new(844.0, 420.0)?;
    assert!(
        landscape.app.last_layout.history_bar_rect.is_none(),
        "phone landscape should hide bottom history bar"
    );
    landscape.tap("top.more")?;
    landscape.tap("top.more.history")?;
    let sheet = landscape
        .rect("phone.sheet.history")
        .ok_or("missing landscape history sheet")?;
    assert!(sheet.left() >= 0.0 && sheet.right() <= 844.5);
    Ok(())
}
