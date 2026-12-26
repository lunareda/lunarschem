// SPDX-License-Identifier: GPL-3.0-or-later
//! The blocking dialog, the palette and picker overlays, and the toast stack.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use lunarschem_core::Point;
use lunarschem_ui_egui::{ActiveTool, LunarSchemUi, PlatformRequest, Severity, WireElbowMode};

const NONE: Modifiers = Modifiers::NONE;

/// Clear of the palette, the picker and the side cards.
const ON_CANVAS: Pos2 = Pos2::new(330.0, 690.0);

/// Draw a wire under [`ON_CANVAS`] and check that a click there selects it.
fn wire_on_canvas(h: &mut Harness) -> Result<(), String> {
    let at = h
        .app
        .camera
        .screen_to_world(Point::new(f64::from(ON_CANVAS.x), f64::from(ON_CANVAS.y)));
    let (x, y) = ((at.x / 10.0).round() * 10.0, (at.y / 10.0).round() * 10.0);
    h.app.commit_wire(
        Point::new(x - 40.0, y),
        Point::new(x + 40.0, y),
        WireElbowMode::HorizontalFirst,
    );
    h.app.clear_selection();
    h.idle(3);
    click(h, ON_CANVAS);
    if h.app.session.selection.is_empty() {
        return Err("the test wire cannot be clicked".to_owned());
    }
    h.app.clear_selection();
    h.idle(3);
    Ok(())
}

fn click(h: &mut Harness, pos: Pos2) {
    h.button(pos, true);
    h.button(pos, false);
    h.idle(20);
}

/// A second tab with an unsaved wire, and the question about closing it open.
fn ask_to_close() -> Result<Harness, String> {
    let mut h = Harness::new();
    h.app.open_new_tab();
    h.idle(3);
    wire_on_canvas(&mut h)?;
    assert!(!h.app.request_close_tab(1));
    h.idle(5);
    h.control("modal.close_tab.save")?;
    Ok(h)
}

fn asking(h: &Harness) -> bool {
    h.app.pending_tab_close.is_some()
}

fn saves(h: &mut Harness) -> usize {
    h.app
        .drain_platform_requests()
        .iter()
        .filter(|r| {
            matches!(
                r,
                PlatformRequest::SaveFileAsDialog { .. } | PlatformRequest::SaveFile { .. }
            )
        })
        .count()
}

/// The single save the host was asked for.
fn save_request(h: &mut Harness) -> Result<(u64, u64), String> {
    let requests = h.app.drain_platform_requests();
    match requests.as_slice() {
        [
            PlatformRequest::SaveFileAsDialog {
                save_id, tab_id, ..
            }
            | PlatformRequest::SaveFile {
                save_id, tab_id, ..
            },
        ] => Ok((*tab_id, *save_id)),
        other => Err(format!("expected one save, got {other:?}")),
    }
}

/// Answer the question with Save by clicking its button.
fn press_save(h: &mut Harness) -> Result<(u64, u64), String> {
    h.app.drain_platform_requests();
    h.click("modal.close_tab.save")?;
    save_request(h)
}

fn draw_another_wire(h: &mut Harness) {
    h.app.commit_wire(
        Point::new(0.0, 200.0),
        Point::new(40.0, 200.0),
        WireElbowMode::HorizontalFirst,
    );
}

fn saved_as(h: &mut Harness, (tab, save): (u64, u64)) -> bool {
    h.app
        .finish_save(tab, save, Some("/designs/kept.lsch".to_owned()))
}

#[test]
fn a_written_file_closes_the_tab_for_button_and_enter() -> Result<(), String> {
    for by_enter in [false, true] {
        let mut h = ask_to_close()?;
        let save = if by_enter {
            h.app.drain_platform_requests();
            h.key(Key::Enter, NONE);
            save_request(&mut h)?
        } else {
            press_save(&mut h)?
        };
        assert!(!asking(&h));
        assert_eq!(h.app.tab_count(), 2, "not before the host answers");
        assert!(saved_as(&mut h, save));
        assert_eq!(h.app.tab_count(), 1, "{by_enter}");
        assert_ne!(h.app.active_tab_id(), save.0);
    }
    Ok(())
}

