// SPDX-License-Identifier: GPL-3.0-or-later
//! Connects the panel components to the features they show.
//!
//! Every change of panel layout goes through [`FerroSchemUi::change_panels`],
//! which runs the side effects that follow from it.

use egui::{Rect, RichText};

use crate::app::FerroSchemUi;
use crate::app::document_panels::document_bound;
use crate::app::file_tabs::FileTab;
use crate::app::notices::RESULTS_READY;
use crate::app::types::{ShellLayoutSnapshot, WaveformViewMode};
use crate::assistant;
use crate::checks;
use crate::components::panel::spec::WAVEFORM_FILE;
use crate::components::panel::{
    Dock, DockSide, DockSides, DockTab, FloatingId, PanelEnv, PanelEvent, PanelId, PanelInstance,
    PanelLayout, PanelPlacement, PanelSpec, PanelView, min_side_width, show_dock,
    show_floating_panel, show_full_panel, show_page_panel, spec,
};
use crate::components::toast::Severity;
use crate::digital;
use crate::inspector;
use crate::layout_checks;
use crate::library;
use crate::netlist;
use crate::script;
use crate::sim;
use crate::style::theme::UiTheme;
use crate::waveform;

/// What a panel shows while its document has no schematic for it to work on.
const NO_SCHEMATIC: PanelView<FerroSchemUi> = PanelView {
    caption: |_| String::new(),
    document: |_| String::new(),
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body: |_, ui, frame| {
        let text = RichText::new("No schematic is active").color(frame.theme.text_muted);
        let label = ui.label(text);
        frame.layout.register_rect("panel.no_schematic", label.rect);
    },
};

/// The spec and content to draw `kind` with, for a panel that stays on screen
/// when there is no schematic.
pub(super) fn panel_content(
    kind: PanelId,
    has_schematic: bool,
) -> (PanelSpec, &'static PanelView<FerroSchemUi>) {
    let shown = *spec(kind);
    if has_schematic || !shown.requires_schematic {
        (shown, view(kind))
    } else {
        let pinnable = false;
        (PanelSpec { pinnable, ..shown }, &NO_SCHEMATIC)
    }
}

pub(super) const fn view(id: PanelId) -> &'static PanelView<FerroSchemUi> {
    match id {
        PanelId::Browser => &library::browser::VIEW,
        PanelId::Inspector => &inspector::VIEW,
        PanelId::ScriptConsole => &script::console_ui::VIEW,
        PanelId::Netlist => &netlist::preview::VIEW,
        PanelId::Waveforms => &waveform::viewer::VIEW,
        PanelId::Erc => &checks::erc::VIEW,
        PanelId::FindReplace => &checks::find_replace::VIEW,
        PanelId::SimSetup => &sim::panel::VIEW,
        PanelId::Assistant => &assistant::panel::VIEW,
        PanelId::Digital => &digital::panel::VIEW,
        PanelId::LayoutChecks => &layout_checks::panel::VIEW,
        PanelId::Layout => &layout_checks::viewer::VIEW,
        PanelId::Workspace => &crate::workspace::panel::VIEW,
        PanelId::History => &crate::history::VIEW,
    }
}

const fn dock_tab(id: PanelId) -> DockTab<FerroSchemUi> {
    DockTab {
        spec: spec(id),
        view: view(id),
    }
}

pub(super) fn record_rect(layout: &mut ShellLayoutSnapshot, id: PanelId, rect: Option<Rect>) {
    let Some(rect) = rect else {
        return;
    };
    let spec = spec(id);
    layout.panel_rects.insert(spec.id_prefix, rect);
    if let Some(alias) = spec.window_alias {
        layout.register_rect(alias, rect);
    }
    match id {
        PanelId::Browser => layout.browser_rect = Some(rect),
        PanelId::Inspector => layout.inspector_rect = Some(rect),
        PanelId::ScriptConsole => layout.script_console_rect = Some(rect),
        PanelId::Netlist => layout.netlist_preview_rect = Some(rect),
        PanelId::Waveforms => layout.waveform_rect = Some(rect),
        PanelId::SimSetup => layout.sim_drawer_rect = Some(rect),
        PanelId::Assistant => layout.assistant_panel_rect = Some(rect),
        PanelId::History => layout.history_panel_rect = Some(rect),
        PanelId::Erc
        | PanelId::FindReplace
        | PanelId::Digital
        | PanelId::LayoutChecks
        | PanelId::Layout
        | PanelId::Workspace => {}
    }
}

