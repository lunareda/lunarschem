// SPDX-License-Identifier: GPL-3.0-or-later
//! Touch gestures on the canvas: one finger pans, two fingers pinch, a long
//! press opens the canvas menu or draws a box, and a two-finger gesture drops
//! a one-finger move it interrupts.
//!
//! A browser sends a finger both as touch events and as the primary pointer,
//! so these frames do the same.

use egui::{
    Event, Modifiers, PointerButton, Pos2, RawInput, Rect, TouchDeviceId, TouchId, TouchPhase,
};
use ferroschem_core::Point;
use ferroschem_ui_egui::{FerroSchemUi, InputMode};

const W: f32 = 390.0;
const H: f32 = 844.0;

struct Phone {
    ctx: egui::Context,
    app: FerroSchemUi,
    time: f64,
}

impl Phone {
    fn new() -> Self {
        let mut phone = Self {
            ctx: egui::Context::default(),
            app: FerroSchemUi::new(),
            time: 0.0,
        };
        phone.app.input_mode = InputMode::Touch;
        for _ in 0..3 {
            phone.frame(Vec::new());
        }
        phone
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(W, H))),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| app.ui(ctx));
    }

    /// Let `seconds` pass with fingers held still.
    fn hold(&mut self, seconds: f64) {
        let frames = (seconds * 60.0).ceil() as usize;
        for _ in 0..frames {
            self.frame(Vec::new());
        }
    }

    fn screen(&self, world: Point) -> Pos2 {
        let p = self.app.camera.world_to_screen(world);
        Pos2::new(p.x as f32, p.y as f32)
    }
}

fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
    Event::Touch {
        device_id: TouchDeviceId(0),
        id: TouchId(id),
        phase,
        pos,
        force: None,
    }
}

