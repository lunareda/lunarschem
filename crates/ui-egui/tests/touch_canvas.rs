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
use lunarschem_core::Point;
use lunarschem_ui_egui::{InputMode, LunarSchemUi};

const W: f32 = 390.0;
const H: f32 = 844.0;

struct Phone {
    ctx: egui::Context,
    app: LunarSchemUi,
    time: f64,
}

impl Phone {
    fn new() -> Self {
        let mut phone = Self {
            ctx: egui::Context::default(),
            app: LunarSchemUi::new(),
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
    // Fingers get a shorter long press than egui's 0.8 s.
    phone.hold(0.6);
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

/// The entries of the menu name parts by their place in the list, which an edit changes.
#[test]
fn an_edit_under_the_open_canvas_menu_closes_it() -> Result<(), String> {
    let mut phone = Phone::new();
    let r1 = phone.screen(Point::new(40.0, -40.0));
    phone.frame(down(r1));
    phone.hold(0.6);
    phone.frame(up(r1));
    phone.frame(Vec::new());
    assert!(phone.app.canvas_menu.is_some());
    let first = serde_json::json!({ "index": 0 });
    let gone = phone.app.session.execute("sch.instance.delete", &first);
    gone.map_err(|e| e.to_string())?;
    phone.frame(Vec::new());
    assert!(phone.app.canvas_menu.is_none());
    Ok(())
}

#[test]
fn long_press_then_drag_draws_a_selection_box() {
    let mut phone = Phone::new();
    // A box from above left of R1 to below right of C1 holds both.
    let start = phone.screen(Point::new(-20.0, -100.0));
    let end = phone.screen(Point::new(240.0, 80.0));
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

impl Phone {
    fn rect(&self, name: &str) -> Option<Rect> {
        self.app.last_layout.control_rects.get(name).copied()
    }

    /// A finger tap on the control `name`, then a few frames to settle.
    fn tap(&mut self, name: &str) -> Result<(), String> {
        let pos = self
            .rect(name)
            .ok_or_else(|| format!("missing {name}"))?
            .center();
        self.frame(down(pos));
        self.frame(up(pos));
        self.hold(0.1);
        Ok(())
    }

    fn counts(&self) -> (usize, usize) {
        self.app
            .session
            .document
            .as_schematic()
            .map_or((0, 0), |s| (s.wires.len(), s.instances.len()))
    }
}

#[test]
fn the_part_button_opens_the_picker_page_and_place_drops_the_ghost() -> Result<(), String> {
    let mut phone = Phone::new();
    phone.tap("phone.dock.part")?;
    assert!(phone.app.component_picker.open, "Part opened no picker");
    let page = phone
        .app
        .last_layout
        .component_picker_rect
        .ok_or("no picker page")?;
    assert!(
        page.width() >= W - 1.0,
        "the picker is not a full page: {page:?}"
    );
    // The search box waits for a tap, so the keyboard does not cover the list.
    assert!(!phone.app.component_picker.focus_search_pending);

    let row = phone
        .app
        .last_layout
        .control_rects
        .iter()
        .find(|(name, rect)| {
            name.starts_with("picker.item.") && rect.bottom() < H - 20.0 && rect.top() > page.top()
        })
        .map(|(name, _)| name.clone())
        .ok_or("no part row on screen")?;
    let part = row
        .trim_start_matches("picker.item.")
        .trim_start_matches("recent.");
    let part = part.to_owned();
    phone.tap(&row)?;
    assert!(
        !phone.app.component_picker.open,
        "a pick left the picker open"
    );
    assert_eq!(phone.app.active_tool, lunarschem_ui_egui::ActiveTool::Place);
    assert_eq!(phone.app.place_tool.symbol, part);

    // The part waits as a ghost at the centre of the view.
    let ghost = phone.app.place_tool.touch_ghost.ok_or("no ghost")?;
    let canvas = phone.app.last_layout.canvas_rect.ok_or("no canvas")?;
    assert!(
        phone.screen(ghost).distance(canvas.center()) < 40.0,
        "the ghost is not at the centre"
    );
    assert!(phone.rect("phone.bar.part").is_some(), "no Part on the bar");

    // A drag that starts on the ghost moves it and does not pan.
    let origin = phone.screen(Point::new(0.0, 0.0));
    let start = phone.screen(ghost);
    phone.frame(down(start));
    for step in 1..=6 {
        phone.frame(moved(start + egui::vec2(15.0 * step as f32, 0.0)));
    }
    phone.frame(up(start + egui::vec2(90.0, 0.0)));
    phone.hold(0.1);
    let moved_to = phone.app.place_tool.touch_ghost.ok_or("ghost gone")?;
    assert!(moved_to.x > ghost.x, "the drag did not move the ghost");
    assert!(
        (phone.screen(Point::new(0.0, 0.0)) - origin).length() < 1.0,
        "dragging the ghost panned the canvas"
    );

    // Place drops it there and keeps placing the same part.
    let (_, before) = phone.counts();
    phone.tap("phone.bar.drop")?;
    let (_, after) = phone.counts();
    assert_eq!(after, before + 1, "Place dropped no part");
    assert_eq!(phone.app.active_tool, lunarschem_ui_egui::ActiveTool::Place);
    let next = phone.app.place_tool.touch_ghost.ok_or("no next ghost")?;
    assert!(
        next.x > moved_to.x,
        "the next ghost sits on the dropped part"
    );
    Ok(())
}

#[test]
fn a_wire_drawn_by_taps_shows_the_lens_and_ends_on_a_wire() -> Result<(), String> {
    let mut phone = Phone::new();
    phone.tap("phone.dock.tool.wire")?;
    assert_eq!(phone.app.active_tool, lunarschem_ui_egui::ActiveTool::Wire);
    let (wires, _) = phone.counts();

    // A finger held still shows the lens above it; lifting starts the wire,
    // even after a long hold.
    let a = empty_spot(&phone);
    phone.frame(down(a));
    phone.hold(1.2);
    let lens = phone.rect("canvas.lens").ok_or("no lens while held")?;
    assert!(lens.bottom() < a.y, "the lens is not above the finger");
    phone.frame(up(a));
    phone.hold(0.1);
    let start = phone.app.wire_draw.start.ok_or("the wire did not start")?;

    // A tap further on adds a segment.
    let b = a + egui::vec2(0.0, 80.0);
    phone.frame(down(b));
    phone.frame(up(b));
    phone.hold(0.4);
    assert_eq!(phone.counts().0, wires + 1, "no segment was added");
    assert!(phone.app.wire_draw.start.is_some());

    // A slide is a pan and sets no point.
    let c = b + egui::vec2(80.0, 0.0);
    phone.frame(down(c));
    phone.frame(moved(c + egui::vec2(30.0, 0.0)));
    phone.frame(up(c + egui::vec2(30.0, 0.0)));
    phone.hold(0.4);
    assert_eq!(phone.counts().0, wires + 1, "a slide added a segment");

    // Ending on the wire's first point finishes it.
    let back = phone.screen(start);
    phone.frame(down(back));
    phone.frame(up(back));
    phone.hold(0.4);
    assert!(
        phone.counts().0 > wires + 1,
        "the closing segment is missing"
    );
    assert!(
        phone.app.wire_draw.start.is_none(),
        "landing on a wire did not finish it"
    );
    Ok(())
}

/// Where the first file of the Workspace panel is.
fn first_file(phone: &Phone) -> Option<Pos2> {
    let rects = &phone.app.last_layout.control_rects;
    let row = rects.iter().find(|(id, _)| id.ends_with(".file.f00.lsch"));
    row.map(|(_, rect)| rect.center())
}

/// On a phone, dragging a file used to win over scrolling the list.
#[test]
fn a_finger_on_a_file_scrolls_the_list_and_a_long_press_opens_its_menu() -> Result<(), String> {
    let mut phone = Phone::new();
    let files = (0..60).map(|n| format!("f{n:02}.lsch")).collect();
    let params = serde_json::json!({ "root": "/chip", "files": {} });
    phone
        .app
        .session
        .execute("workspace.load", &params)
        .map_err(|e| e.to_string())?;
    phone.app.workspace_opened("/chip", files);
    phone.app.open_panel(lunarschem_ui_egui::PanelId::Workspace);
    phone.hold(0.5);

    let before = first_file(&phone).ok_or("no file row")?;
    let start = before + egui::vec2(0.0, 200.0);
    phone.frame(down(start));
    for step in 1..=10 {
        phone.frame(moved(start - egui::vec2(0.0, 15.0 * step as f32)));
    }
    let after = first_file(&phone).ok_or("no file row")?;
    assert!(before.y - after.y > 100.0, "{before:?} -> {after:?}");
    phone.frame(up(start - egui::vec2(0.0, 150.0)));
    phone.hold(1.5);

    assert!(!phone.ctx.is_context_menu_open());
    phone.frame(down(start));
    phone.hold(1.0);
    phone.frame(up(start));
    phone.hold(0.1);
    assert!(phone.ctx.is_context_menu_open(), "no menu to move a file");
    Ok(())
}
