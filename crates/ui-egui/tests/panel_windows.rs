// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless tests for panels in their own OS window.
//!
//! A stand-in immediate-viewport renderer runs each window with input of its
//! own, as `eframe` does.

mod dock_support;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dock_support::{H, Harness, RAW, W};
use egui::{
    Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2, ViewportCommand,
    ViewportEvent, ViewportId, ViewportInfo,
};
use ferroschem_ui_egui::components::panel::spec;
use ferroschem_ui_egui::{
    AppView, FerroSchemUi, PanelId, PanelPlacement, PlatformRequest, SimDelivery, WaveformViewMode,
};

const SHEET: &str = "(ferroschem_sch (version 1))\n";
const MONITOR: Vec2 = Vec2::new(2560.0, 1440.0);

/// Windows of the sample that the harness starts with.
const NETLIST: &str = "Netlist Preview - rc_lowpass.sch - FerroSchem";
const WAVES: &str = "Waveforms - rc_lowpass.sch - FerroSchem";
const CONSOLE: &str = "Script Console - FerroSchem";

/// What the stand-in renderer was asked for in the last frame.
#[derive(Debug, Clone)]
struct Shown {
    id: ViewportId,
    pos: Option<Pos2>,
    size: Vec2,
    text: Vec<String>,
}

#[derive(Default)]
struct Os {
    /// Windows drawn in the last frame, by title.
    shown: BTreeMap<String, Shown>,
    /// Input waiting for a window.
    events: BTreeMap<String, Vec<Event>>,
    closing: BTreeSet<String>,
    /// Where the user moved and resized a window to.
    moved: BTreeMap<String, Rect>,
    minimized: BTreeSet<String>,
    /// The window with keyboard focus; `None` for the main window.
    focused: Option<String>,
}

struct Windows {
    h: Harness,
    os: Rc<RefCell<Os>>,
    /// Commands sent to windows in the last frame.
    commands: Vec<(ViewportId, ViewportCommand)>,
}

fn painted_text(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
        egui::Shape::Vec(v) => v.iter().for_each(|s| painted_text(s, out)),
        _ => {}
    }
}

impl Windows {
    fn new() -> Self {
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

    fn frame(&mut self, events: Vec<Event>) {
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

    fn idle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(Vec::new());
        }
    }

    fn open(&mut self, id: PanelId) {
        self.h.app.set_panel_placement(id, PanelPlacement::Window);
        match id {
            PanelId::ScriptConsole => self.h.app.open_script_console(),
            _ => self.h.app.open_panel(id),
        }
        self.idle(5);
    }

    fn titles(&self) -> Vec<String> {
        self.os.borrow().shown.keys().cloned().collect()
    }

    fn shown(&self, title: &str) -> Result<Shown, String> {
        let os = self.os.borrow();
        os.shown
            .get(title)
            .cloned()
            .ok_or_else(|| format!("no window `{title}` among {:?}", os.shown.keys()))
    }

    fn says(&self, title: &str, part: &str) -> Result<bool, String> {
        Ok(self.shown(title)?.text.iter().any(|t| t.contains(part)))
    }

    fn send(&mut self, title: &str, events: Vec<Event>) {
        self.os.borrow_mut().events.insert(title.to_owned(), events);
        self.frame(Vec::new());
    }

    fn key(&mut self, title: &str, key: Key, modifiers: Modifiers) {
        self.send(title, vec![key_event(key, modifiers)]);
        self.idle(2);
    }