impl FerroSchemUi {
    pub(crate) fn has_schematic(&self) -> bool {
        self.session.document.as_schematic().is_some()
    }

    /// Apply a layout change and everything that follows from it.
    pub(crate) fn change_panels(&mut self, change: impl FnOnce(&mut PanelLayout)) {
        // A document borrowed to draw a pinned panel is not the one on screen.
        let preferred = self.window_preferences();
        if self.drawing_other_document() {
            change(&mut self.panels);
            self.move_to_document_panels(&preferred);
            return;
        }
        let previous = self.waveform_mode();
        let had_assistant = self.panels.assistant.open;
        change(&mut self.panels);
        self.move_to_document_panels(&preferred);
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
        self.sync_side_docks();
    }

    /// Open, expand and bring a panel to the front, or the window or tab the
    /// active document has for it.
    pub fn open_panel(&mut self, id: PanelId) {
        if self.panel_from_canvas_window(id, false) {
            return;
        }
        if id == PanelId::Assistant {
            // Asked for by name, so its key may be read now.
            self.assistant.defer_secret = false;
        }
        if !self.show_document_panel(id) {
            self.change_panels(|panels| panels.open(id));
        }
        if id == PanelId::Inspector && self.panels.placement(id) == PanelPlacement::Floating {
            self.inspector_dismiss_on_escape = true;
        }
    }

    /// Close a panel for the active document: its own window or tab if it has
    /// one, which leaves the shared panel to the other documents, else the
    /// shared panel.
    pub fn close_panel(&mut self, id: PanelId) {
        let previous = self.waveform_mode();
        if id == PanelId::Inspector {
            self.inspector_dismiss_on_escape = false;
        }
        let Some((key, own)) = self
            .document_panel_of(self.active_tab_id, id)
            .map(|panel| (panel.key(), panel.placement()))
        else {
            // Already closed for this document: nothing here to close.
            if !self.panels.is_covered(id) {
                self.change_panels(|panels| panels.close(id));
            }
            return;
        };
        self.close_pinned(key);
        // Probes then only leave a notice, as after leaving the full tab.
        if id == PanelId::Waveforms
            && own == PanelPlacement::FullTab
            && previous == WaveformViewMode::FullPage
        {
            self.waveform_ui
                .enter_mode(previous, WaveformViewMode::Closed);
        }
        self.sync_side_docks();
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
        if id == PanelId::Inspector && collapsed {
            self.inspector_dismiss_on_escape = false;
        }
        // Saying what is already so is still the user's choice.
        self.note_collapse_choice(id, collapsed);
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
        if self.panel_from_canvas_window(id, true) {
            if id == PanelId::Netlist && self.document_window(id).is_some() {
                self.refresh_netlist_preview();
            }
            return;
        }
        // Asking again for an open window brings it to the front instead.
        let in_window = self.document_window(id).is_some() || self.panels.in_window(id);
        if self.panels.is_shown(id, self.has_schematic()) && !in_window {
            self.close_panel(id);
        } else if id == PanelId::Netlist && self.has_schematic() {
            self.open_netlist_preview(self.netlist_preview.format);
        } else {
            self.open_panel(id);
        }
    }

    /// Move a panel without opening or closing it. A document's window or tab
    /// moves too.
    pub fn set_panel_placement(&mut self, id: PanelId, placement: PanelPlacement) {
        if id == PanelId::Inspector && placement != PanelPlacement::Floating {
            self.inspector_dismiss_on_escape = false;
        }
        let own = self
            .document_panel_of(self.active_tab_id, id)
            .map(|panel| (panel.key(), panel.placement()));
        match own {
            Some((key, from)) if from != placement => {
                self.remove_pinned(key);
                self.change_panels(|panels| {
                    panels.set_placement(id, placement);
                    panels.open(id);
                });
            }
            _ => self.change_panels(|panels| panels.set_placement(id, placement)),
        }
    }