#[test]
fn a_cancelled_or_failed_save_keeps_the_tab() -> Result<(), String> {
    let mut h = ask_to_close()?;
    let (tab, save) = press_save(&mut h)?;
    h.app.abandon_save(tab, save);
    assert_eq!(h.app.tab_count(), 2);
    assert!(h.app.is_active_dirty());
    assert_eq!(h.app.last_error(), None);
    // A late success for the abandoned save changes nothing.
    assert!(!saved_as(&mut h, (tab, save)));
    assert_eq!(h.app.tab_count(), 2);
    assert!(h.app.is_active_dirty());
    Ok(())
}

#[test]
fn an_ordinary_save_never_closes_because_of_an_older_one() -> Result<(), String> {
    // Whether or not the first save was ever answered.
    for answered in [true, false] {
        let mut h = ask_to_close()?;
        let first = press_save(&mut h)?;
        if answered {
            h.app.abandon_save(first.0, first.1);
            h.app.report_error("disk full");
        }
        h.app.request_save();
        let second = save_request(&mut h)?;
        assert!(!saved_as(&mut h, first));
        assert!(saved_as(&mut h, second));
        assert_eq!(h.app.tab_count(), 2, "{answered}");
        assert!(!h.app.is_active_dirty());
    }
    Ok(())
}

#[test]
fn an_edit_after_save_keeps_the_tab_changed() -> Result<(), String> {
    // A new edit, or an undo back past the save, both read as changed.
    for undo in [false, true] {
        let mut h = ask_to_close()?;
        let save = press_save(&mut h)?;
        if undo {
            h.app.undo()?;
        } else {
            draw_another_wire(&mut h);
        }
        assert!(saved_as(&mut h, save), "undo {undo}");
        assert_eq!(h.app.tab_count(), 2);
        assert!(h.app.is_active_dirty());
        assert_eq!(h.app.source_path.as_deref(), Some("/designs/kept.lsch"));
    }
    Ok(())
}

#[test]
fn a_replaced_document_ignores_the_answer() -> Result<(), String> {
    for by_command in [false, true] {
        let mut h = ask_to_close()?;
        let save = press_save(&mut h)?;
        let text = "(lunarschem_sch (version 1))\n";
        if by_command {
            h.app
                .session
                .execute(
                    "doc.load",
                    &serde_json::json!({ "name": "other.lsch", "text": text }),
                )
                .map_err(|e| e.to_string())?;
        } else {
            h.app.load_document_text("other.lsch", text)?;
        }
        assert!(!saved_as(&mut h, save), "{by_command}");
        assert_eq!(h.app.tab_count(), 2);
        assert_eq!(h.app.source_path, None);
        if by_command {
            // A command's text is in no file, so the tab still asks before it closes.
            assert!(h.app.is_active_dirty());
            assert!(!h.app.request_close_tab(1), "closing must ask");
        }
    }
    Ok(())
}

#[test]
fn a_background_tab_closes_without_switching_even_after_reordering() -> Result<(), String> {
    // Save by button, then by Enter: neither switches to the background tab.
    for by_enter in [false, true] {
        let mut h = Harness::new();
        let target = h.app.open_new_tab();
        h.idle(3);
        wire_on_canvas(&mut h)?;
        let shown = h.app.open_new_tab();
        h.idle(3);
        assert!(!h.app.request_close_tab(1));
        h.idle(5);
        let save = if by_enter {
            h.app.drain_platform_requests();
            h.key(Key::Enter, NONE);
            save_request(&mut h)?
        } else {
            press_save(&mut h)?
        };
        assert_eq!(save.0, target, "{by_enter}");
        assert_eq!(h.app.active_tab_id(), shown, "Save does not switch tabs");
        // The target moves from index 1 to 0.
        assert!(h.app.close_tab(0));
        assert!(saved_as(&mut h, save));
        assert_eq!(h.app.tab_count(), 1);
        assert_eq!(h.app.active_tab_id(), shown);
    }
    Ok(())
}