    fn control(&self, window: &str, id: &str) -> Result<Rect, String> {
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
    fn click(&mut self, title: &str, window: &str, id: &str) -> Result<(), String> {
        let pos = self.control(window, id)?.center();
        self.send(title, vec![Event::PointerMoved(pos)]);
        self.idle(2);
        self.send(title, button(pos, true));
        self.send(title, button(pos, false));
        self.idle(5);
        Ok(())
    }

    /// Drag inside a window over several frames.
    fn drag(&mut self, title: &str, from: Pos2, to: Pos2) {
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

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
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

fn copy_key(w: &Windows) -> Result<u64, String> {
    let panels = w.h.app.pinned_panels();
    let copy = panels.iter().find(|p| p.is_copy()).ok_or("no copy")?;
    Ok(copy.key())
}

fn open_b(w: &mut Windows) -> Result<u64, String> {
    let id = w.h.app.open_document_in_new_tab("b.fsch", SHEET, None)?;
    w.idle(5);
    Ok(id)
}

fn wires(app: &FerroSchemUi) -> usize {
    app.session
        .document
        .as_schematic()
        .map_or(0, |s| s.wires.len())
}

#[test]
fn two_windows_show_two_documents() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    let a_key =
        w.h.app
            .document_window(PanelId::Netlist)
            .ok_or("no window")?;
    let b = open_b(&mut w)?;
    w.h.app.open_panel(PanelId::Netlist);
    w.idle(5);
    let b_key =
        w.h.app
            .document_window(PanelId::Netlist)
            .ok_or("no window")?;
    assert_ne!(a_key, b_key);
    assert_eq!(w.h.app.active_tab_id(), b);

    let b_title = "Netlist Preview - b.fsch - FerroSchem";
    assert_eq!(w.titles(), [b_title, NETLIST]);
    assert_ne!(w.shown(NETLIST)?.id, w.shown(b_title)?.id);
    assert!(w.says(b_title, "b.fsch")?);
    assert!(!w.says(NETLIST, "b.fsch")?);
    assert!(w.says(NETLIST, "R1")?);
    // Window rectangles are kept apart from the main layout.
    assert!(w.h.app.last_layout.netlist_preview_rect.is_none());
    assert!(!w.h.has("netlist_preview.format.spice"));
    for key in [a_key, b_key] {
        w.control(&format!("pinned.{key}"), "netlist_preview.format.spice")?;
    }
    for title in [NETLIST, b_title] {
        assert!(!w.says(title, "use of")?, "id clash in {title}");
    }

    // A change in one window stays there.
    w.click(
        NETLIST,
        &format!("pinned.{a_key}"),
        "netlist_preview.format.vhdl",
    )?;
    assert_eq!(w.h.app.netlist_preview.format.label(), "SPICE");
    Ok(())
}

#[test]
fn closing_a_window_closes_the_panel_and_keeps_its_geometry() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    assert_eq!(w.shown(NETLIST)?.pos, None, "the OS places a new window");

    let moved = Rect::from_min_size(Pos2::new(300.0, 220.0), Vec2::new(700.0, 500.0));
    w.os.borrow_mut().moved.insert(NETLIST.to_owned(), moved);
    w.idle(3);
    // What it was created with never changes while it is open.
    assert_eq!(w.shown(NETLIST)?.pos, None);

    w.os.borrow_mut().closing.insert(NETLIST.to_owned());
    w.idle(3);
    assert!(!w.h.app.panel_open_here(PanelId::Netlist));
    assert!(w.titles().is_empty());
    assert_eq!(w.h.app.panels.netlist.placement, PanelPlacement::Window);

    w.h.app.toggle_panel(PanelId::Netlist);
    w.idle(3);
    let again = w.shown(NETLIST)?;
    assert_eq!((again.pos, again.size), (Some(moved.min), moved.size()));

    // A second monitor, left of the main one: outside the size known here.
    let second = Rect::from_min_size(Pos2::new(-1800.0, 100.0), Vec2::new(700.0, 500.0));
    w.os.borrow_mut().moved.insert(NETLIST.to_owned(), second);
    w.idle(3);
    w.h.app.close_panel(PanelId::Netlist);
    w.idle(2);
    w.os.borrow_mut().moved.clear();
    w.h.app.toggle_panel(PanelId::Netlist);
    w.idle(3);
    assert_eq!(w.shown(NETLIST)?.pos, Some(second.min));

    // Sending it to a window anew is the way back: the OS places it.
    w.h.app
        .set_panel_placement(PanelId::Netlist, PanelPlacement::Floating);
    w.idle(3);
    w.h.app
        .set_panel_placement(PanelId::Netlist, PanelPlacement::Window);
    w.idle(1);
    assert_eq!(w.shown(NETLIST)?.pos, None);
    assert_eq!(w.shown(NETLIST)?.size, second.size());

    // A minimized or degenerate window is not remembered.
    let tiny = Rect::from_min_size(Pos2::new(-32000.0, -32000.0), Vec2::ZERO);
    let before = w.h.app.panels.netlist.window;
    w.os.borrow_mut().moved.insert(NETLIST.to_owned(), tiny);
    w.idle(3);
    assert_eq!(w.h.app.panels.netlist.window, before);
    Ok(())
}

#[test]
fn asking_for_an_open_window_brings_it_to_the_front() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    let id = w.shown(NETLIST)?.id;
    assert!(w.commands.is_empty(), "{:?}", w.commands);