    /// Carry out what the user asked for in a panel header or tab.
    pub(crate) fn handle_panel_event(&mut self, id: PanelId, event: PanelEvent) {
        if event == PanelEvent::Pin {
            // A refusal is shown by the error toast.
            let _ = self.pin_panel(id);
            return;
        }
        if id == PanelId::Assistant {
            // A restored panel the user now turns to.
            self.assistant.defer_secret = false;
        }
        match event {
            PanelEvent::Collapse => self.note_collapse_choice(id, true),
            PanelEvent::Expand => self.note_collapse_choice(id, false),
            _ => {}
        }
        match event {
            PanelEvent::Close if document_bound(id) => self.close_panel(id),
            PanelEvent::Place(placement) if document_bound(id) => {
                self.set_panel_placement(id, placement);
            }
            _ => self.change_panels(|panels| panels.apply_event(id, event)),
        }
        if id == PanelId::Inspector {
            match event {
                PanelEvent::Expand | PanelEvent::Activate
                    if self.panels.placement(id) == PanelPlacement::Floating =>
                {
                    self.inspector_dismiss_on_escape = true;
                }
                PanelEvent::Collapse | PanelEvent::Close => {
                    self.inspector_dismiss_on_escape = false;
                }
                PanelEvent::Place(placement) if placement != PanelPlacement::Floating => {
                    self.inspector_dismiss_on_escape = false;
                }
                _ => {}
            }
        }
        if id == PanelId::ScriptConsole {
            match event {
                PanelEvent::Expand | PanelEvent::Activate | PanelEvent::Place(_) => {
                    self.script_console.focus_editor_pending = true;
                }
                PanelEvent::Close | PanelEvent::Collapse => {
                    self.script_console.editor_has_focus = false;
                }
                PanelEvent::Pin => {}
            }
        }
    }

    /// Room the Assistant takes from fit-to-view: only while it floats where it
    /// was first put.
    pub(crate) fn assistant_inset(&self, layout: &ShellLayoutSnapshot) -> f32 {
        let state = self.panels.assistant;
        let in_place = self.panels.placement(PanelId::Assistant) == PanelPlacement::Floating
            && state.floating_pos.is_none()
            && !state.collapsed;
        layout
            .assistant_panel_rect
            .filter(|_| in_place)
            .map_or(0.0, |r| r.width() + 12.0)
    }

    /// What `Ctrl/Cmd+W` closes: the panel tab in view, else the document.
    pub(crate) fn close_active_tab(&mut self) {
        if let Some(id) = self.active_file_tab().map(FileTab::id) {
            self.close_file_tab(id);
            return;
        }
        match self.active_panel_tab() {
            Some(id) => self.close_panel(id),
            None => {
                let index = self.active_tab_index();
                let _ = self.request_close_tab(index);
            }
        }
    }

    /// The panel shown instead of the document, if any.
    #[must_use]
    pub fn active_panel_tab(&self) -> Option<PanelId> {
        self.panels.active_tab(self.has_schematic())
    }

    /// The Digital sources are the tab in front, so Run in the top bar runs the testbench.
    #[must_use]
    pub fn digital_tab_active(&self) -> bool {
        self.active_panel_tab() == Some(PanelId::Digital)
    }

    /// How the Waveform Viewer is shown right now, for the active document.
    #[must_use]
    pub fn waveform_mode(&self) -> WaveformViewMode {
        let own = self.document_placement(PanelId::Waveforms);
        let state = self.panels.waveforms;
        let placement = own.unwrap_or_else(|| self.panels.placement(PanelId::Waveforms));
        if (own.is_none() && (!state.open || self.panels.is_covered(PanelId::Waveforms)))
            || (placement == PanelPlacement::FullTab
                && self.active_panel_tab() != Some(PanelId::Waveforms))
        {
            return WaveformViewMode::Closed;
        }
        WaveformViewMode::from_placement(Some(placement))
    }

    /// The placement the ribbon marks: the active document's own window or tab,
    /// whether or not it is in view, else where the viewer is shown.
    pub(crate) fn waveform_choice(&self) -> Option<PanelPlacement> {
        self.document_placement(PanelId::Waveforms)
            .or_else(|| self.waveform_mode().placement())
    }

    /// Show the Waveform Viewer in `mode`, or close it.
    pub fn set_waveform_mode(&mut self, mode: WaveformViewMode) {
        let id = PanelId::Waveforms;
        match mode.placement() {
            None => self.close_panel(id),
            Some(placement) if self.document_placement(id).is_some() => {
                self.set_panel_placement(id, placement);
                self.open_panel(id);
            }
            Some(placement) => self.change_panels(|panels| {
                panels.set_placement(id, placement);
                panels.open(id);
            }),
        }
    }