#[test]
fn closing_again_and_cancelling_withdraws_the_intent() -> Result<(), String> {
    let mut h = ask_to_close()?;
    let save = press_save(&mut h)?;
    assert!(!h.app.request_close_tab(1));
    h.app.cancel_pending_tab_close();
    assert!(saved_as(&mut h, save));
    assert_eq!(h.app.tab_count(), 2);
    assert!(!h.app.is_active_dirty());
    Ok(())
}

#[test]
fn enter_saves_even_with_discard_focused() -> Result<(), String> {
    // However far Tab has moved the focus.
    for tabs in 1..=4 {
        let mut h = ask_to_close()?;
        h.app.drain_platform_requests();
        for _ in 0..tabs {
            h.key(Key::Tab, NONE);
        }
        h.key(Key::Enter, NONE);
        assert_eq!(h.app.tab_count(), 2, "{tabs}");
        assert_eq!(saves(&mut h), 1, "{tabs}");
    }
    Ok(())
}

#[test]
fn a_held_enter_does_not_answer() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.open_new_tab();
    h.idle(3);
    wire_on_canvas(&mut h)?;
    // Down before the question and never released, so egui sees a repeat.
    h.key(Key::Enter, NONE);
    assert!(!h.app.request_close_tab(1));
    h.idle(3);
    h.app.drain_platform_requests();
    h.key(Key::Enter, NONE);
    assert!(asking(&h));
    assert_eq!(saves(&mut h), 0);
    Ok(())
}

#[test]
fn escape_and_cancel_keep_the_document() -> Result<(), String> {
    let mut h = ask_to_close()?;
    h.app.drain_platform_requests();
    h.key(Key::Escape, NONE);
    assert!(!asking(&h));
    assert!(!h.app.request_close_tab(1));
    h.idle(5);
    h.click("modal.close_tab.cancel")?;
    assert!(!asking(&h));
    assert_eq!(h.app.tab_count(), 2);
    assert_eq!(saves(&mut h), 0);
    Ok(())
}

#[test]
fn a_backdrop_click_keeps_the_question_and_discard_needs_its_button() -> Result<(), String> {
    let mut h = ask_to_close()?;
    for pos in [ON_CANVAS, Pos2::new(5.0, 5.0), Pos2::new(1270.0, 400.0)] {
        click(&mut h, pos);
        assert!(asking(&h), "{pos:?}");
        assert_eq!(h.app.tab_count(), 2, "{pos:?}");
        assert!(h.app.session.selection.is_empty(), "{pos:?}");
    }
    h.click("modal.close_tab.discard")?;
    assert!(!asking(&h));
    assert_eq!(h.app.tab_count(), 1);
    Ok(())
}