    w.h.app.toggle_panel(PanelId::Netlist);
    w.frame(Vec::new());
    assert!(w.h.app.panel_open_here(PanelId::Netlist));
    assert!(w.commands.contains(&(id, ViewportCommand::Focus)));
    w.frame(Vec::new());
    assert!(!w.commands.contains(&(id, ViewportCommand::Focus)));

    w.open(PanelId::ScriptConsole);
    w.h.app.toggle_script_console();
    w.idle(2);
    assert!(w.h.app.panels.script_console.open);
    Ok(())
}

#[test]
fn close_shortcut_in_a_window_closes_only_the_window() -> Result<(), String> {
    let mut w = Windows::new();
    open_b(&mut w)?;
    w.open(PanelId::Netlist);
    w.key(
        "Netlist Preview - b.fsch - FerroSchem",
        Key::W,
        Modifiers::COMMAND,
    );
    assert!(!w.h.app.panel_open_here(PanelId::Netlist));
    assert_eq!(w.h.app.tab_count(), 2);

    // The main window's own shortcut closes its document, and its window too.
    w.open(PanelId::Netlist);
    w.frame(vec![key_event(Key::W, Modifiers::COMMAND)]);
    w.idle(2);
    assert_eq!(w.h.app.tab_count(), 1);
    assert!(w.titles().is_empty());
    Ok(())
}

#[test]
fn escape_closes_a_dialog_but_never_a_window() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.open(PanelId::Waveforms);
    w.click(WAVES, "waveform", "waveform.add_expr")?;
    assert!(w.h.app.waveform_ui.axis_dialog.is_some());
    w.control("waveform", "waveform.dialog")?;

    // A press in the main window is not for this dialog.
    w.frame(vec![key_event(Key::Escape, Modifiers::NONE)]);
    w.idle(2);
    assert!(w.h.app.waveform_ui.axis_dialog.is_some());

    w.key(WAVES, Key::Escape, Modifiers::NONE);
    assert!(w.h.app.waveform_ui.axis_dialog.is_none());
    w.key(WAVES, Key::Escape, Modifiers::NONE);
    assert!(w.h.app.panel_open_here(PanelId::Waveforms));
    assert!(w.shown(WAVES).is_ok());
    Ok(())
}

#[test]
fn a_window_has_document_keys_but_no_canvas_keys() -> Result<(), String> {
    let mut w = Windows::new();
    let before = wires(&w.h.app);
    w.h.app
        .session
        .execute(
            "sch.wire.add",
            &serde_json::json!({"a": [0, 0], "b": [40, 0]}),
        )
        .map_err(|e| e.to_string())?;
    w.open(PanelId::Netlist);
    assert_eq!(wires(&w.h.app), before + 1);

    w.h.app.clear_selection();
    let tool = w.h.app.active_tool;
    w.key(NETLIST, Key::W, Modifiers::NONE);
    w.key(NETLIST, Key::A, Modifiers::COMMAND);
    w.key(NETLIST, Key::Delete, Modifiers::NONE);
    assert_eq!(w.h.app.active_tool, tool);
    assert!(w.h.app.session.selection.is_empty());

    w.key(NETLIST, Key::Z, Modifiers::COMMAND);
    assert_eq!(wires(&w.h.app), before);
    w.key(NETLIST, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(wires(&w.h.app), before + 1);

    w.h.app.drain_platform_requests();
    w.key(NETLIST, Key::S, Modifiers::COMMAND);
    let requests = w.h.app.drain_platform_requests();
    assert!(
        matches!(
            requests.as_slice(),
            [PlatformRequest::SaveFile { .. } | PlatformRequest::SaveFileAsDialog { .. }]
        ),
        "{requests:?}"
    );
    Ok(())
}

#[test]
fn the_script_console_runs_and_edits_in_its_window() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::ScriptConsole);
    w.click(CONSOLE, "script_console", "script_console.editor")?;
    let draft = w.h.app.script_console.lua_draft.clone();
    w.send(CONSOLE, vec![Event::Text("-- x".to_owned())]);
    w.idle(2);
    assert_ne!(w.h.app.script_console.lua_draft, draft);
    w.key(CONSOLE, Key::Enter, Modifiers::COMMAND);
    assert_eq!(w.h.app.script_console.log.len(), 1);
    Ok(())
}

