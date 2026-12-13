// SPDX-License-Identifier: GPL-3.0-or-later
//! What one press of Esc does.
//!
//! [`escape_action`] is the whole rule, as a pure function of what is on
//! screen: the first thing that applies wins, so one press does one thing.

use egui::{Id, LayerId, Order};

use crate::app::FerroSchemUi;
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
    CloseAxisDialog,
    ClosePicker,
    ClosePalette,
    ClosePreferences,
    /// An error message stays until closed: Esc closes it as its x does.
    DismissError,
    ClosePanel(FloatingId),
    /// egui has already closed a menu or taken focus from a field.
    LeaveToEgui,
    CancelCanvasWork,
    SelectTool,
    ShowDocument,
    ClearSelection,
    ShowWorkspace,
}

/// Everything the rule looks at. Workspace items are `false` on the Home view,
/// and canvas items are `false` while a full tab hides the canvas.
#[derive(Debug, Clone, Copy, Default)]
struct EscapeContext {
    tab_close_dialog: bool,
    axis_dialog: bool,
    popup: bool,
    picker: bool,
    palette: bool,
    preferences: bool,
    error: bool,
    text_focus: Option<TextFocus>,
    canvas_work: bool,
    tool_active: bool,
    front_floating: Option<FloatingId>,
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
        // A menu opened over the axis dialog closes before the dialog.
        cx.popup.then_some(A::LeaveToEgui),
        cx.axis_dialog.then_some(A::CloseAxisDialog),
        cx.picker.then_some(A::ClosePicker),
        cx.palette.then_some(A::ClosePalette),
        focused_panel.map(A::ClosePanel),
        cx.text_focus.map(|_| A::LeaveToEgui),
        cx.preferences.then_some(A::ClosePreferences),
        cx.canvas_work.then_some(A::CancelCanvasWork),
        cx.tool_active.then_some(A::SelectTool),
        cx.front_floating.map(A::ClosePanel),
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

impl FerroSchemUi {
    fn escape_context(&self, ctx: &egui::Context) -> EscapeContext {
        let workspace = self.view == AppView::Workspace;
        let has_schematic = self.session.document.as_schematic().is_some();
        let full_tab = workspace && self.active_panel_tab().is_some();
        let canvas = workspace && !full_tab;
        let expanded = |id| {
            workspace
                && match id {
                    FloatingId::Main(id) => self.panels.is_expanded(id, has_schematic),
                    FloatingId::Pinned(key) => self.is_pinned_expanded(key),
                }
        };
        // A menu or combo list: egui closes it on this press.
        let popup = self.menu_open || popup_on_screen(ctx, !self.popup_windows.is_empty());
        // Overlays are drawn only over the workspace, the picker only over the canvas.
        EscapeContext {
            tab_close_dialog: self.pending_tab_close.is_some(),
            axis_dialog: workspace && self.front_axis_dialog().is_some(),
            popup,
            picker: canvas && self.component_picker.open,
            palette: workspace && self.command_palette_open,
            preferences: workspace && self.preferences_open,
            error: self.toasts.newest_error().is_some(),
            text_focus: self.text_focus.filter(|focus| match *focus {
                TextFocus::FloatingPanel(id) => expanded(id),
                TextFocus::Elsewhere => true,
            }),
            canvas_work: canvas && self.has_canvas_work(),
            tool_active: canvas && self.active_tool != ActiveTool::Select,
            front_floating: self
                .panels
                .front_floating(has_schematic, |key| self.is_pinned_expanded(key))
                .filter(|_| workspace),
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
        let Some(action) = escape_action(&self.escape_context(ctx)) else {
            return;
        };
        // A second press in the same frame must not see the field as focused.
        self.text_focus = None;
        match action {
            EscapeAction::CancelTabClose => self.cancel_pending_tab_close(),
            EscapeAction::CloseAxisDialog => self.close_front_axis_dialog(),
            EscapeAction::ClosePicker => self.close_component_picker(),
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
            EscapeAction::LeaveToEgui => {}
            EscapeAction::CancelCanvasWork => self.cancel_canvas_work(),
            EscapeAction::SelectTool => self.set_tool(ActiveTool::Select),
            EscapeAction::ShowDocument => self.show_document_view(),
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
mod tests {
    use super::EscapeAction as A;
    use super::*;
    use crate::app::tabs::PendingTabClose;
    use crate::waveform::dialog::AxisEditDialog;

    const RAW: &[u8] = b"Title: test\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(vin)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n";

    /// Each row switches one more thing on, from the last in the order to the
    /// first; the newest must always win.
    #[test]
    fn the_first_item_in_the_order_wins() {
        type Step = (fn(&mut EscapeContext), EscapeAction);
        let steps: [Step; 13] = [
            (|c| c.home = true, A::ShowWorkspace),
            (|c| c.selection = true, A::ClearSelection),
            (|c| c.full_tab = true, A::ShowDocument),
            (
                |c| c.front_floating = Some(FloatingId::Main(PanelId::Erc)),
                A::ClosePanel(FloatingId::Main(PanelId::Erc)),
            ),
            (|c| c.tool_active = true, A::SelectTool),
            (|c| c.canvas_work = true, A::CancelCanvasWork),
            (
                |c| c.text_focus = Some(TextFocus::Elsewhere),
                A::LeaveToEgui,
            ),
            (
                |c| c.text_focus = Some(TextFocus::FloatingPanel(FloatingId::Pinned(1))),
                A::ClosePanel(FloatingId::Pinned(1)),
            ),
            (|c| c.palette = true, A::ClosePalette),
            (|c| c.picker = true, A::ClosePicker),
            (|c| c.axis_dialog = true, A::CloseAxisDialog),
            // An open menu takes the press before the axis dialog and the
            // picker under it.
            (|c| c.popup = true, A::LeaveToEgui),
            (|c| c.tab_close_dialog = true, A::CancelTabClose),
        ];
        let mut cx = EscapeContext::default();
        assert_eq!(escape_action(&cx), None);
        for (switch_on, expected) in steps {
            switch_on(&mut cx);
            assert_eq!(escape_action(&cx), Some(expected), "{cx:?}");
        }
    }

    #[test]
    fn one_press_closes_one_of_two_dialogs() {
        let ctx = egui::Context::default();
        let mut app = FerroSchemUi::new();
        let frame = |app: &mut FerroSchemUi, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..egui::RawInput::default()
            };
            let _ = ctx.run(input, |ctx| app.ui(ctx));
        };
        app.deliver_raw_import("test.raw", RAW);
        app.waveform_ui.axis_dialog = Some(AxisEditDialog::for_add_expr(None));
        app.pending_tab_close = Some(PendingTabClose {
            index: 0,
            tab_id: app.active_tab_id(),
            title: "a.sch".to_owned(),
        });
        for _ in 0..3 {
            frame(&mut app, Vec::new());
        }
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.pending_tab_close.is_none());
        assert!(app.waveform_ui.axis_dialog.is_some());
    }
}
