// SPDX-License-Identifier: GPL-3.0-or-later
//! The tab shown instead of the document: a layout, a waveform file or a source, or a panel's full tab.

use egui::Rect;

use crate::app::LunarSchemUi;
use crate::app::file_tabs::FileTab;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::panel::spec::{SOURCE_FILE, WAVEFORM_FILE};
use crate::components::panel::{
    DockTab, PanelEvent, PanelId, PanelPlacement, show_beside_panel, show_full_panel,
    show_page_panel, spec,
};
use crate::digital::editor;
use crate::shell::panels_ui::{panel_content, record_rect, view};
use crate::style::theme::UiTheme;

/// Draw the file or panel tab in front, in the space the docks leave. Returns that space.
pub(crate) fn show_covering_tab(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> Rect {
    let bounds = ctx.available_rect();
    if let Some(id) = ui_state.active_file_tab().map(FileTab::id) {
        ui_state.with_side(false, |ui_state| {
            show_file_tab(ui_state, ctx, theme, id, false, layout);
        });
    } else if let Some(id) = ui_state.active_panel_tab() {
        show_panel_tab(ui_state, ctx, theme, id, layout);
    }
    bounds
}

/// Draw the tab beside the one in front, or beside the schematic, on the right.
pub(crate) fn show_beside_tab(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if let Some(id) = ui_state.beside() {
        ui_state.with_side(true, |ui_state| {
            show_file_tab(ui_state, ctx, theme, id, true, layout);
        });
    }
}

/// Keep the end of a phone page above an on-screen keyboard.
fn keep_clear_of_keyboard(ui_state: &LunarSchemUi, ctx: &egui::Context) {
    let inset = ui_state.keyboard_inset;
    if inset > 0.0 {
        egui::TopBottomPanel::bottom("phone_keyboard_room")
            .exact_height(inset)
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show(ctx, |_| {});
    }
}

/// Draw file `id` with the panel that shows its kind.
fn show_file_tab(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    id: u64,
    beside: bool,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(tab) = ui_state.file_tab(id) else {
        return;
    };
    let panel = tab.panel();
    let title = ui_state.file_tab_title(tab);
    let tab = match panel {
        PanelId::Digital => DockTab {
            spec: &SOURCE_FILE,
            view: &editor::VIEW,
        },
        PanelId::Waveforms => DockTab {
            spec: &WAVEFORM_FILE,
            view: view(panel),
        },
        _ => DockTab {
            spec: spec(panel),
            view: view(panel),
        },
    };
    let phone = ui_state.panels.phone();
    if phone {
        keep_clear_of_keyboard(ui_state, ctx);
    }
    let mut draw = |ui_state: &mut LunarSchemUi| {
        if phone {
            let output = show_page_panel(ui_state, ctx, theme, &tab, Some(&title), layout);
            (output.rect, output.event, output.back)
        } else {
            let show = if beside {
                show_beside_panel
            } else {
                show_full_panel
            };
            let output = show(ui_state, ctx, theme, &tab, Some(&title), layout);
            (output.rect, output.event, false)
        }
    };
    let (rect, event, back) = if panel == PanelId::Waveforms {
        match ui_state.with_wave_file(id, draw) {
            Some(drawn) => drawn,
            None => return,
        }
    } else {
        draw(ui_state)
    };
    if beside && let Some(state) = &mut ui_state.beside {
        state.rect = rect;
    }
    // The Digital panel can be beside a source, in a place of its own.
    if panel == PanelId::Digital {
        layout.panel_rects.insert(SOURCE_FILE.id_prefix, rect);
    } else {
        record_rect(layout, panel, Some(rect));
    }
    match event.map(|(_, event)| event) {
        Some(PanelEvent::Close) => ui_state.request_close_file_tab(id),
        Some(PanelEvent::Place(place)) if place != PanelPlacement::FullTab => {
            ui_state.change_panels(|panels| {
                panels.show_documents();
                panels.set_placement(panel, place);
                panels.open(panel);
            });
        }
        _ if back => ui_state.show_document_view(),
        _ => {}
    }
}

fn show_panel_tab(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    id: PanelId,
    layout: &mut ShellLayoutSnapshot,
) {
    // A document's tab stays, to be closed, when the document is a symbol.
    let tab = DockTab {
        spec: spec(id),
        view: panel_content(id, ui_state.has_schematic()).1,
    };
    if ui_state.panels.phone() {
        keep_clear_of_keyboard(ui_state, ctx);
        let output = show_page_panel(ui_state, ctx, theme, &tab, None, layout);
        record_rect(layout, id, Some(output.rect));
        if let Some((id, event)) = output.event {
            ui_state.handle_panel_event(id, event);
        } else if output.back {
            ui_state.show_document_view();
        }
        return;
    }
    let output = show_full_panel(ui_state, ctx, theme, &tab, None, layout);
    record_rect(layout, id, Some(output.rect));
    if let Some((id, event)) = output.event {
        ui_state.handle_panel_event(id, event);
    }
}