#[test]
fn a_window_whose_document_becomes_a_symbol_says_so() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    // Another tab in front changes nothing.
    w.h.app.open_new_symbol_tab();
    w.idle(5);
    assert!(w.says(NETLIST, "R1")?);

    assert!(w.h.app.switch_tab(0));
    w.h.app
        .session
        .execute("doc.new", &serde_json::json!({ "kind": "symbol" }))
        .map_err(|e| e.to_string())?;
    w.idle(5);
    let title = w.titles().first().cloned().ok_or("the window closed")?;
    assert!(w.says(&title, "No schematic is active")?);
    w.control("netlist_preview", "panel.no_schematic")?;
    assert!(w.control("netlist_preview", "netlist_preview.pin").is_err());
    Ok(())
}

#[test]
fn windows_stay_on_home_and_over_a_full_tab() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    w.h.app
        .set_panel_placement(PanelId::Erc, PanelPlacement::FullTab);
    w.h.app.open_panel(PanelId::Erc);
    w.idle(3);
    assert!(w.shown(NETLIST).is_ok());
    w.h.app.view = AppView::Home;
    w.idle(3);
    assert!(w.shown(NETLIST).is_ok());
    Ok(())
}

#[test]
fn pinning_from_a_window_opens_a_window_and_both_can_float() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    w.click(NETLIST, "netlist_preview", "netlist_preview.pin")?;
    let key = copy_key(&w)?;
    assert_eq!(w.titles().len(), 2);

    let window = format!("pinned.{key}");
    let title = NETLIST.replace(".sch", ".sch (copy)");
    w.click(&title, &window, "netlist_preview.placement.float")?;
    assert_eq!(w.titles(), [NETLIST]);
    assert!(w.h.has(&format!("{window}.netlist_preview.title")));
    // And back again from the floating copy.
    w.h.click(&format!("{window}.netlist_preview.placement.window"))?;
    w.idle(3);
    assert_eq!(w.titles().len(), 2);

    w.h.app.close_pinned(key);
    w.idle(3);
    w.click(
        NETLIST,
        "netlist_preview",
        "netlist_preview.placement.float",
    )?;
    assert_eq!(w.h.app.panels.netlist.placement, PanelPlacement::Floating);
    assert!(w.h.app.last_layout.netlist_preview_rect.is_some());
    assert!(w.titles().is_empty());
    Ok(())
}

#[test]
fn without_os_windows_a_window_panel_floats() -> Result<(), String> {
    let mut h = Harness::new();
    h.open(PanelId::Netlist, PanelPlacement::Window);
    assert!(h.rect(PanelId::Netlist).is_some());
    h.control("netlist_preview.placement.float")?;
    assert!(h.control("netlist_preview.placement.window").is_err());
    assert!(h.app.last_layout.windows.is_empty());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.panels.netlist.open);

    // A host that offers windows and then embeds them.
    let mut h = Harness::new();
    h.ctx.set_embed_viewports(false);
    h.idle(2);
    h.open(PanelId::Netlist, PanelPlacement::Window);
    assert!(h.rect(PanelId::Netlist).is_some());
    assert!(!h.app.panels.os_windows());
    Ok(())
}

