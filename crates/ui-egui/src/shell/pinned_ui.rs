// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the pinned panels, each for its own document.

use egui::{Rect, Vec2};

use crate::app::FerroSchemUi;
use crate::app::pinned::cascade_step;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::panel::{
    FloatingId, PanelEnv, PanelEvent, PanelOutput, PanelPlacement, show_floating_panel, spec,
};
use crate::shell::panels_ui::panel_content;
use crate::style::theme::UiTheme;

/// Draw every pinned panel; `canvas` bounds the windows.
pub(crate) fn show_pinned(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    // A body may close documents, and with them panels, while this runs.
    let keys: Vec<u64> = ui_state.pinned_panels().iter().map(|p| p.key()).collect();
    for key in keys {
        show_one(ui_state, ctx, theme, canvas, key, layout);
    }
}

/// Over the middle of the canvas, for a copy of a panel that was not floating.
fn over_middle(canvas: Rect, size: Vec2, slot: usize) -> egui::Pos2 {
    canvas.center() - size / 2.0 + cascade_step(slot) - cascade_step(0)
}

fn show_one(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas: Rect,
    key: u64,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(panel) = ui_state.pinned_panels().iter().find(|p| p.key() == key) else {
        return;
    };
    if !ui_state.is_pinned_floating(key) {
        return;
    }
    let (kind, tab_id, slot) = (panel.kind(), panel.tab_id(), panel.slot);
    let mut state = panel.state;
    // Without OS windows a window panel is drawn floating.
    state.placement = PanelPlacement::Floating;
    let mut instance = panel.instance();
    instance.title = Some(ui_state.pinned_title(kind, tab_id, true));
    let size = state.floating_size.unwrap_or(spec(kind).default_size);
    state
        .floating_pos
        .get_or_insert_with(|| over_middle(canvas, size.min(canvas.size()), slot));
    // Its controls are recorded apart, so that the fields of `layout` keep
    // describing the main panels.
    let mut own = ShellLayoutSnapshot::default();
    let output: Option<PanelOutput> = ui_state.with_pinned(key, |ui_state| {
        let env = PanelEnv::new(canvas, layout, ui_state.has_schematic()).with_edge_tabs(
            ctx,
            &ui_state.panels,
            ui_state.last_layout.nav_pill_rect,
        );
        let (mut shown, content) = panel_content(kind, ui_state.has_schematic());
        // The fallback body must be drawn without the schematic it stands for.
        shown.requires_schematic &= ui_state.has_schematic();
        show_floating_panel(
            ui_state, ctx, theme, &shown, &instance, &state, &env, &mut own, content,
        )
    });
    let Some(output) = output else {
        return;
    };
    let prefix = format!("pinned.{key}");
    if let Some(rect) = output.rect {
        layout.register_rect(format!("{prefix}.window"), rect);
    }
    for id in own.registered_controls {
        layout.register(format!("{prefix}.{id}"));
    }
    for (id, rect) in own.control_rects {
        layout.register_rect(format!("{prefix}.{id}"), rect);
    }

    if let Some(panel) = ui_state.pinned.iter_mut().find(|p| p.key() == key) {
        panel.state.floating_pos = output.floating_pos;
        panel.state.floating_size = output.floating_size;
        panel.state.collapsed_pos = output.collapsed_pos;
    }
    if output.pressed {
        ui_state.panels.raise(FloatingId::Pinned(key));
    }
    match output.event {
        Some(PanelEvent::Close) => {
            ui_state.close_pinned(key);
            ctx.request_repaint();
        }
        Some(PanelEvent::Collapse) => {
            ui_state.set_pinned_collapsed(key, true);
        }
        Some(PanelEvent::Expand) => {
            ui_state.set_pinned_collapsed(key, false);
        }
        Some(PanelEvent::Place(placement)) => {
            ui_state.set_pinned_placement(key, placement);
            ctx.request_repaint();
        }
        Some(PanelEvent::Activate | PanelEvent::Pin) | None => {}
    }
}
