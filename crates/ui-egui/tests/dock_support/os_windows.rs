// SPDX-License-Identifier: GPL-3.0-or-later
//! A stand-in immediate-viewport renderer: runs each OS window with input of
//! its own, as `eframe` does.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use egui::{
    Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2, ViewportCommand,
    ViewportEvent, ViewportId, ViewportInfo,
};
use ferroschem_ui_egui::PanelId;
use ferroschem_ui_egui::PanelPlacement;
use ferroschem_ui_egui::components::panel::spec;

use super::{H, Harness, W};

pub const MONITOR: Vec2 = Vec2::new(2560.0, 1440.0);

/// What the stand-in renderer was asked for in the last frame.
#[derive(Debug, Clone)]
pub struct Shown {
    pub id: ViewportId,
    pub pos: Option<Pos2>,
    pub size: Vec2,
    pub text: Vec<String>,
}

#[derive(Default)]
pub struct Os {
    /// Windows drawn in the last frame, by title.
    pub shown: BTreeMap<String, Shown>,
    /// Input waiting for a window.
    pub events: BTreeMap<String, Vec<Event>>,
    pub closing: BTreeSet<String>,
    /// Where the user moved and resized a window to.
    pub moved: BTreeMap<String, Rect>,
    pub minimized: BTreeSet<String>,
    /// The window with keyboard focus; `None` for the main window.
    pub focused: Option<String>,
}

pub struct Windows {
    pub h: Harness,
    pub os: Rc<RefCell<Os>>,
    /// Commands sent to windows in the last frame.
    pub commands: Vec<(ViewportId, ViewportCommand)>,
}

fn painted_text(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
        egui::Shape::Vec(v) => v.iter().for_each(|s| painted_text(s, out)),
        _ => {}
    }
}