/// The first finger, as the browser reports it: a touch and the pointer.
fn down(pos: Pos2) -> Vec<Event> {
    vec![
        touch(0, TouchPhase::Start, pos),
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn moved(pos: Pos2) -> Vec<Event> {
    vec![touch(0, TouchPhase::Move, pos), Event::PointerMoved(pos)]
}

fn up(pos: Pos2) -> Vec<Event> {
    vec![
        touch(0, TouchPhase::End, pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
        Event::PointerGone,
    ]
}

/// An empty spot on the canvas of the start-up schematic.
fn empty_spot(phone: &Phone) -> Pos2 {
    phone.screen(Point::new(-200.0, 200.0))
}

#[test]
fn one_finger_drag_on_empty_canvas_pans_and_selects_nothing() {
    let mut phone = Phone::new();
    let start = empty_spot(&phone);
    let origin_before = phone.screen(Point::new(0.0, 0.0));
    let end = start + egui::vec2(60.0, 40.0);

    phone.frame(down(start));
    phone.frame(moved(start + egui::vec2(20.0, 10.0)));
    phone.frame(moved(end));
    phone.frame(up(end));

    let origin_after = phone.screen(Point::new(0.0, 0.0));
    assert!(
        (origin_after - origin_before).length() > 40.0,
        "the canvas did not pan: {origin_before:?} -> {origin_after:?}"
    );
    assert!(phone.app.session.selection.is_empty());
    assert!(phone.app.marquee_anchor.is_none());
}

#[test]
fn two_fingers_pinch_zoom_and_drop_a_started_move() {
    let mut phone = Phone::new();
    // Select R1, then start moving it with one finger.
    let r1 = phone.screen(Point::new(40.0, -40.0));
    phone.frame(down(r1));
    phone.frame(up(r1));
    phone.hold(0.5);
    assert!(
        !phone.app.session.selection.is_empty(),
        "the tap did not select R1"
    );
    let history = phone.app.session.history().len();
    let zoom = phone.app.camera.zoom;

    phone.frame(down(r1));
    phone.frame(moved(r1 + egui::vec2(10.0, 0.0)));
    phone.frame(moved(r1 + egui::vec2(20.0, 0.0)));
    assert!(phone.app.drag_move.is_some(), "the move did not start");

    // A second finger lands, and the two spread apart.
    let f1 = r1 + egui::vec2(20.0, 0.0);
    let f2 = f1 + egui::vec2(80.0, 0.0);
    phone.frame(vec![touch(1, TouchPhase::Start, f2)]);
    phone.frame(vec![
        touch(0, TouchPhase::Move, f1 - egui::vec2(30.0, 0.0)),
        Event::PointerMoved(f1 - egui::vec2(30.0, 0.0)),
        touch(1, TouchPhase::Move, f2 + egui::vec2(30.0, 0.0)),
    ]);
    phone.frame(vec![
        touch(0, TouchPhase::Move, f1 - egui::vec2(60.0, 0.0)),
        Event::PointerMoved(f1 - egui::vec2(60.0, 0.0)),
        touch(1, TouchPhase::Move, f2 + egui::vec2(60.0, 0.0)),
    ]);
    assert!(phone.app.drag_move.is_none(), "the move was not dropped");
    phone.frame(vec![touch(1, TouchPhase::End, f2 + egui::vec2(60.0, 0.0))]);
    phone.frame(up(f1 - egui::vec2(60.0, 0.0)));
    phone.frame(Vec::new());

    assert!(
        phone.app.camera.zoom > zoom * 1.2,
        "the pinch did not zoom in: {zoom} -> {}",
        phone.app.camera.zoom
    );
    assert_eq!(
        phone.app.session.history().len(),
        history,
        "the interrupted move left an edit behind"
    );
}

#[test]
fn long_press_on_an_item_opens_the_canvas_menu_with_it_selected() -> Result<(), &'static str> {
    let mut phone = Phone::new();
    let r1 = phone.screen(Point::new(40.0, -40.0));
    phone.frame(down(r1));
    phone.hold(1.0);
    phone.frame(up(r1));
    phone.frame(Vec::new());

    assert!(
        !phone.app.session.selection.is_empty(),
        "R1 was not selected"
    );
    let menu = phone.app.canvas_menu.ok_or("no canvas menu")?;
    assert!(menu.on_item);
    let rects = &phone.app.last_layout.control_rects;
    assert!(rects.contains_key("canvas_menu.properties"));
    // On a phone the menu is an action sheet along the bottom.
    let sheet = rects.get("canvas_menu").copied().ok_or("no menu rect")?;
    assert!(sheet.bottom() >= H - 1.0 && sheet.width() >= W - 1.0);
    let delete = rects
        .get("canvas_menu.edit.delete")
        .copied()
        .ok_or("no Delete in the menu")?;

    // Delete from the menu removes R1 and closes the menu.
    let before = phone.app.session.history().len();
    phone.frame(down(delete.center()));
    phone.frame(up(delete.center()));
    phone.frame(Vec::new());
    assert!(phone.app.canvas_menu.is_none());
    assert_eq!(phone.app.session.history().len(), before + 1);
    Ok(())
}

#[test]
fn long_press_then_drag_draws_a_selection_box() {
    let mut phone = Phone::new();
    // A box from above left of R1 to below right of C1 holds both.
    let start = phone.screen(Point::new(-20.0, -100.0));
    let end = phone.screen(Point::new(180.0, 80.0));
    phone.frame(down(start));
    phone.hold(1.0);
    phone.frame(moved(start + (end - start) * 0.5));
    assert!(phone.app.marquee_anchor.is_some(), "the box did not start");
    phone.frame(moved(end));
    phone.frame(up(end));
    phone.frame(Vec::new());

    assert!(phone.app.canvas_menu.is_none());
    assert!(
        phone.app.session.selection.instances.len() >= 2,
        "the box selected {:?}",
        phone.app.session.selection.instances
    );
}

#[test]
fn double_tap_on_empty_canvas_zooms_in_and_the_pill_keeps_only_fit() {
    let mut phone = Phone::new();
    let rects = &phone.app.last_layout.control_rects;
    assert!(rects.contains_key("nav.fit"));
    assert!(
        !rects.contains_key("nav.zoom_in"),
        "pinch replaces the zoom buttons"
    );

    let spot = empty_spot(&phone);
    let zoom = phone.app.camera.zoom;
    for _ in 0..2 {
        phone.frame(down(spot));
        phone.frame(up(spot));
    }
    phone.frame(Vec::new());
    assert!(
        phone.app.camera.zoom > zoom * 1.2,
        "a double tap did not zoom in"
    );
    assert!(phone.app.session.selection.is_empty());
}
