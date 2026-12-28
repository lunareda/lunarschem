// SPDX-License-Identifier: GPL-3.0-or-later
//! What one press of Esc does.
//!
//! [`escape_action`] is the whole rule, as a pure function of what is on
//! screen: the first thing that applies wins, so one press does one thing.

use egui::{Id, LayerId, Order};

use crate::app::LunarSchemUi;
use crate::app::types::{ActiveTool, AppView};
use crate::components::menu::take_menu_open;
use crate::components::panel::{FloatingId, PanelId, PanelPlacement, spec};

/// The text field that had keyboard focus when the last frame ended.
///
/// egui drops focus on Esc before the app sees the key, so it is remembered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextFocus {
    FloatingPanel(FloatingId),
    Elsewhere,
}

/// The single thing Esc does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscapeAction {
    CancelTabClose,
    CloseWorkspaceDialog,
    CloseSourceDialog,
    CloseDirectiveDialog,
    CloseComponentDialog,
    CloseCanvasMenu,
    CloseAxisDialog,
    ClosePicker,
    CloseRunChoice,
    CloseQuickOpen,
    CloseShortcutsOverlay,
    ClosePalette,
    ClosePreferences,
    /// An error message stays until closed: Esc closes it as its x does.
    DismissError,
    ClosePanel(FloatingId),
    CollapseInspector,
    /// egui has already closed a menu or taken focus from a field.
    LeaveToEgui,
    CancelCanvasWork,
    SelectTool,
    ShowDocument,
    /// End the layout view's ruler, selection or zoom drag before Esc leaves the panel.
    CancelLayoutWork,
    ClearSelection,
    ShowWorkspace,
}

/// Everything the rule looks at. Workspace items are `false` on the Home view,
/// and canvas items are `false` while a full tab hides the canvas.
#[derive(Debug, Clone, Copy, Default)]
struct EscapeContext {
    tab_close_dialog: bool,
    workspace_dialog: bool,
    source_dialog: bool,
    directive_dialog: bool,
    component_dialog: bool,
    canvas_menu: bool,
    axis_dialog: bool,
    popup: bool,
    picker: bool,
    run_choice: bool,
    quick_open: bool,
    shortcuts_overlay: bool,
    palette: bool,
    preferences: bool,
    error: bool,
    text_focus: Option<TextFocus>,
    canvas_work: bool,
    tool_active: bool,
    layout_work: bool,
    front_floating: Option<FloatingId>,
    popup_inspector: bool,
    full_tab: bool,
    selection: bool,
    home: bool,
}

fn escape_action(cx: &EscapeContext) -> Option<EscapeAction> {
    use EscapeAction as A;
    let focused_panel = match cx.text_focus {
        Some(TextFocus::FloatingPanel(id)) => Some(id),
        _ => None,
    };
    [
        cx.tab_close_dialog.then_some(A::CancelTabClose),
        cx.workspace_dialog.then_some(A::CloseWorkspaceDialog),
        cx.source_dialog.then_some(A::CloseSourceDialog),
        cx.directive_dialog.then_some(A::CloseDirectiveDialog),
        cx.component_dialog.then_some(A::CloseComponentDialog),
        cx.canvas_menu.then_some(A::CloseCanvasMenu),
        // A menu opened over the axis dialog closes before the dialog.
        cx.popup.then_some(A::LeaveToEgui),
        cx.axis_dialog.then_some(A::CloseAxisDialog),
        cx.picker.then_some(A::ClosePicker),
        cx.run_choice.then_some(A::CloseRunChoice),
        cx.quick_open.then_some(A::CloseQuickOpen),
        cx.shortcuts_overlay.then_some(A::CloseShortcutsOverlay),
        cx.palette.then_some(A::ClosePalette),
        focused_panel.map(A::ClosePanel),
        cx.text_focus.map(|_| A::LeaveToEgui),
        cx.preferences.then_some(A::ClosePreferences),
        cx.canvas_work.then_some(A::CancelCanvasWork),
        cx.tool_active.then_some(A::SelectTool),
        cx.layout_work.then_some(A::CancelLayoutWork),
        cx.front_floating.map(A::ClosePanel),
        cx.popup_inspector.then_some(A::CollapseInspector),
        cx.full_tab.then_some(A::ShowDocument),
        cx.selection.then_some(A::ClearSelection),
        // An error closes only once nothing else on screen wants Esc.
        cx.error.then_some(A::DismissError),
        cx.home.then_some(A::ShowWorkspace),
    ]
    .into_iter()
    .flatten()
    .next()
}

