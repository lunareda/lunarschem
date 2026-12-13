// SPDX-License-Identifier: GPL-3.0-or-later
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