impl Windows {
    pub fn new() -> Self {
        let h = Harness::new();
        h.ctx.set_embed_viewports(false);
        let os = Rc::new(RefCell::new(Os::default()));
        let shared = Rc::clone(&os);
        Context::set_immediate_viewport_renderer(move |ctx, viewport| {
            let id = viewport.ids.this;
            let title = viewport.builder.title.clone().unwrap_or_default();
            let (input, pos, size) = {
                let mut os = shared.borrow_mut();
                let moved = os.moved.get(&title).copied();
                let pos = viewport.builder.position;
                let size = viewport
                    .builder
                    .inner_size
                    .unwrap_or(Vec2::new(600.0, 400.0));
                let rect = moved.unwrap_or(Rect::from_min_size(
                    pos.unwrap_or(Pos2::new(100.0, 100.0)),
                    size,
                ));
                let events = os.events.remove(&title).unwrap_or_default();
                let info = ViewportInfo {
                    parent: Some(ViewportId::ROOT),
                    monitor_size: Some(MONITOR),
                    inner_rect: Some(rect),
                    outer_rect: Some(rect),
                    focused: Some(os.focused.as_ref() == Some(&title)),
                    minimized: Some(os.minimized.contains(&title)),
                    events: if os.closing.remove(&title) {
                        vec![ViewportEvent::Close]
                    } else {
                        Vec::new()
                    },
                    ..ViewportInfo::default()
                };
                let input = RawInput {
                    viewport_id: id,
                    viewports: std::iter::once((id, info)).collect(),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, rect.size())),
                    modifiers: events
                        .iter()
                        .find_map(|e| match e {
                            Event::Key { modifiers, .. } => Some(*modifiers),
                            _ => None,
                        })
                        .unwrap_or_default(),
                    events,
                    ..RawInput::default()
                };
                (input, pos, size)
            };
            let mut draw = viewport.viewport_ui_cb;
            let output = ctx.run(input, |ctx| draw(ctx));
            let mut text = Vec::new();
            for clipped in &output.shapes {
                painted_text(&clipped.shape, &mut text);
            }
            shared.borrow_mut().shown.insert(
                title,
                Shown {
                    id,
                    pos,
                    size,
                    text,
                },
            );
        });
        let mut windows = Self {
            h,
            os,
            commands: Vec::new(),
        };
        windows.idle(3);
        windows
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        self.os.borrow_mut().shown.clear();
        let info = ViewportInfo {
            monitor_size: Some(MONITOR),
            focused: Some(self.os.borrow().focused.is_none()),
            ..ViewportInfo::default()
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(W, H))),
            viewports: std::iter::once((ViewportId::ROOT, info)).collect(),
            events,
            ..RawInput::default()
        };
        let app = &mut self.h.app;
        let output = self.h.ctx.run(input, |ctx| app.ui(ctx));
        self.commands = output
            .viewport_output
            .iter()
            .flat_map(|(id, out)| out.commands.iter().map(|c| (*id, c.clone())))
            .collect();
    }

    pub fn idle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(Vec::new());
        }
    }

    pub fn open(&mut self, id: PanelId) {
        self.h.app.set_panel_placement(id, PanelPlacement::Window);
        match id {
            PanelId::ScriptConsole => self.h.app.open_script_console(),
            _ => self.h.app.open_panel(id),
        }
        self.idle(5);
    }

    pub fn titles(&self) -> Vec<String> {
        self.os.borrow().shown.keys().cloned().collect()
    }

    pub fn shown(&self, title: &str) -> Result<Shown, String> {
        let os = self.os.borrow();
        os.shown
            .get(title)
            .cloned()
            .ok_or_else(|| format!("no window `{title}` among {:?}", os.shown.keys()))
    }

    pub fn says(&self, title: &str, part: &str) -> Result<bool, String> {
        Ok(self.shown(title)?.text.iter().any(|t| t.contains(part)))
    }

    pub fn send(&mut self, title: &str, events: Vec<Event>) {
        self.os.borrow_mut().events.insert(title.to_owned(), events);
        self.frame(Vec::new());
    }

    pub fn key(&mut self, title: &str, key: Key, modifiers: Modifiers) {
        self.send(title, vec![key_event(key, modifiers)]);
        self.idle(2);
    }

    pub fn control(&self, window: &str, id: &str) -> Result<Rect, String> {
        // A document's own window is recorded under its key.
        let own = PanelId::ALL
            .into_iter()
            .filter(|&kind| spec(kind).pinnable && spec(kind).id_prefix == window)
            .find_map(|kind| {
                let panels = self.h.app.pinned_panels();
                let own = panels.iter().find(|p| !p.is_copy() && p.kind() == kind)?;
                Some(format!("pinned.{}", own.key()))
            });
        self.h
            .app
            .last_layout
            .windows
            .get(own.as_deref().unwrap_or(window))
            .and_then(|layout| layout.control_rects.get(id))
            .copied()
            .ok_or_else(|| format!("missing control `{id}` in window `{window}`"))
    }

    /// Click the control `id` of the window titled `title`, whose layout is `window`.
    pub fn click(&mut self, title: &str, window: &str, id: &str) -> Result<(), String> {
        let pos = self.control(window, id)?.center();
        self.send(title, vec![Event::PointerMoved(pos)]);
        self.idle(2);
        self.send(title, button(pos, true));
        self.send(title, button(pos, false));
        self.idle(5);
        Ok(())
    }

    /// Drag inside a window over several frames.
    pub fn drag(&mut self, title: &str, from: Pos2, to: Pos2) {
        self.send(title, vec![Event::PointerMoved(from)]);
        self.send(title, button(from, true));
        // Small steps: a cursor is caught within 10 points of where the drag starts.
        for step in 1..=80_u8 {
            let pos = from.lerp(to, f32::from(step) / 80.0);
            self.send(title, vec![Event::PointerMoved(pos)]);
        }
        self.send(title, button(to, false));
        self.idle(2);
    }
}

pub fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

pub fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}