#[test]
fn nothing_behind_the_question_sees_the_keyboard_or_the_pointer() -> Result<(), String> {
    let mut h = ask_to_close()?;
    h.app.drain_platform_requests();
    let revision = h.app.session.revision();
    let ctrl = Modifiers::COMMAND;
    for (key, modifiers) in [
        (Key::W, NONE),
        (Key::S, NONE),
        (Key::A, NONE),
        (Key::W, ctrl),
        (Key::S, ctrl),
        (Key::S, Modifiers::COMMAND | Modifiers::SHIFT),
        (Key::Z, ctrl),
        (Key::N, ctrl),
        (Key::Backtick, Modifiers::CTRL),
        (Key::Delete, NONE),
    ] {
        h.key(key, modifiers);
        assert!(asking(&h), "{key:?}");
        assert_eq!(h.app.active_tool, ActiveTool::Select, "{key:?}");
        assert!(!h.app.command_palette_open, "{key:?}");
        assert!(!h.app.component_picker.open, "{key:?}");
        assert!(!h.app.panels.script_console.open, "{key:?}");
        assert_eq!(h.app.tab_count(), 2, "{key:?}");
        assert_eq!(h.app.session.revision(), revision, "{key:?}");
    }
    assert_eq!(
        saves(&mut h),
        0,
        "a save shortcut saved behind the question"
    );
    // Typed text is blocked too.
    h.frame(vec![
        Event::Text("s".to_owned()),
        Event::Text("a".to_owned()),
    ]);
    assert!(asking(&h));
    // Neither are the ribbon and navigation controls behind it.
    let camera = h.app.camera;
    let tool = h.app.active_tool;
    for id in ["nav.zoom_in", "nav.fit", "ribbon.fit", "ribbon.tool.wire"] {
        h.click(id)?;
        assert!(asking(&h), "{id}");
    }
    assert_eq!(h.app.camera, camera);
    assert_eq!(h.app.active_tool, tool);
    // Neither do the programmatic ways to open an overlay.
    h.app.toggle_command_palette();
    h.app.open_component_picker();
    assert!(!h.app.command_palette_open && !h.app.component_picker.open);
    click(&mut h, ON_CANVAS);
    assert!(h.app.session.selection.is_empty());
    Ok(())
}

#[test]
fn asking_closes_an_open_overlay() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.open_new_tab();
    h.idle(3);
    wire_on_canvas(&mut h)?;
    h.app.open_component_picker();
    h.idle(3);
    assert!(!h.app.request_close_tab(1));
    assert!(!h.app.component_picker.open);
    Ok(())
}

#[test]
fn a_click_outside_the_palette_or_picker_only_closes_it() -> Result<(), String> {
    for picker in [false, true] {
        let mut h = Harness::new();
        wire_on_canvas(&mut h)?;
        if picker {
            h.key(Key::A, NONE);
        } else {
            h.key(Key::K, Modifiers::COMMAND);
        }
        h.idle(10);
        assert_eq!(h.app.component_picker.open, picker);
        assert_eq!(h.app.command_palette_open, !picker);
        if picker {
            // A click inside the picker keeps it open.
            h.click("picker.search")?;
            assert!(h.app.component_picker.open);
        }
        click(&mut h, ON_CANVAS);
        assert!(!h.app.component_picker.open && !h.app.command_palette_open);
        assert!(h.app.session.selection.is_empty(), "{picker}");
        // And the canvas answers again.
        click(&mut h, ON_CANVAS);
        assert!(!h.app.session.selection.is_empty(), "{picker}");
    }
    Ok(())
}

#[test]
fn a_pinned_picker_leaves_the_canvas_usable() -> Result<(), String> {
    let mut h = Harness::new();
    wire_on_canvas(&mut h)?;
    h.app.component_picker.pinned = true;
    h.app.open_component_picker();
    h.idle(10);
    click(&mut h, ON_CANVAS);
    assert!(h.app.component_picker.open);
    assert!(!h.app.session.selection.is_empty());
    Ok(())
}

#[test]
fn only_one_overlay_is_open() {
    let mut h = Harness::new();
    h.app.toggle_command_palette();
    h.app.open_component_picker();
    assert!(h.app.component_picker.open && !h.app.command_palette_open);
    h.app.toggle_command_palette();
    assert!(h.app.command_palette_open && !h.app.component_picker.open);

    // A pinned picker gives way to the palette too.
    let mut h = Harness::new();
    h.app.component_picker.pinned = true;
    h.app.open_component_picker();
    h.idle(5);
    h.app.toggle_command_palette();
    h.idle(5);
    assert!(h.app.command_palette_open && !h.app.component_picker.open);
}

/// A headless app driven by the clock.
struct Clock {
    ctx: egui::Context,
    app: LunarSchemUi,
    size: Vec2,
    now: f64,
    /// The repaint the last frame asked for.
    delay: std::time::Duration,
}