    /// `Shift+W`: between the active document and its Waveforms tab. A viewer
    /// open in its own window is brought to the front and stays there.
    pub(crate) fn toggle_waveform_tab(&mut self) {
        let id = PanelId::Waveforms;
        if self.document_window(id).is_some() {
            self.open_panel(id);
        } else if self.waveform_mode() == WaveformViewMode::FullPage {
            self.change_panels(PanelLayout::show_documents);
        } else if self.document_placement(id).is_some() {
            self.open_panel(id);
        } else {
            self.set_waveform_mode(WaveformViewMode::FullPage);
        }
    }

    /// Whether the Waveform Viewer is on screen. [`Self::waveform_mode`] only
    /// says where it is placed: a dock may be covered by another dock tab.
    pub(crate) fn waveforms_shown(&self) -> bool {
        match self.document_window(PanelId::Waveforms) {
            Some(key) => !self.window_minimized(key),
            None => self
                .panels
                .is_shown(PanelId::Waveforms, self.has_schematic()),
        }
    }

    /// The viewer's OS window is there but minimized.
    pub(crate) fn waveforms_minimized(&self) -> bool {
        self.document_window(PanelId::Waveforms)
            .is_some_and(|key| self.window_minimized(key))
    }

    /// Put the active document's viewer on screen to show new results: its own
    /// window or tab, or where the shared panel last was. Another panel's full
    /// tab is left only for the document's own tab.
    pub(crate) fn open_waveforms_for_results(&mut self) {
        if self.drawing_other_document() {
            return;
        }
        let id = PanelId::Waveforms;
        if let Some(key) = self.document_window(id) {
            // Never brought forward. egui-winit does not report minimizing on
            // macOS, so only focus shows that a window is seen. One not drawn
            // yet has just been opened and needs no notice.
            let window = FloatingId::Pinned(key);
            if self.open_windows.contains_key(&window)
                && (self.window_minimized(key) || self.focused_window != Some(window))
            {
                self.announce_results();
            }
            return;
        }
        let preference = self.panels.placement(id);
        if self.document_placement(id).is_some()
            || matches!(preference, PanelPlacement::Window | PanelPlacement::FullTab)
        {
            self.open_panel(id);
        } else if self.waveforms_shown() {
            // A collapsed card stays as the user left it.
            if self.panels.waveforms.collapsed {
                self.announce_results();
            }
        } else if self.document_covered() {
            self.change_panels(|panels| panels.open_in_background(PanelId::Waveforms));
            self.announce_results();
        } else {
            self.open_panel(id);
        }
    }

    fn announce_results(&mut self) {
        self.notify_probe(Severity::Success, RESULTS_READY);
    }

    /// Leave a panel tab, before showing something only the document view draws, such as
    /// waveforms the user is about to open (results that merely arrive stay out of the way).
    pub fn show_document_view(&mut self) {
        self.change_panels(PanelLayout::show_documents);
    }
}

/// A panel moved part-way through a frame has already been drawn; drawing it
/// again would put the same widgets in two places, so it waits a frame.
pub(super) fn drawn(layout: &ShellLayoutSnapshot, id: PanelId) -> bool {
    layout.panel_rects.contains_key(spec(id).id_prefix)
}