#[test]
fn waveforms_zoom_and_cursors_work_in_a_window() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.open(PanelId::Waveforms);
    assert_eq!(w.h.app.waveform_mode(), WaveformViewMode::Window);
    w.h.app.waveform_ui.cursors_enabled = true;
    w.idle(3);
    let plot = w.control("waveform", "waveform.plot")?;

    let at = |x: f32| Pos2::new(plot.left() + plot.width() * x, plot.center().y);
    w.send(WAVES, vec![Event::PointerMoved(at(0.3))]);
    w.send(WAVES, button(at(0.3), true));
    w.send(WAVES, button(at(0.3), false));
    w.idle(2);
    let before = (w.h.app.waveform_ui.cursor_a, w.h.app.waveform_ui.cursor_b);
    w.drag(WAVES, at(0.3), at(0.6));
    let after = (w.h.app.waveform_ui.cursor_a, w.h.app.waveform_ui.cursor_b);
    assert_ne!(before, after);

    assert_eq!(w.h.app.waveform_ui.x_range, None);
    w.send(
        WAVES,
        vec![
            Event::PointerMoved(at(0.5)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, 60.0),
                modifiers: Modifiers::NONE,
            },
        ],
    );
    w.idle(5);
    assert!(w.h.app.waveform_ui.x_range.is_some());
    Ok(())
}

#[test]
fn a_background_result_reaches_a_window_and_nothing_repaints_when_idle() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Waveforms);
    assert!(w.says(WAVES, "No data")? || w.control("waveform", "waveform.plot").is_err());
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.idle(1);
    w.control("waveform", "waveform.plot")?;

    w.open(PanelId::Netlist);
    w.h.app.pin_panel(PanelId::Netlist)?;
    open_b(&mut w)?;
    w.idle(60);
    assert_eq!(w.titles().len(), 3);
    for id in w.titles() {
        let id = w.shown(&id)?.id;
        assert!(!w.h.ctx.has_requested_repaint_for(&id), "{id:?}");
    }
    assert!(!w.h.ctx.has_requested_repaint());
    assert!(w.commands.is_empty(), "{:?}", w.commands);
    Ok(())
}

#[test]
fn closing_a_document_closes_its_windows() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    w.h.app.pin_panel(PanelId::Netlist)?;
    open_b(&mut w)?;
    w.h.app.open_panel(PanelId::Netlist);
    w.idle(5);
    assert_eq!(w.titles().len(), 3);
    let _ = w.h.app.request_close_tab(0);
    w.idle(5);
    assert_eq!(w.titles(), ["Netlist Preview - b.fsch - FerroSchem"]);
    Ok(())
}

#[test]
fn shift_w_brings_a_waveform_window_forward_and_leaves_it_there() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Waveforms);
    let id = w.shown(WAVES)?.id;
    w.frame(vec![key_event(Key::W, Modifiers::SHIFT)]);
    assert_eq!(w.h.app.panels.waveforms.placement, PanelPlacement::Window);
    assert!(w.commands.contains(&(id, ViewportCommand::Focus)));
    w.idle(1);
    assert!(w.shown(WAVES).is_ok());
    Ok(())
}

#[test]
fn plot_keys_work_in_main_and_pinned_waveform_windows() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.open(PanelId::Waveforms);
    w.h.app.pin_panel(PanelId::Waveforms)?;
    w.idle(5);
    let pinned = w
        .titles()
        .into_iter()
        .find(|t| t != WAVES)
        .ok_or("no pinned window")?;

    for title in [WAVES, pinned.as_str()] {
        let key = title.to_owned();
        let layout = if title == WAVES {
            "waveform".to_owned()
        } else {
            format!("pinned.{}", copy_key(&w)?)
        };
        let plot = w.control(&layout, "waveform.plot")?;
        let zoomed = |w: &mut Windows| {
            w.send(
                &key,
                vec![
                    Event::PointerMoved(plot.center()),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, 60.0),
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            w.idle(10);
        };
        zoomed(&mut w);
        // The wheel zoom is only undone by Backspace if it is in the history.
        w.drag(
            title,
            plot.center() - Vec2::new(60.0, 30.0),
            plot.center() + Vec2::new(60.0, 30.0),
        );
        let boxed = x_range(&w, title)?;
        assert!(boxed.is_some(), "{title}");
        w.key(title, Key::Backspace, Modifiers::NONE);
        assert_ne!(x_range(&w, title)?, boxed, "{title}");
        w.key(title, Key::F, Modifiers::NONE);
        assert_eq!(x_range(&w, title)?, None, "{title}");
    }
    Ok(())
}

