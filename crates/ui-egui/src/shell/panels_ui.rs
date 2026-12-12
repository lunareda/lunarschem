// SPDX-License-Identifier: GPL-3.0-or-later
//! Connects the panel components to the features they show.
//!
//! Every change of panel layout goes through [`FerroSchemUi::change_panels`],
//! which runs the side effects that follow from it.

use egui::Rect;

use crate::app::FerroSchemUi;
use crate::app::types::{ShellLayoutSnapshot, WaveformViewMode};
use crate::assistant;
use crate::checks;
use crate::components::panel::{
    DockSide, DockSides, DockTab, PanelEnv, PanelEvent, PanelId, PanelLayout, PanelPlacement,
    PanelView, show_dock, show_floating_panel, show_full_panel, spec,
};
use crate::netlist;
use crate::script;
use crate::sim;
use crate::style::theme::UiTheme;
use crate::waveform;

const fn view(id: PanelId) -> &'static PanelView<FerroSchemUi> {
    match id {
        PanelId::ScriptConsole => &script::console_ui::VIEW,
        PanelId::Netlist => &netlist::preview::VIEW,
        PanelId::Waveforms => &waveform::viewer::VIEW,
        PanelId::Erc => &checks::erc::VIEW,
        PanelId::FindReplace => &checks::find_replace::VIEW,
        PanelId::SimSetup => &sim::panel::VIEW,
        PanelId::Assistant => &assistant::panel::VIEW,
    }
}

const fn dock_tab(id: PanelId) -> DockTab<FerroSchemUi> {
    DockTab {
        spec: spec(id),
        view: view(id),
    }
}

fn record_rect(layout: &mut ShellLayoutSnapshot, id: PanelId, rect: Option<Rect>) {
    let Some(rect) = rect else {
        return;
    };
    let spec = spec(id);
    layout.panel_rects.insert(spec.id_prefix, rect);
    if let Some(alias) = spec.window_alias {
        layout.register_rect(alias, rect);
    }
    match id {
        PanelId::ScriptConsole => layout.script_console_rect = Some(rect),
        PanelId::Netlist => layout.netlist_preview_rect = Some(rect),
        PanelId::Waveforms => layout.waveform_rect = Some(rect),
        PanelId::SimSetup => layout.sim_drawer_rect = Some(rect),
        PanelId::Assistant => layout.assistant_panel_rect = Some(rect),
        PanelId::Erc | PanelId::FindReplace => {}
    }
}

impl FerroSchemUi {
    pub(crate) fn has_schematic(&self) -> bool {
        self.session.document.as_schematic().is_some()
    }

    /// Apply a layout change and everything that follows from it.
    pub(crate) fn change_panels(&mut self, change: impl FnOnce(&mut PanelLayout)) {
        let previous = self.waveform_mode();
        let had_assistant = self.panels.assistant.open;
        change(&mut self.panels);
        // With AI features off the Assistant does not exist, however it was asked for.
        if !self.show_ai_features {
            self.panels.close(PanelId::Assistant);
        } else if !had_assistant && self.panels.assistant.open {
            self.ensure_assistant_secret_requested();
        }
        let next = self.waveform_mode();
        if next != previous {
            self.waveform_ui.enter_mode(previous, next);
        }
        self.sync_dock_inspector();
    }

    /// Open, expand and bring a panel to the front.
    pub fn open_panel(&mut self, id: PanelId) {
        self.change_panels(|panels| panels.open(id));
    }

    pub fn close_panel(&mut self, id: PanelId) {
        self.change_panels(|panels| panels.close(id));
    }

    pub fn set_panel_open(&mut self, id: PanelId, open: bool) {
        if open {
            self.open_panel(id);
        } else {
            self.close_panel(id);
        }
    }

    /// Switch a panel between its floating window and its collapsed title card.
    pub fn set_panel_collapsed(&mut self, id: PanelId, collapsed: bool) {
        if self.panels.get(id).collapsed == collapsed {
            return;
        }
        let event = if collapsed {
            PanelEvent::Collapse
        } else {
            PanelEvent::Expand
        };
        self.handle_panel_event(id, event);
    }

    /// Close a panel that is on screen, otherwise open it and bring it there.
    pub fn toggle_panel(&mut self, id: PanelId) {
        if self.panels.is_shown(id, self.has_schematic()) {
            self.close_panel(id);
        } else if id == PanelId::Netlist {
            self.open_netlist_preview(self.netlist_preview.format);
        } else {
            self.open_panel(id);
        }
    }

    /// Move a panel without opening or closing it.
    pub fn set_panel_placement(&mut self, id: PanelId, placement: PanelPlacement) {
        self.change_panels(|panels| panels.set_placement(id, placement));
    }