impl LunarSchemUi {
    /// Whether Esc would end or close something in the app now. A browser that shows the page in full
    /// screen leaves it on Esc, and gets the key only when this is `false`.
    #[must_use]
    pub fn escape_has_work(&self, ctx: &egui::Context) -> bool {
        // The dialogs that take Esc before the rule below is asked.
        let dialog = self.path_question_open()
            || self
                .recovery_offer()
                .is_some_and(|offer| offer.answer.is_none())
            || self.pending_pdk_sample.is_some()
            || self.workspace_ui.trust_prompt.is_some()
            || self.model_import.is_open()
            || self.subcircuit_dialog.is_some();
        // What follows the pointer while its button is down: a signal, a zoom box, a selection box.
        let dragging = ctx.input(|i| i.pointer.any_down());
        let bar = &self.toolbar_menu;
        let toolbar = self.view == AppView::Workspace
            && (bar.open.is_some() || bar.customise || bar.overflow);
        // The plot hears its keys only with the pointer over it.
        let plot = self.last_layout.control_rects.get("waveform.plot");
        let over_plot = plot.is_some_and(|rect| {
            ctx.pointer_hover_pos()
                .is_some_and(|pos| rect.contains(pos))
        });
        let viewer = &self.waveform_ui;
        let plot_work = (plot.is_some() && viewer.extras.show_shortcuts_help)
            || (over_plot
                && (viewer.extras.selected_trace.is_some() || viewer.analysis.placing_note));
        let popup = self.menu_open || popup_drawn(ctx);
        dialog
            || dragging
            || toolbar
            || self.source_has_escape_work()
            || plot_work
            || escape_action(&self.escape_context(popup)).is_some()
    }

    fn escape_context(&self, popup: bool) -> EscapeContext {
        let workspace = self.view == AppView::Workspace;
        let has_schematic = self.session.document.as_schematic().is_some();
        let full_tab = workspace && self.document_covered();
        let canvas = workspace && !full_tab;
        let expanded = |id| {
            workspace
                && match id {
                    FloatingId::Main(id) => self.panels.is_expanded(id, has_schematic),
                    FloatingId::Pinned(key) => self.is_pinned_expanded(key),
                }
        };
        // Overlays are drawn only over the workspace, the picker only over the canvas.
        EscapeContext {
            tab_close_dialog: self.question_open(),
            workspace_dialog: self.workspace_ui.dialog.is_some(),
            source_dialog: self.source_dialog.is_some(),
            directive_dialog: self.directive_dialog.is_some(),
            component_dialog: self.component_dialog.is_some(),
            canvas_menu: canvas && self.canvas_menu.is_some(),
            axis_dialog: workspace && self.front_axis_dialog().is_some(),
            popup,
            picker: canvas && self.component_picker.open,
            run_choice: workspace && self.run_sheet_open,
            quick_open: self.workspace_ui.quick_open.open,
            shortcuts_overlay: workspace && self.shortcuts_overlay_open,
            palette: self.command_palette_open,
            preferences: workspace && self.preferences_open,
            error: self.toasts.newest_error().is_some(),
            text_focus: self.text_focus.filter(|focus| match *focus {
                TextFocus::FloatingPanel(id) => expanded(id),
                TextFocus::Elsewhere => true,
            }),
            canvas_work: canvas && self.has_canvas_work(),
            tool_active: canvas && self.active_tool != ActiveTool::Select,
            layout_work: workspace
                && (self
                    .active_file_tab()
                    .is_some_and(|tab| tab.layout().is_some())
                    || self.active_panel_tab() == Some(PanelId::Layout)
                    || self.panels.is_expanded(PanelId::Layout, has_schematic))
                && self.layout_checks.view.has_escape_work(),
            front_floating: self
                .panels
                .front_floating(has_schematic, |key| self.is_pinned_expanded(key))
                .filter(|_| workspace),
            popup_inspector: workspace
                && self.inspector_dismiss_on_escape
                && self.panels.placement(PanelId::Inspector) == PanelPlacement::Floating
                && !self.panels.is_covered(PanelId::Inspector)
                && self.panels.is_expanded(PanelId::Inspector, has_schematic),
            full_tab,
            selection: canvas
                && (!self.session.selection.is_empty() || self.selected_net.is_some()),
            home: !workspace,
        }
    }

    fn has_canvas_work(&self) -> bool {
        self.wire_draw.start.is_some()
            || self.symbol_draw.has_in_progress()
            || self.drag_move.is_some()
            || self.drag_label.is_some()
            || self.probe_diff_drag.is_some()
            || self.marquee_anchor.is_some()
            || self.paste_tool.is_some()
    }

    pub(crate) fn cancel_canvas_work(&mut self) {
        self.wire_draw.start = None;
        self.wire_draw.elbow_locked = false;
        self.symbol_draw.clear_in_progress();
        self.probe_diff_drag = None;
        self.marquee_anchor = None;
        self.drag_label = None;
        self.move_rubberband_override = None;
        // Paste and Move exist only to place what they carry, so they end too.
        let carried = self.paste_tool.is_some()
            || (self.drag_move.is_some() && self.active_tool == ActiveTool::Move);
        self.drag_move = None;
        self.paste_tool = None;
        if carried {
            self.set_tool(ActiveTool::Select);
        }
    }

