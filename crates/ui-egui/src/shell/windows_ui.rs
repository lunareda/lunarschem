// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the panels that have an OS window of their own.
//!
//! Each is an egui *immediate* viewport: `show_viewport_immediate` runs a plain
//! closure during the main window's frame, so it can borrow [`FerroSchemUi`]
//! directly. Inside the closure the same `egui::Context` answers for the new
//! window: its input, screen size, focus, popups and widget rectangles.

use egui::{Event, Vec2, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId};

use crate::app::escape::popup_drawn;
use crate::app::types::{AppView, ShellLayoutSnapshot};
use crate::app::{FerroSchemUi, show_error_toast};
use crate::components::menu::take_menu_open;
use crate::components::panel::{
    FloatingId, InstanceTitle, PanelEvent, PanelId, PanelPlacement, WindowGeometry, font_scale,
    show_window_panel, spec,
};
use crate::shell::panels_ui::{drawn, panel_content, record_rect, release_hidden_console_focus};
use crate::style::theme::UiTheme;

/// Room the panel frame takes around the body.
const FRAME_MARGINS: Vec2 = Vec2::new(22.0, 22.0);

/// The panel a window is for.
struct Target {
    kind: PanelId,
    /// `Some` for a pinned panel.
    title: Option<InstanceTitle>,
    geometry: WindowGeometry,
    default_size: Vec2,
}

/// One frame of a window.
struct Frame {
    close: bool,
    event: Option<PanelEvent>,
    info: egui::ViewportInfo,
    layout: ShellLayoutSnapshot,
}

/// Draw every panel window. Call once a frame, after the main window: a window
/// that is not drawn in a frame is closed by egui.
pub(crate) fn show_panel_windows(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
) {
    let focus = ui_state.panels.take_focus_requests();
    let focused = ui_state.focused_window.take();
    let has_schematic = ui_state.has_schematic();
    let windows: Vec<FloatingId> = PanelId::ALL
        .into_iter()
        .filter(|&id| ui_state.panels.in_window(id) && ui_state.panels.is_shown(id, has_schematic))
        .map(FloatingId::Main)
        .chain(
            ui_state
                .pinned_panels()
                .iter()
                .map(|panel| panel.key())
                .filter(|&key| ui_state.pinned_in_window(key))
                .map(FloatingId::Pinned),
        )
        .collect();
    ui_state.open_windows.retain(|id, _| windows.contains(id));
    ui_state.minimized_windows.retain(|id| windows.contains(id));
    ui_state.popup_windows.retain(|id| windows.contains(id));
    for id in windows {
        let asked = focus.contains(&id);
        show_one(ui_state, ctx, theme, id, asked);
    }
    // The main window was drawn on the old answer.
    if ui_state.focused_window != focused {
        ctx.request_repaint();
    }
}

/// `None` if the panel has gone, for example closed by another window's body.
fn target(ui_state: &FerroSchemUi, id: FloatingId) -> Option<Target> {
    match id {
        FloatingId::Main(kind) => {
            let state = ui_state.panels.get(kind);
            state.open.then(|| Target {
                kind,
                title: None,
                geometry: state.window,
                default_size: state.floating_size.unwrap_or(spec(kind).default_size),
            })
        }
        FloatingId::Pinned(key) => {
            let panel = ui_state.pinned_panels().iter().find(|p| p.key() == key)?;
            Some(Target {
                kind: panel.kind(),
                title: Some(ui_state.pinned_title(panel.kind(), panel.tab_id(), panel.is_copy())),
                geometry: panel.state.window,
                default_size: panel
                    .state
                    .floating_size
                    .unwrap_or(spec(panel.kind()).default_size),
            })
        }
    }
}