    /// Carry out what the user asked for in a panel header or tab.
    pub(crate) fn handle_panel_event(&mut self, id: PanelId, event: PanelEvent) {
        self.change_panels(|panels| panels.apply_event(id, event));
        if id == PanelId::ScriptConsole {
            match event {
                PanelEvent::Expand | PanelEvent::Activate | PanelEvent::Place(_) => {
                    self.script_console.focus_editor_pending = true;
                }
                PanelEvent::Close | PanelEvent::Collapse => {
                    self.script_console.editor_has_focus = false;
                }
            }
        }
    }

    /// Room the Assistant takes from fit-to-view: only while it floats where it
    /// was first put.
    pub(crate) fn assistant_inset(&self, layout: &ShellLayoutSnapshot) -> f32 {
        let state = self.panels.assistant;
        let in_place = state.placement == PanelPlacement::Floating
            && state.floating_pos.is_none()
            && !state.collapsed;
        layout
            .assistant_panel_rect
            .filter(|_| in_place)
            .map_or(0.0, |r| r.width() + 12.0)
    }

    /// The panel shown instead of the document, if any.
    pub(crate) fn active_panel_tab(&self) -> Option<PanelId> {
        self.panels.active_tab(self.has_schematic())
    }

    /// How the Waveform Viewer is shown right now.
    #[must_use]
    pub fn waveform_mode(&self) -> WaveformViewMode {
        let state = self.panels.waveforms;
        if !state.open
            || (state.placement == PanelPlacement::FullTab
                && self.active_panel_tab() != Some(PanelId::Waveforms))
        {
            return WaveformViewMode::Closed;
        }
        WaveformViewMode::from_placement(Some(state.placement))
    }

    /// Show the Waveform Viewer in `mode`, or close it.
    pub fn set_waveform_mode(&mut self, mode: WaveformViewMode) {
        self.change_panels(|panels| match mode.placement() {
            None => panels.close(PanelId::Waveforms),
            Some(placement) => {
                panels.set_placement(PanelId::Waveforms, placement);
                panels.open(PanelId::Waveforms);
            }
        });
    }

    /// `Shift+W`: between the Waveforms tab and the document.
    pub(crate) fn toggle_waveform_tab(&mut self) {
        if self.waveform_mode() == WaveformViewMode::FullPage {
            self.change_panels(PanelLayout::show_documents);
        } else {
            self.set_waveform_mode(WaveformViewMode::FullPage);
        }
    }

    /// Whether the Waveform Viewer is on screen. [`Self::waveform_mode`] only
    /// says where it is placed: a dock may be covered by another dock tab.
    pub(crate) fn waveforms_shown(&self) -> bool {
        self.panels
            .is_shown(PanelId::Waveforms, self.has_schematic())
    }

    /// Put the viewer on screen, where it last was, to show new results. Another
    /// panel's full tab is not left; the viewer is readied behind it instead.
    pub(crate) fn open_waveforms_for_results(&mut self) {
        if self.waveforms_shown() {
            // A collapsed card stays as the user left it.
            if self.panels.waveforms.collapsed {
                self.announce_results();
            }
            return;
        }
        if self.active_panel_tab().is_some() {
            self.change_panels(|panels| panels.open_in_background(PanelId::Waveforms));
            self.announce_results();
            return;
        }
        self.change_panels(|panels| {
            if panels.waveforms.placement == PanelPlacement::FullTab {
                panels.set_placement(PanelId::Waveforms, panels.waveforms.last_windowed);
            }
            panels.open(PanelId::Waveforms);
        });
    }

    fn announce_results(&mut self) {
        self.waveform_ui.announce_results();
    }

    /// Leave a panel tab, before showing something only the document view draws.
    pub(crate) fn show_document_view(&mut self) {
        self.change_panels(PanelLayout::show_documents);
    }

    /// The user's own choice to collapse or expand the Inspector.
    pub fn set_inspector_collapsed(&mut self, collapsed: bool) {
        self.inspector_collapsed = collapsed;
        match &mut self.inspector_dock {
            Some(dock) if dock.on_screen => dock.choice = Some(collapsed),
            Some(dock) => {
                dock.before = collapsed;
                dock.choice = None;
            }
            None => {}
        }
    }

    /// Collapse the Inspector while the right dock is on screen and restore it
    /// afterwards. A choice the user made while docked wins over both.
    pub(crate) fn sync_dock_inspector(&mut self) {
        let occupied = |has_schematic| {
            self.panels
                .docked(DockSide::Right, has_schematic)
                .next()
                .is_some()
        };
        // A dock hidden behind a symbol is still in use, just not on screen.
        let in_use = occupied(true);
        let on_screen = occupied(self.has_schematic());
        let Some(mut dock) = self.inspector_dock else {
            if in_use {
                self.inspector_dock = Some(InspectorDock {
                    before: self.inspector_collapsed,
                    choice: None,
                    on_screen,
                });
                self.inspector_collapsed |= on_screen;
            }
            return;
        };
        if !in_use {
            self.inspector_collapsed = dock.choice.unwrap_or(dock.before);
            self.inspector_dock = None;
        } else if dock.on_screen != on_screen {
            dock.on_screen = on_screen;
            let otherwise = on_screen || dock.before;
            self.inspector_collapsed = dock.choice.unwrap_or(otherwise);
            self.inspector_dock = Some(dock);
        }
    }
}