/// The zoom of the viewer in the window `title`, read back through its frame.
fn x_range(w: &Windows, title: &str) -> Result<Option<(f64, f64)>, String> {
    if title == WAVES {
        return Ok(w.h.app.waveform_ui.x_range);
    }
    let panels = w.h.app.pinned_panels();
    let panel = panels.iter().find(|p| p.is_copy()).ok_or("no copy")?;
    let viewer = panel.waveforms().ok_or("not a viewer")?;
    Ok(viewer.x_range)
}

#[test]
fn an_error_shows_in_the_focused_window_and_is_dismissed_once() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    w.os.borrow_mut().focused = Some(NETLIST.to_owned());
    w.idle(3);
    w.h.app.last_command_error = Some("boom".to_owned());
    w.idle(3);
    assert!(w.says(NETLIST, "boom")?);
    assert!(w.h.app.last_layout.error_toast_rect.is_none());

    w.click(NETLIST, "netlist_preview", "toast.error.close")?;
    assert_eq!(w.h.app.last_command_error, None);
    assert!(!w.says(NETLIST, "boom")?);
    assert!(w.h.app.last_layout.error_toast_rect.is_none());

    // With the main window in use, it shows there and not in the panel window.
    w.os.borrow_mut().focused = None;
    w.h.app.last_command_error = Some("again".to_owned());
    w.idle(3);
    assert!(w.h.app.last_layout.error_toast_rect.is_some());
    assert!(!w.says(NETLIST, "again")?);
    Ok(())
}

fn plotted(app: &FerroSchemUi, net: &str) -> bool {
    let expr = format!("v({net})");
    app.waveform_ui
        .panes
        .iter()
        .flat_map(|pane| &pane.traces)
        .any(|trace| trace.expr.eq_ignore_ascii_case(&expr))
}

#[test]
fn a_probe_of_a_minimized_window_only_adds_and_leaves_it_minimized() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.open(PanelId::Waveforms);
    w.os.borrow_mut().minimized.insert(WAVES.to_owned());
    w.idle(3);

    for unread in [1, 2] {
        w.h.app.probe_net("vin", false);
        w.frame(Vec::new());
        assert!(plotted(&w.h.app, "vin"), "probe {unread}");
        assert_eq!(w.h.app.waveform_ui.unread_probes, unread);
        assert!(w.commands.is_empty(), "{:?}", w.commands);
    }
    assert!(
        w.h.app
            .last_layout
            .control_rects
            .contains_key("toast.probe")
    );
    assert!(w.shown(WAVES).is_ok(), "the window was closed");

    // New results are announced, again without bringing the window back.
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.frame(Vec::new());
    assert!(w.commands.is_empty(), "{:?}", w.commands);
    let toast =
        w.h.app
            .waveform_ui
            .probe_toast
            .as_ref()
            .map(|t| t.0.clone());
    assert_eq!(toast.as_deref(), Some("Waveform results are ready"));

    w.os.borrow_mut().minimized.clear();
    w.idle(3);
    assert_eq!(w.h.app.waveform_ui.unread_probes, 0);
    Ok(())
}

#[test]
fn a_probe_of_an_open_window_toggles_and_says_so_in_the_main_window() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.open(PanelId::Waveforms);
    let was = plotted(&w.h.app, "vin");
    for present in [!was, was] {
        w.h.app.probe_net("vin", false);
        w.frame(Vec::new());
        assert_eq!(plotted(&w.h.app, "vin"), present);
        let said =
            w.h.app
                .waveform_ui
                .probe_toast
                .as_ref()
                .map(|t| t.0.clone());
        let verb = if present { "Added" } else { "Removed" };
        assert!(
            said.as_deref().is_some_and(|s| s.starts_with(verb)),
            "{said:?}"
        );
        assert!(
            w.h.app
                .last_layout
                .control_rects
                .contains_key("toast.probe")
        );
        assert!(w.commands.is_empty(), "{:?}", w.commands);
    }
    Ok(())
}

