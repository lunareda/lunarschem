// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the documents that have an OS window of their own (schematic windows).
//!
//! Each is an egui immediate viewport, like a panel window
//! ([`windows_ui`](super::windows_ui)): its closure runs during the main
//! window's frame, with the window's document and canvas tools lent to the live
//! fields by [`FerroSchemUi::with_canvas_window`].
//!
//! A window holds a slim bar (the document, Save, Undo, Redo and Back to Main
//! Window), the canvas with its ribbon and bottom toolbar, and the document's
//! messages. Closing it puts the document back in the main window; nothing is
//! closed or lost.

use egui::{
    Align, Event, Layout, RichText, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId,
};

use crate::app::FerroSchemUi;
use crate::app::canvas_windows::{CANVAS_WINDOW_MIN, CANVAS_WINDOW_SIZE};
use crate::app::types::{ShellLayoutSnapshot, primary_mod_label, shift_mod_label};
use crate::components::panel::DockSides;
use crate::shell::{show_bottom_nav_pill, show_floating_ribbon};
use crate::style::icons::{IconId, icon_button, icon_label_button};
use crate::style::theme::UiTheme;

/// Draw every schematic window. Call once a frame, after the main window: a
/// window that is not drawn in a frame is closed by egui.
pub(crate) fn show_canvas_windows(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
) {
    let focused = ui_state.focused_canvas_window.take();
    for tab_id in ui_state.canvas_window_tabs() {
        show_one(ui_state, ctx, theme, tab_id);
    }
    // The main window was drawn on the old answer.
    if ui_state.focused_canvas_window != focused {
        ctx.request_repaint();
    }
}

fn show_one(ui_state: &mut FerroSchemUi, ctx: &egui::Context, theme: &UiTheme, tab_id: u64) {
    let Some(window) = ui_state
        .canvas_windows
        .iter_mut()
        .find(|w| w.tab_id == tab_id)
    else {
        return;
    };
    let opening = window
        .opening
        .opening(CANVAS_WINDOW_SIZE, CANVAS_WINDOW_MIN);
    let focus = std::mem::take(&mut window.focus);
    let viewport = ViewportId::from_hash_of(("ferroschem_canvas", tab_id));
    if focus {
        ctx.send_viewport_cmd_to(viewport, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(viewport, ViewportCommand::Focus);
    }

    let mut builder = ViewportBuilder::default()
        .with_title(format!("{} - FerroSchem", window_title(ui_state, tab_id)))
        .with_min_inner_size(CANVAS_WINDOW_MIN);
    if let Some(size) = opening.size {
        builder = builder.with_inner_size(size);
    }
    if let Some(pos) = opening.pos {
        builder = builder.with_position(pos);
    }

    // egui may run a second pass without the input, so a close asked for in
    // the first one is kept here.
    let mut close = false;
    let info = ctx.show_viewport_immediate(viewport, builder, |ctx, class| {
        (class != ViewportClass::Embedded).then(|| draw(ui_state, ctx, theme, tab_id, &mut close))
    });
    let Some(info) = info else {
        // No window after all: the document goes back to the main window.
        ui_state.panels.refuse_os_windows();
        ui_state.return_tab_to_main(tab_id);
        ctx.request_repaint();
        return;
    };
    if let Some(window) = ui_state
        .canvas_windows
        .iter_mut()
        .find(|w| w.tab_id == tab_id)
    {
        window.geometry = window.geometry.observed(&info);
    }
    if close {
        ui_state.return_tab_to_main(tab_id);
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        ctx.request_repaint();
    }
}

/// The document's file name, with `*` while it has unsaved changes.
fn window_title(ui_state: &FerroSchemUi, tab_id: u64) -> String {
    ui_state
        .tab_summaries()
        .into_iter()
        .find(|tab| tab.id == tab_id)
        .map_or_else(String::new, |tab| {
            if tab.dirty {
                format!("{}*", tab.file_title)
            } else {
                tab.file_title
            }
        })
}

/// Runs inside the window: `ctx` answers for it here.
fn draw(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    tab_id: u64,
    close: &mut bool,
) -> egui::ViewportInfo {
    let info = ctx.input(|i| i.viewport().clone());
    // The main window shows the tab's unsaved mark, and was drawn before this
    // input was seen.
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
    *close |= info.close_requested();
    let focused = info.focused == Some(true);
    let drawn = ui_state.with_canvas_window(tab_id, |ui_state| {
        *close |= ui_state.handle_canvas_window_keys(ctx);
        ui_state.sync_from_revision();
        let mut layout = ShellLayoutSnapshot::default();
        *close |= show_window_bar(ui_state, ctx, theme, &mut layout);
        let (canvas, indexed) = ui_state.show_canvas(ctx, DockSides::default(), &mut layout);
        show_floating_ribbon(ui_state, ctx, theme, canvas, &mut layout);
        show_bottom_nav_pill(ui_state, ctx, theme, canvas, &mut layout);
        ui_state.show_canvas_window_toasts(ctx, theme, canvas, &mut layout);
        ui_state.fit_canvas(ctx, &mut layout, canvas, &indexed, 0.0, 0.0);
        ui_state.last_layout = layout;
    });
    if drawn.is_none() {
        // Its document is gone; the window closes with the next frame.
        *close = true;
    }
    if focused {
        ui_state.focused_canvas_window = Some(tab_id);
    }
    info
}

/// The bar at the top of the window. Returns whether Back to Main Window was
/// pressed.
fn show_window_bar(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> bool {
    let mod_key = primary_mod_label();
    let shift_mod = shift_mod_label();
    let height = ui_state.typography.metrics().top_bar_height;
    let mut back = false;
    egui::TopBottomPanel::top("canvas_window_bar")
        .exact_height(height)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let dirty = ui_state.is_active_dirty();
                let title = ui_state
                    .tab_summaries()
                    .into_iter()
                    .find(|t| t.active)
                    .map_or_else(String::new, |tab| {
                        if dirty {
                            format!("{}*", tab.title)
                        } else {
                            tab.title
                        }
                    });
                ui.label(RichText::new(title).strong().color(theme.text_primary));
                ui.separator();

                let save = icon_button(
                    ui,
                    IconId::Save,
                    &format!("Save [{mod_key}S]"),
                    theme.text_primary,
                    true,
                );
                if save.clicked() {
                    ui_state.request_save();
                }
                layout.register_rect("window.save", save.rect);

                let can_undo = ui_state.session.is_enabled("edit.undo");
                let undo = icon_button(
                    ui,
                    IconId::Undo,
                    &format!("Undo [{mod_key}Z]"),
                    theme.text_primary,
                    can_undo,
                );
                if undo.clicked() {
                    let _ = ui_state.undo();
                }
                layout.register_rect("window.undo", undo.rect);

                let can_redo = ui_state.session.is_enabled("edit.redo");
                let redo = icon_button(
                    ui,
                    IconId::Redo,
                    &format!("Redo [{shift_mod}Z]"),
                    theme.text_primary,
                    can_redo,
                );
                if redo.clicked() {
                    let _ = ui_state.redo();
                }
                layout.register_rect("window.redo", redo.rect);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let response = icon_label_button(
                        ui,
                        IconId::WindowFloat,
                        "Back to Main Window",
                        false,
                        theme.text_primary,
                    )
                    .on_hover_text(format!(
                        "Show this document in the main window again [{mod_key}W]"
                    ));
                    back = response.clicked();
                    layout.register_rect("window.back_to_main", response.rect);
                });
            });
        });
    back
}
