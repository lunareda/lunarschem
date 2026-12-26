// SPDX-License-Identifier: GPL-3.0-or-later
//! The toast stack's edges: a clock that is not a number, hostile text, the
//! home page, Esc, and the same error twice. The timing and layout of messages
//! are in `dialogs_and_toasts.rs`.

mod dock_support;

use dock_support::Harness;
use egui::{Context, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
use lunarschem_core::Point;
use lunarschem_ui_egui::{AppView, LunarSchemUi, MAX_TOASTS, Severity, WireElbowMode};

const NONE: Modifiers = Modifiers::NONE;

/// Clear of the palette, the picker and the side cards at 1280x800.
const ON_CANVAS: Pos2 = Pos2::new(330.0, 690.0);

fn click(h: &mut Harness, pos: Pos2) {
    h.button(pos, true);
    h.button(pos, false);
    h.idle(20);
}

fn select_wire_on_canvas(h: &mut Harness) -> Result<(), String> {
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
    Ok(())
}

/// A headless app driven by its clock.
struct Clock {
    ctx: Context,
    app: LunarSchemUi,
    size: Vec2,
    now: f64,
}

impl Clock {
    fn new() -> Self {
        let mut clock = Self {
            ctx: Context::default(),
            app: LunarSchemUi::new(),
            size: Vec2::new(1280.0, 800.0),
            now: 0.0,
        };
        clock.wait(0.5);
        clock
    }

    fn frame(&mut self, step: f64) {
        self.now += step;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.now),
            ..RawInput::default()
        };
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| app.ui(ctx));
    }

    /// Frames at 144 per second until `seconds` have passed.
    fn wait(&mut self, seconds: f64) {
        let step = 1.0_f64 / 144.0;
        let mut left = seconds;
        while left > 0.0 {
            let slice = step.min(left);
            self.frame(slice);
            left -= slice;
        }
    }

    fn shown(&self, text: &str) -> bool {
        self.app.toasts.texts().any(|t| t == text)
    }
}

#[test]
fn a_clock_that_is_not_a_number_keeps_messages_and_breaks_nothing() {
    let mut c = Clock::new();
    c.app.toasts.push(Severity::Info, "note");
    c.frame(0.0);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, c.size)),
        time: Some(f64::NAN),
        ..RawInput::default()
    };
    let app = &mut c.app;
    let _ = c.ctx.run(input, |ctx| app.ui(ctx));
    assert!(c.shown("note"));
    c.wait(3.2);
    assert!(!c.shown("note"));
}

#[test]
fn the_same_error_twice_is_one_error_and_clearing_errors_keeps_notes() {
    let mut c = Clock::new();
    c.app.toasts.push(Severity::Info, "note");
    c.app.report_error("broken");
    c.app.report_error("broken");
    assert_eq!(c.app.toasts.texts().count(), 2);
    c.app.report_error("other");
    assert_eq!(c.app.last_error(), Some("other"));
    c.app.clear_error();
    assert_eq!(c.app.last_error(), None);
    c.wait(0.1);
    assert!(c.shown("note"));
}

#[test]
fn the_home_page_shows_errors_and_not_a_tab_probe_notice() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.view = AppView::Home;
    h.app.report_error("home error");
    let tab = h.app.active_tab_id();
    h.app
        .toasts
        .push_in(tab, "probe", Severity::Info, "probe note");
    h.idle(3);
    assert!(h.has("toast.error.close"));
    assert!(h.app.last_layout.error_toast_rect.is_some());
    assert!(!h.has("toast.probe"));
    assert_eq!(h.app.probe_notice(), Some("probe note"));
    Ok(())
}

#[test]
fn escape_takes_the_selection_and_never_a_message() -> Result<(), String> {
    let mut h = Harness::new();
    select_wire_on_canvas(&mut h)?;
    h.app.toasts.push(Severity::Info, "note");
    h.app.report_error("bad");
    h.idle(3);
    h.key(Key::Escape, NONE);
    assert!(h.app.session.selection.is_empty());
    assert_eq!(h.app.last_error(), Some("bad"));
    assert!(h.app.toasts.texts().any(|t| t == "note"));
    Ok(())
}

#[test]
fn escape_closes_an_error_once_nothing_else_wants_it() -> Result<(), String> {
    let mut h = Harness::new();
    select_wire_on_canvas(&mut h)?;
    h.app.report_error("bad");
    h.idle(3);
    h.key(Key::Escape, NONE);
    assert_eq!(h.app.last_error(), Some("bad"));
    h.key(Key::Escape, NONE);
    h.idle(2);
    assert!(!h.has("toast.error.close"));
    Ok(())
}

#[test]
fn hostile_text_cannot_overfill_the_stack() {
    let mut c = Clock::new();
    c.app.report_error("");
    c.app.report_error("\0\u{7}\r\n\t".repeat(50));
    c.app.report_error("\u{1F642}".repeat(2000));
    c.app.report_error("x".repeat(20_000));
    c.app.toasts.push(Severity::Info, "e".repeat(5000));
    c.wait(0.2);
    assert!(c.app.toasts.texts().count() <= MAX_TOASTS);
    assert!(c.app.last_error().is_some());
}