#[test]
fn escape_closes_a_menu_before_the_dialog_under_it() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app.deliver_raw_import("test.raw", RAW);
    w.open(PanelId::Waveforms);
    w.click(WAVES, "waveform", "waveform.add_expr")?;
    let dialog = w.control("waveform", "waveform.dialog")?;
    let plot = w.control("waveform", "waveform.plot")?;
    let at = plot.left_top() + Vec2::new(70.0, 20.0);
    assert!(!dialog.contains(at), "{dialog:?} covers {at:?}");

    w.send(WAVES, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        w.send(
            WAVES,
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    w.idle(3);
    assert!(w.h.app.waveform_ui.axis_dialog.is_some());
    assert!(
        w.says(WAVES, "Autoscale")? || w.says(WAVES, "Fit")?,
        "{:?}",
        w.shown(WAVES)?.text
    );

    w.key(WAVES, Key::Escape, Modifiers::NONE);
    assert!(w.h.app.waveform_ui.axis_dialog.is_some());
    w.key(WAVES, Key::Escape, Modifiers::NONE);
    assert!(w.h.app.waveform_ui.axis_dialog.is_none());
    Ok(())
}

#[test]
fn results_are_announced_unless_the_waveform_window_has_focus() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Waveforms);
    // As on macOS: not reported as minimized, whatever it is.
    for focused in [false, true] {
        w.os.borrow_mut().focused = focused.then(|| WAVES.to_owned());
        w.idle(3);
        w.h.app.waveform_ui.probe_toast = None;
        w.h.app.deliver_raw_import("test.raw", RAW);
        let said =
            w.h.app
                .waveform_ui
                .probe_toast
                .as_ref()
                .map(|t| t.0.clone());
        let expected = (!focused).then_some("Waveform results are ready");
        assert_eq!(said.as_deref(), expected, "focused={focused}");
        w.frame(Vec::new());
        assert!(w.commands.is_empty(), "{:?}", w.commands);
    }
    Ok(())
}

const B_WAVES: &str = "Waveforms - b.fsch - FerroSchem";

/// Run the active document's simulation and deliver `RAW` to it.
fn simulate(w: &mut Windows) -> Result<(), String> {
    w.h.app.trigger_run_sim();
    let (run, tab) =
        w.h.app
            .drain_platform_requests()
            .into_iter()
            .find_map(|request| match request {
                PlatformRequest::RunSimulation { run_id, tab_id, .. } => Some((run_id, tab_id)),
                _ => None,
            })
            .ok_or("no run")?;
    let outcome = Ok(SimDelivery {
        raw_bytes: RAW.to_vec(),
        log: String::new(),
        simulator_version: None,
        duration_ms: None,
    });
    w.h.app.deliver_sim_result(run, tab, outcome);
    w.idle(5);
    Ok(())
}

#[test]
fn each_simulated_document_gets_a_window_that_stays_with_it() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app
        .set_panel_placement(PanelId::Waveforms, PanelPlacement::Window);
    let a = w.h.app.active_tab_id();
    simulate(&mut w)?;
    assert_eq!(w.titles(), [WAVES]);
    let a_text = w.shown(WAVES)?.text;

    open_b(&mut w)?;
    assert_eq!(w.titles(), [WAVES], "b has not been simulated");
    assert_eq!(w.shown(WAVES)?.text, a_text);
    assert_eq!(w.h.app.waveform_mode(), WaveformViewMode::Closed);

    simulate(&mut w)?;
    assert_eq!(w.titles(), [B_WAVES, WAVES]);
    assert_eq!(w.h.app.waveform_mode(), WaveformViewMode::Window);
    for title in [WAVES, B_WAVES] {
        assert!(!w.says(title, "No simulation")?, "{title}");
    }

    // Back to a: nothing changes, and a probe lands in a's window only.
    assert!(w.h.app.switch_tab(0));
    w.idle(5);
    assert_eq!(w.titles(), [B_WAVES, WAVES]);
    let b_text = w.shown(B_WAVES)?.text;
    let was = plotted(&w.h.app, "vin");
    w.h.app.probe_net("vin", false);
    w.idle(5);
    assert_ne!(plotted(&w.h.app, "vin"), was);
    assert_eq!(w.shown(B_WAVES)?.text, b_text);
    assert_eq!(w.h.app.active_tab_id(), a);

    // Off closes only the window of the document in front.
    w.h.app.set_waveform_mode(WaveformViewMode::Closed);
    w.idle(5);
    assert_eq!(w.titles(), [B_WAVES]);
    Ok(())
}