/// What the Inspector should be while, and after, the right dock is in use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct InspectorDock {
    /// The state to return to.
    before: bool,
    /// The user's toggle while the dock was on screen.
    choice: Option<bool>,
    on_screen: bool,
}

/// A panel moved part-way through a frame has already been drawn; drawing it
/// again would put the same widgets in two places, so it waits a frame.
fn drawn(layout: &ShellLayoutSnapshot, id: PanelId) -> bool {
    layout.panel_rects.contains_key(spec(id).id_prefix)
}

/// Draw the right and bottom docks. Call before the central canvas.
pub(crate) fn show_docks(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> DockSides {
    let mut sides = DockSides::default();
    // The dock drawn first spans the window; a narrow window gives that to the
    // bottom one, whose header needs the width.
    let order = if ctx.screen_rect().width() < 900.0 {
        [DockSide::Bottom, DockSide::Right]
    } else {
        [DockSide::Right, DockSide::Bottom]
    };
    for side in order {
        let has_schematic = ui_state.has_schematic();
        let Some(active) = ui_state.panels.active(side, has_schematic) else {
            continue;
        };
        if drawn(layout, active) {
            ctx.request_repaint();
            continue;
        }
        let tabs: Vec<_> = ui_state
            .panels
            .docked(side, has_schematic)
            .map(dock_tab)
            .collect();
        let Some(output) = show_dock(ui_state, ctx, theme, side, &tabs, active, layout) else {
            continue;
        };
        match side {
            DockSide::Right => sides.right = true,
            DockSide::Bottom => sides.bottom = true,
        }
        record_rect(layout, active, Some(output.rect));
        if let Some((id, event)) = output.event {
            ui_state.handle_panel_event(id, event);
        }
    }
    release_hidden_console_focus(ui_state);
    sides
}

/// Bring the floating window used last to the front.
///
/// Only that one is raised: egui keeps the order of the others, which earlier
/// calls and presses already set.
pub(crate) fn restack_floating(ui_state: &mut FerroSchemUi, ctx: &egui::Context) {
    // Overlays stay on top; the request is kept until they are gone.
    if ui_state.command_palette_open
        || ui_state.component_picker.open
        || !ui_state.panels.take_restack()
    {
        return;
    }
    let has_schematic = ui_state.has_schematic();
    let front = ui_state.panels.stacking().rev().find(|&id| {
        ui_state.panels.get(id).placement == PanelPlacement::Floating
            && ui_state.panels.is_shown(id, has_schematic)
    });
    let Some(front) = front else {
        return;
    };
    let spec = spec(front);
    let window = if ui_state.panels.get(front).collapsed {
        spec.collapsed_window_id
    } else {
        spec.window_id
    };
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new(window));
    if ctx.memory(|m| m.areas().visible_last_frame(&layer)) {
        ctx.move_to_top(layer);
    } else {
        // A window drawn for the first time can only be raised next frame.
        ui_state.panels.request_restack();
        ctx.request_repaint();
    }
}

/// Draw `id` if it is floating; `canvas` bounds the window.
pub(crate) fn show_floating(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    id: PanelId,
    canvas: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let state = *ui_state.panels.get(id);
    if state.placement != PanelPlacement::Floating {
        return;
    }
    if drawn(layout, id) {
        ctx.request_repaint();
        return;
    }
    let env = PanelEnv::new(canvas, layout, ui_state.has_schematic());
    let output = show_floating_panel(
        ui_state,
        ctx,
        theme,
        spec(id),
        &state,
        &env,
        layout,
        view(id),
    );
    ui_state.panels.apply_geometry(id, &output);
    record_rect(layout, id, output.rect);
    if let Some(event) = output.event {
        ui_state.handle_panel_event(id, event);
    }
    release_hidden_console_focus(ui_state);
}

/// Draw the panel that replaces the document view, returning the space it took.
pub(crate) fn show_panel_tab(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    id: PanelId,
    layout: &mut ShellLayoutSnapshot,
) -> Rect {
    let bounds = ctx.available_rect();
    let output = show_full_panel(ui_state, ctx, theme, &dock_tab(id), layout);
    record_rect(layout, id, Some(output.rect));
    if let Some((id, event)) = output.event {
        ui_state.handle_panel_event(id, event);
    }
    bounds
}

fn release_hidden_console_focus(ui_state: &mut FerroSchemUi) {
    if !ui_state
        .panels
        .is_expanded(PanelId::ScriptConsole, ui_state.has_schematic())
    {
        ui_state.script_console.editor_has_focus = false;
    }
}