    /// Handle one press of Esc.
    pub(crate) fn press_escape(&mut self, ctx: &egui::Context) {
        // A menu or combo list: egui closes it on this press.
        let popup = self.menu_open || popup_on_screen(ctx, !self.popup_windows.is_empty());
        let Some(action) = escape_action(&self.escape_context(popup)) else {
            return;
        };
        // A second press in the same frame must not see the field as focused.
        self.text_focus = None;
        match action {
            EscapeAction::CancelTabClose => self.stop_closing_tabs(),
            EscapeAction::CloseWorkspaceDialog => self.workspace_ui.dialog = None,
            EscapeAction::CloseSourceDialog => self.source_dialog = None,
            EscapeAction::CloseDirectiveDialog => self.directive_dialog = None,
            EscapeAction::CloseComponentDialog => self.component_dialog = None,
            EscapeAction::CloseCanvasMenu => self.canvas_menu = None,
            EscapeAction::CloseAxisDialog => self.close_front_axis_dialog(),
            EscapeAction::ClosePicker => self.close_component_picker(),
            EscapeAction::CloseRunChoice => self.run_sheet_open = false,
            EscapeAction::CloseQuickOpen => {
                self.workspace_ui.quick_open.open = false;
                self.workspace_ui.quick_open.query.clear();
                self.workspace_ui.quick_open.selected = None;
            }
            EscapeAction::CloseShortcutsOverlay => {
                self.shortcuts_overlay_open = false;
                self.shortcuts_overlay_query.clear();
            }
            EscapeAction::ClosePalette => {
                self.command_palette_open = false;
                self.command_palette_query.clear();
            }
            EscapeAction::ClosePreferences => self.preferences_open = false,
            EscapeAction::DismissError => self.toasts.dismiss_newest_error(),
            EscapeAction::ClosePanel(FloatingId::Main(id)) => self.close_panel(id),
            EscapeAction::ClosePanel(FloatingId::Pinned(key)) => {
                self.close_pinned(key);
            }
            EscapeAction::CollapseInspector => {
                self.inspector_dismiss_on_escape = false;
                self.set_panel_collapsed(PanelId::Inspector, true);
            }
            EscapeAction::LeaveToEgui => {}
            EscapeAction::CancelCanvasWork => self.cancel_canvas_work(),
            EscapeAction::SelectTool => self.set_tool(ActiveTool::Select),
            EscapeAction::ShowDocument => self.show_document_view(),
            EscapeAction::CancelLayoutWork => self.layout_checks.view.cancel_interaction(),
            EscapeAction::ClearSelection => {
                self.clear_selection();
                self.select_net(None);
            }
            EscapeAction::ShowWorkspace => self.view = AppView::Workspace,
        }
    }

    /// Note the open menu and the focused text field, for the next press of Esc.
    /// Call after everything is drawn.
    pub(crate) fn remember_for_escape(&mut self, ctx: &egui::Context) {
        self.menu_open = take_menu_open(ctx);
        let field = ctx
            .memory(|m| m.focused())
            .filter(|&id| egui::TextEdit::load_state(ctx, id).is_some());
        self.text_focus = field.map(|id| {
            let layer = ctx.read_response(id).map(|r| r.layer_id);
            let on = |window| layer == Some(LayerId::new(Order::Foreground, window));
            let main = PanelId::ALL.into_iter().find(|&panel| {
                spec(panel).closable
                    && self.panels.placement(panel) == PanelPlacement::Floating
                    && self.document_placement(panel).is_none()
                    && on(Id::new(spec(panel).window_id))
            });
            let pinned = || {
                self.pinned
                    .iter()
                    .find(|panel| on(panel.instance().window_id))
                    .map(|panel| FloatingId::Pinned(panel.key()))
            };
            main.map(FloatingId::Main)
                .or_else(pinned)
                .map_or(TextFocus::Elsewhere, TextFocus::FloatingPanel)
        });
    }
}

/// Whether an open popup is drawn in the window `ctx` is drawing.
pub(crate) fn popup_drawn(ctx: &egui::Context) -> bool {
    ctx.memory(|m| {
        m.any_popup_open()
            && m.areas()
                .visible_layer_ids()
                .iter()
                .any(|layer| m.is_popup_open(layer.id))
    })
}

/// Whether an open popup is really being drawn.
///
/// egui keeps a combo list "open" after the widget that owns it has gone, for
/// example on another ribbon tab. Such a leftover is closed here, so that it
/// cannot swallow Esc. `elsewhere` says that a panel window has the popup, which
/// is then left alone.
fn popup_on_screen(ctx: &egui::Context, elsewhere: bool) -> bool {
    if popup_drawn(ctx) {
        return true;
    }
    if !elsewhere {
        ctx.memory_mut(egui::Memory::close_popup);
    }
    false
}

#[cfg(test)]
mod tests;