#[test]
fn a_second_documents_window_takes_the_size_beside_the_first() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    let moved = Rect::from_min_size(Pos2::new(300.0, 220.0), Vec2::new(700.0, 500.0));
    w.os.borrow_mut().moved.insert(NETLIST.to_owned(), moved);
    w.idle(3);
    open_b(&mut w)?;
    w.h.app.open_panel(PanelId::Netlist);
    w.idle(5);
    let b = w.shown("Netlist Preview - b.fsch - FerroSchem")?;
    assert_eq!(b.size, moved.size());
    assert_eq!(b.pos, Some(moved.min + Vec2::splat(40.0)));
    Ok(())
}

#[test]
fn a_dock_button_in_a_window_shows_that_document_docked() -> Result<(), String> {
    let mut w = Windows::new();
    let a = w.h.app.active_tab_id();
    w.open(PanelId::Netlist);
    open_b(&mut w)?;
    w.h.app.open_panel(PanelId::Netlist);
    w.idle(5);
    let key = w.h.app.pinned_panels()[0].key();
    w.click(
        NETLIST,
        &format!("pinned.{key}"),
        "netlist_preview.placement.right",
    )?;
    assert_eq!(w.h.app.active_tab_id(), a);
    assert_eq!(w.h.app.panels.netlist.placement, PanelPlacement::DockRight);
    assert!(w.h.app.last_layout.netlist_preview_rect.is_some());
    // The other document's window stays.
    assert_eq!(w.titles(), ["Netlist Preview - b.fsch - FerroSchem"]);
    Ok(())
}

#[test]
fn a_window_a_tab_and_a_dock_for_three_documents() -> Result<(), String> {
    let mut w = Windows::new();
    w.open(PanelId::Netlist);
    open_b(&mut w)?;
    w.h.app
        .set_panel_placement(PanelId::Netlist, PanelPlacement::FullTab);
    w.h.app.open_panel(PanelId::Netlist);
    let c = w.h.app.open_document_in_new_tab("c.fsch", SHEET, None)?;
    w.h.app
        .set_panel_placement(PanelId::Netlist, PanelPlacement::DockRight);
    w.h.app.open_panel(PanelId::Netlist);
    w.idle(5);
    let places: Vec<Option<PanelPlacement>> = [0, 1, 2]
        .into_iter()
        .map(|index| {
            w.h.app.switch_tab(index);
            w.idle(3);
            w.h.app.document_placement(PanelId::Netlist)
        })
        .collect();
    assert_eq!(
        places,
        [
            Some(PanelPlacement::Window),
            Some(PanelPlacement::FullTab),
            None
        ]
    );
    assert_eq!(w.h.app.active_tab_id(), c);
    assert!(w.h.app.last_layout.netlist_preview_rect.is_some());
    assert_eq!(w.titles(), [NETLIST]);
    Ok(())
}

#[test]
fn undo_in_a_copys_window_updates_the_docked_netlist() -> Result<(), String> {
    let mut w = Windows::new();
    w.h.app
        .set_panel_placement(PanelId::Netlist, PanelPlacement::DockRight);
    w.h.app.toggle_panel(PanelId::Netlist);
    w.idle(5);
    let full = w.h.app.netlist_preview.text.clone();
    assert!(full.is_some());
    w.h.app.select_all();
    w.h.app.delete_selection()?;
    w.idle(5);
    assert_ne!(w.h.app.netlist_preview.text, full);
    let key = w.h.app.pin_panel(PanelId::Netlist)?;
    assert!(w.h.app.set_pinned_placement(key, PanelPlacement::Window));
    w.idle(5);
    let title = w.titles().first().cloned().ok_or("no window")?;
    w.key(&title, Key::Z, Modifiers::COMMAND);
    assert_eq!(w.h.app.netlist_preview.text, full);
    Ok(())
}