impl Clock {
    fn new(size: Vec2) -> Self {
        let mut clock = Self {
            ctx: egui::Context::default(),
            app: LunarSchemUi::new(),
            size,
            now: 0.0,
            delay: std::time::Duration::MAX,
        };
        clock.wait(0.5);
        clock
    }

    fn frame(&mut self, step: f64, events: Vec<Event>) {
        self.now += step;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.now),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let output = self.ctx.run(input, |ctx| app.ui(ctx));
        if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT) {
            self.delay = viewport.repaint_delay;
        }
    }

    /// Frames at 144 per second.
    fn wait(&mut self, seconds: f64) {
        self.wait_at(seconds, 144.0);
    }

    /// Frames of `1 / fps` seconds until `seconds` have passed.
    fn wait_at(&mut self, seconds: f64, fps: f64) {
        let step = 1.0 / fps;
        let mut left = seconds;
        while left > 0.0 {
            self.frame(step.min(left), Vec::new());
            left -= step;
        }
    }

    fn shown(&self, text: &str) -> bool {
        self.app.toasts.texts().any(|t| t == text)
    }

    fn rect(&self, id: &str) -> Result<Rect, String> {
        self.app
            .last_layout
            .control_rects
            .get(id)
            .copied()
            .ok_or_else(|| format!("missing control `{id}`"))
    }
}

#[test]
fn messages_leave_after_their_time_at_any_frame_rate() {
    // Severity sets the time; the frame rate does not change it.
    for (fps, severity, seconds) in [
        (144.0, Severity::Info, 3.0),
        (144.0, Severity::Success, 3.0),
        (144.0, Severity::Warning, 6.0),
        (30.0, Severity::Info, 3.0),
        (240.0, Severity::Info, 3.0),
    ] {
        let mut c = Clock::new(Vec2::new(1280.0, 800.0));
        c.app.toasts.push(severity, "note");
        c.wait_at(seconds - 0.2, fps);
        assert!(c.shown("note"), "{fps} fps: {severity:?} left early");
        c.wait_at(0.4, fps);
        assert!(!c.shown("note"), "{fps} fps: {severity:?} stayed");
    }
    // One long frame ages a message by its clock, not by its frames.
    let mut c = Clock::new(Vec2::new(1280.0, 800.0));
    c.app.toasts.push(Severity::Info, "note");
    // The first frame that sees the note starts its time.
    c.frame(0.0, Vec::new());
    c.frame(2.9, Vec::new());
    assert!(c.shown("note"));
    c.frame(0.2, Vec::new());
    assert!(!c.shown("note"));
}

#[test]
fn a_message_asks_to_be_woken_and_leaves_without_input() {
    let mut c = Clock::new(Vec2::new(1280.0, 800.0));
    c.app.toasts.push(Severity::Info, "note");
    // Until egui has settled and only the message wants another frame.
    c.wait(1.0);
    assert!(c.delay.as_secs_f64() <= 2.1, "{:?}", c.delay);
    c.frame(2.5, Vec::new());
    assert!(!c.shown("note"));
}

#[test]
fn an_error_stays_until_dismissed() -> Result<(), String> {
    let mut c = Clock::new(Vec2::new(1280.0, 800.0));
    c.app.report_error("broken");
    c.wait(0.1);
    c.frame(1000.0, Vec::new());
    c.wait(0.1);
    assert_eq!(c.app.last_error(), Some("broken"));
    let pos = c.rect("toast.error.close")?.center();
    c.frame(0.01, vec![Event::PointerMoved(pos)]);
    c.wait(0.1);
    for pressed in [true, false] {
        c.frame(
            0.01,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: NONE,
            }],
        );
    }
    assert_eq!(c.app.last_error(), None);
    Ok(())
}