/// Draw the side and bottom docks. Call before the central canvas.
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
        [DockSide::Bottom, DockSide::Left, DockSide::Right]
    } else {
        [DockSide::Left, DockSide::Right, DockSide::Bottom]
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
        let opposite_min = side.opposite().map_or(0.0, |other| {
            min_side_width(ui_state.panels.docked(other, has_schematic))
        });
        let dock = Dock {
            side,
            tabs: &tabs,
            active,
            opposite_min,
            size: ui_state.panels.dock_size(side),
        };
        let Some(output) = show_dock(ui_state, ctx, theme, &dock, layout) else {
            continue;
        };
        match side {
            DockSide::Left => sides.left = true,
            DockSide::Right => sides.right = true,
            DockSide::Bottom => sides.bottom = true,
        }
        record_rect(layout, active, Some(output.rect));
        if let Some(size) = output.keep_size {
            ui_state.panels.set_dock_size(side, size);
        }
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
        || ui_state.pending_tab_close.is_some()
        || !ui_state.panels.take_restack()
    {
        return;
    }
    let has_schematic = ui_state.has_schematic();
    // The dialog of a docked viewer is in front: leave the windows below it.
    let top = ui_state.panels.stacking().next_back();
    if top == Some(FloatingId::Main(PanelId::Waveforms))
        && ui_state.front_axis_dialog() == top
        && ui_state
            .viewer_window(FloatingId::Main(PanelId::Waveforms))
            .is_none()
    {
        return;
    }
    let front = ui_state.panels.stacking().rev().find_map(|id| match id {
        FloatingId::Main(id) => {
            let state = ui_state.panels.get(id);
            let shown = ui_state.panels.placement(id) == PanelPlacement::Floating
                && !ui_state.panels.is_covered(id)
                && ui_state.panels.is_shown(id, has_schematic);
            shown.then(|| (PanelInstance::main(spec(id)), state.collapsed))
        }
        FloatingId::Pinned(key) => ui_state
            .pinned_panels()
            .iter()
            .find(|panel| panel.key() == key && ui_state.is_pinned_floating(key))
            .map(|panel| (panel.instance(), panel.collapsed())),
    });
    let Some((instance, collapsed)) = front else {
        return;
    };
    let window = if collapsed {
        instance.collapsed_window_id
    } else {
        instance.window_id
    };
    let layer = egui::LayerId::new(egui::Order::Foreground, window);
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
    let mut state = *ui_state.panels.get(id);
    // Without OS windows a window panel is drawn floating.
    state.placement = ui_state.panels.placement(id);
    if state.placement != PanelPlacement::Floating || ui_state.panels.is_covered(id) {
        return;
    }
    if drawn(layout, id) {
        ctx.request_repaint();
        return;
    }
    // Last frame's toolbar: this frame's may not be drawn yet.
    let env = PanelEnv::new(canvas, layout, ui_state.has_schematic()).with_edge_tabs(
        ctx,
        &ui_state.panels,
        ui_state.last_layout.nav_pill_rect,
    );
    let output = show_floating_panel(
        ui_state,
        ctx,
        theme,
        spec(id),
        &PanelInstance::main(spec(id)),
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
/// Draw the file or panel tab in front. Returns the space below the top bar.
pub(crate) fn show_covering_tab(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) -> Rect {
    let bounds = ctx.available_rect();
    if let Some(id) = ui_state.active_file_tab().map(FileTab::id) {
        show_file_tab(ui_state, ctx, theme, id, layout);
    } else if let Some(id) = ui_state.active_panel_tab() {
        show_panel_tab(ui_state, ctx, theme, id, layout);
    }
    bounds
}

/// Keep the end of a phone page above an on-screen keyboard.
fn keep_clear_of_keyboard(ui_state: &FerroSchemUi, ctx: &egui::Context) {
    let inset = ui_state.keyboard_inset;
    if inset > 0.0 {
        egui::TopBottomPanel::bottom("phone_keyboard_room")
            .exact_height(inset)
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show(ctx, |_| {});
    }
}

/// Draw layout or waveform file `id` with the panel that shows its kind.
fn show_file_tab(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    id: u64,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(tab) = ui_state.file_tab(id) else {
        return;
    };
    let panel = tab.panel();
    let title = tab.title();
    let tab = DockTab {
        spec: if panel == PanelId::Waveforms {
            &WAVEFORM_FILE
        } else {
            spec(panel)
        },
        view: view(panel),
    };
    let phone = ui_state.panels.phone();
    if phone {
        keep_clear_of_keyboard(ui_state, ctx);
    }
    let mut draw = |ui_state: &mut FerroSchemUi| {
        if phone {
            let output = show_page_panel(ui_state, ctx, theme, &tab, Some(&title), layout);
            (output.rect, output.event, output.back)
        } else {
            let output = show_full_panel(ui_state, ctx, theme, &tab, Some(&title), layout);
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
    record_rect(layout, panel, Some(rect));
    match event.map(|(_, event)| event) {
        Some(PanelEvent::Close) => ui_state.close_file_tab(id),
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
    ui_state: &mut FerroSchemUi,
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

pub(super) fn release_hidden_console_focus(ui_state: &mut FerroSchemUi) {
    if !ui_state
        .panels
        .is_expanded(PanelId::ScriptConsole, ui_state.has_schematic())
    {
        ui_state.script_console.editor_has_focus = false;
    }
}