fn show_one(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    id: FloatingId,
    asked: bool,
) {
    let Some(target) = target(ui_state, id) else {
        return;
    };
    let kind = target.kind;
    // Moved here part-way through this frame: it waits for the next one.
    let was_drawn = match id {
        FloatingId::Main(_) => true,
        FloatingId::Pinned(key) => {
            ui_state.document_window(kind) == Some(key) && !ui_state.open_windows.contains_key(&id)
        }
    };
    if was_drawn && drawn(&ui_state.last_layout, kind) {
        ctx.request_repaint();
        return;
    }
    let viewport = ViewportId::from_hash_of(("ferroschem_panel", id));
    // The minimum height grows with the UI font, as when floating.
    let min_size = spec(kind).min_size * Vec2::new(1.0, font_scale(ctx)) + FRAME_MARGINS;
    let title = target.title.as_ref().map_or_else(
        || spec(kind).short_title.to_owned(),
        |title| title.text.clone(),
    );

    // The builder keeps the geometry the window was created with: eframe sends
    // a command for each value that changes, which would fight the user.
    let exists = ui_state.open_windows.contains_key(&id);
    let opening = *ui_state
        .open_windows
        .entry(id)
        .or_insert_with(|| target.geometry.opening(target.default_size, min_size));
    if exists && asked {
        ctx.send_viewport_cmd_to(viewport, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(viewport, ViewportCommand::Focus);
    }
    let mut builder = ViewportBuilder::default()
        .with_title(format!("{title} - FerroSchem"))
        .with_min_inner_size(min_size);
    if let Some(size) = opening.size {
        builder = builder.with_inner_size(size);
    }
    if let Some(pos) = opening.pos {
        builder = builder.with_position(pos);
    }

    // egui may run a second pass without the input, so what the first one was
    // asked to do is kept here.
    let (mut close, mut event) = (false, None);
    let frame = ctx.show_viewport_immediate(viewport, builder, |ctx, class| {
        (class != ViewportClass::Embedded).then(|| {
            let frame = draw(ui_state, ctx, theme, id, &target);
            close |= frame.close;
            event = event.or(frame.event);
            frame
        })
    });
    let Some(frame) = frame else {
        // No window after all: float the panel instead.
        ui_state.panels.refuse_os_windows();
        ctx.request_repaint();
        return;
    };

    if frame.info.minimized == Some(true) {
        ui_state.minimized_windows.insert(id);
    } else if ui_state.minimized_windows.remove(&id)
        && let FloatingId::Pinned(key) = id
    {
        // Back on screen: what was probed meanwhile has been seen.
        ui_state.mark_probes_seen(key);
        ctx.request_repaint();
    }
    let key = match id {
        FloatingId::Main(kind) => {
            ui_state.panels.get_mut(kind).window = target.geometry.observed(&frame.info);
            spec(kind).id_prefix.to_owned()
        }
        FloatingId::Pinned(key) => {
            ui_state.observe_window(key, &frame.info);
            format!("pinned.{key}")
        }
    };
    ui_state.last_layout.windows.insert(key, frame.layout);

    let event = if close {
        Some(PanelEvent::Close)
    } else {
        event
    };
    let Some(event) = event else {
        return;
    };
    match (id, event) {
        (FloatingId::Main(kind), event) => ui_state.handle_panel_event(kind, event),
        (FloatingId::Pinned(key), PanelEvent::Close) => {
            ui_state.close_pinned(key);
        }
        (FloatingId::Pinned(key), PanelEvent::Place(placement)) => {
            ui_state.set_pinned_placement(key, placement);
        }
        (FloatingId::Pinned(key), PanelEvent::Pin) => {
            // A refusal is shown by the error toast.
            let _ = ui_state.with_pinned(key, |ui_state| ui_state.pin_panel(kind));
        }
        (FloatingId::Pinned(_), _) => {}
    }
    // Moved back: show the main window, where the panel now is.
    if matches!(event, PanelEvent::Place(placement) if placement != PanelPlacement::Window) {
        ui_state.view = AppView::Workspace;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
    }
    release_hidden_console_focus(ui_state);
    ctx.request_repaint();
}

/// Runs inside the window: `ctx` answers for it here.
fn draw(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    id: FloatingId,
    target: &Target,
) -> Frame {
    let info = ctx.input(|i| i.viewport().clone());
    // The main window was drawn before this input was seen.
    let acted = ctx.input(|i| {
        i.events.iter().any(|event| {
            matches!(
                event,
                Event::Key { pressed: true, .. }
                    | Event::PointerButton { pressed: false, .. }
                    | Event::Text(_)
                    | Event::Paste(_)
            )
        })
    });
    if acted {
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    // Keys act on the active document, so before any other is borrowed.
    let close = ui_state.handle_window_keys(ctx, id) || info.close_requested();
    ui_state.sync_from_revision();
    // Enter goes to the dialog of the viewer in this window.
    ui_state.front_dialog = Some(id);

    let mut layout = ShellLayoutSnapshot::default();
    let event = match id {
        FloatingId::Main(_) => body(ui_state, ctx, theme, target, &mut layout),
        FloatingId::Pinned(key) => ui_state
            .with_pinned(key, |ui_state| {
                body(ui_state, ctx, theme, target, &mut layout)
            })
            .flatten(),
    };
    if info.focused == Some(true) {
        ui_state.focused_window = Some(id);
        // After the body, so that what it just reported is seen at once.
        let bounds = ctx.screen_rect();
        show_error_toast(ui_state, ctx, theme, bounds, &mut layout);
    }
    let menu = take_menu_open(ctx);
    if menu || popup_drawn(ctx) {
        ui_state.popup_windows.insert(id);
    } else {
        ui_state.popup_windows.remove(&id);
    }
    Frame {
        close,
        event,
        info,
        layout,
    }
}

fn body(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    target: &Target,
    layout: &mut ShellLayoutSnapshot,
) -> Option<PanelEvent> {
    let kind = target.kind;
    let (shown, content) = panel_content(kind, ui_state.has_schematic());
    let (event, rect) = show_window_panel(
        ui_state,
        ctx,
        theme,
        &shown,
        content,
        target.title.as_ref(),
        layout,
    );
    record_rect(layout, kind, Some(rect));
    event
}