#[test]
fn the_pointer_holds_a_message() -> Result<(), String> {
    let mut c = Clock::new(Vec2::new(1280.0, 800.0));
    c.app
        .toasts
        .push_in(c.app.active_tab_id(), "probe", Severity::Info, "note");
    c.wait(1.0);
    let rect = c.rect("toast.probe")?;
    c.frame(0.01, vec![Event::PointerMoved(rect.center())]);
    c.wait(10.0);
    assert!(c.shown("note"));
    c.frame(0.01, vec![Event::PointerMoved(Pos2::new(5.0, 400.0))]);
    c.wait(1.7);
    assert!(c.shown("note"), "the pause was not kept");
    c.wait(0.6);
    assert!(!c.shown("note"));
    Ok(())
}

#[test]
fn the_same_text_again_restarts_instead_of_stacking() {
    let mut c = Clock::new(Vec2::new(1280.0, 800.0));
    c.app.toasts.push(Severity::Info, "note");
    c.wait(2.0);
    c.app.toasts.push(Severity::Info, "note");
    assert_eq!(c.app.toasts.texts().count(), 1);
    c.wait(2.0);
    assert!(c.shown("note"));
    c.wait(1.2);
    assert!(!c.shown("note"));
}

#[test]
fn long_messages_stack_inside_a_small_window() -> Result<(), String> {
    let mut c = Clock::new(Vec2::new(640.0, 740.0));
    for n in 0..6 {
        let long = format!(
            "error {n}: {}",
            "the netlist could not be read. ".repeat(40)
        );
        c.app.report_error(long);
    }
    c.wait(0.5);
    assert_eq!(c.app.toasts.texts().count(), 4);
    let canvas = c.app.last_layout.canvas_rect.ok_or("no canvas")?;
    let pill = c.app.last_layout.nav_pill_rect.ok_or("no toolbar")?;
    let buttons: Vec<Rect> = c
        .app
        .last_layout
        .control_rects
        .iter()
        .filter(|(id, _)| *id == "toast.error.close" || id.starts_with("toast.close."))
        .map(|(_, rect)| *rect)
        .collect();
    assert_eq!(buttons.len(), 4);
    for button in &buttons {
        assert!(canvas.contains_rect(*button), "{button:?} {canvas:?}");
        assert!(button.bottom() <= pill.top(), "{button:?} {pill:?}");
    }
    // The newest is lowest, limited in height and inside the canvas.
    let newest = c.app.last_layout.error_toast_rect.ok_or("no toast")?;
    assert!(canvas.contains_rect(newest), "{newest:?} {canvas:?}");
    assert!(newest.bottom() <= pill.top());
    assert!(newest.height() < 130.0, "{newest:?}");
    let close = c.rect("toast.error.close")?;
    assert!(buttons.iter().all(|b| b.top() <= close.top()));
    // A probe notice in the same frame sits below the error, inside the canvas.
    let tab = c.app.active_tab_id();
    c.app
        .toasts
        .push_in(tab, "probe", Severity::Info, "probe note");
    c.wait(0.5);
    let probe = c.rect("toast.probe")?;
    let error = c.app.last_layout.error_toast_rect.ok_or("no toast")?;
    assert!(canvas.contains_rect(probe), "{probe:?} {canvas:?}");
    assert!(error.bottom() <= probe.top(), "{error:?} {probe:?}");
    Ok(())
}

/// A background tab's notice waits, unaged, until its document is shown.
#[test]
fn a_notice_ages_only_while_its_document_is_shown() {
    let mut c = Clock::new(Vec2::new(1280.0, 800.0));
    let first = c.app.active_tab_id();
    c.app.open_new_tab();
    c.app
        .toasts
        .push_in(first, "probe", Severity::Info, "results");
    c.wait(10.0);
    assert!(c.shown("results"));
    assert!(c.app.probe_notice().is_none());
    assert!(c.app.switch_tab(0));
    c.wait(1.0);
    assert_eq!(c.app.probe_notice(), Some("results"));
    c.wait(2.5);
    assert!(c.app.probe_notice().is_none());
}
