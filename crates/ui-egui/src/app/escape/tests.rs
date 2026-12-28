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
    let steps: [Step; 14] = [
        (|c| c.home = true, A::ShowWorkspace),
        (|c| c.selection = true, A::ClearSelection),
        (|c| c.full_tab = true, A::ShowDocument),
        (
            |c| c.front_floating = Some(FloatingId::Main(PanelId::Erc)),
            A::ClosePanel(FloatingId::Main(PanelId::Erc)),
        ),
        // A ruler or selection in the layout view ends before Esc leaves the panel.
        (|c| c.layout_work = true, A::CancelLayoutWork),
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
    let mut app = LunarSchemUi::new();
    let frame = |app: &mut LunarSchemUi, events| {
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

#[test]
fn escape_collapses_floating_inspector_while_keeping_selection() {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let frame = |app: &mut LunarSchemUi, events| {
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
    let esc = || {
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    };

    let _ = app
        .session
        .execute("sel.set", &serde_json::json!({ "instances": [0] }));
    app.sync_from_revision();
    app.open_panel(PanelId::Inspector);
    frame(&mut app, Vec::new());
    assert!(!app.panels.inspector.collapsed);
    assert_eq!(app.session.selection.instances.len(), 1);

    // 1st Esc collapses floating Inspector while keeping the component selected.
    frame(&mut app, esc());
    assert!(app.panels.inspector.collapsed);
    assert_eq!(app.session.selection.instances.len(), 1);

    // 2nd Esc clears selection.
    frame(&mut app, esc());
    assert!(app.session.selection.is_empty());

    // Docked Inspector is NOT collapsed by Esc.
    app.set_panel_placement(
        PanelId::Inspector,
        crate::components::panel::PanelPlacement::DockRight,
    );
    app.open_panel(PanelId::Inspector);
    frame(&mut app, Vec::new());
    frame(&mut app, esc());
    assert!(app.panels.is_expanded(PanelId::Inspector, true));
}

#[test]
fn escape_inside_focused_inspector_field_blurs_first_then_collapses() {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let frame = |app: &mut LunarSchemUi, events| {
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
    let esc = || {
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    };

    let _ = app
        .session
        .execute("sel.set", &serde_json::json!({ "instances": [0] }));
    app.sync_from_revision();
    app.open_panel(PanelId::Inspector);
    app.focus_inspector_primary_prop = true;
    frame(&mut app, Vec::new());
    frame(&mut app, Vec::new());
    assert!(!app.panels.inspector.collapsed);
    assert!(matches!(app.text_focus, Some(TextFocus::Elsewhere)));

    // 1st Esc leaves text focus (without collapsing Inspector).
    frame(&mut app, esc());
    assert!(!app.panels.inspector.collapsed);

    // 2nd Esc collapses floating Inspector.
    frame(&mut app, esc());
    assert!(app.panels.inspector.collapsed);
}

/// A browser in full screen gets Esc only when `escape_has_work` is `false`: a state that Esc does not
/// end would keep the user there.
#[test]
fn pressing_escape_always_comes_to_an_end() {
    type Start = (&'static str, fn(&mut LunarSchemUi));
    let starts: [Start; 12] = [
        ("a tool", |app| app.set_tool(ActiveTool::Wire)),
        ("a wire", |app| {
            app.set_tool(ActiveTool::Wire);
            app.wire_draw.start = Some(lunarschem_core::Point::new(0.0, 0.0));
        }),
        ("a selection", |app| {
            let _ = app
                .session
                .execute("sel.set", &serde_json::json!({ "instances": [0] }));
            app.sync_from_revision();
        }),
        ("the picker", |app| app.open_component_picker()),
        ("the palette", |app| app.toggle_command_palette()),
        ("quick open", |app| app.toggle_quick_open()),
        ("the preferences", |app| app.preferences_open = true),
        ("an error", |app| app.report_error("wrong".to_owned())),
        ("the inspector", |app| app.open_panel(PanelId::Inspector)),
        ("the waveforms", |app| {
            app.deliver_raw_import("test.raw", RAW);
            app.waveform_ui.extras.show_shortcuts_help = true;
        }),
        ("the axis dialog", |app| {
            app.deliver_raw_import("test.raw", RAW);
            app.waveform_ui.axis_dialog = Some(AxisEditDialog::for_add_expr(None));
        }),
        ("the start page", |app| app.view = AppView::Home),
    ];
    let everything = |app: &mut LunarSchemUi| {
        for (_, start) in &starts {
            start(app);
        }
        app.view = AppView::Workspace;
    };
    let all = [("everything", &everything as &dyn Fn(&mut LunarSchemUi))];
    let one_by_one = starts
        .iter()
        .map(|(name, start)| (*name, start as &dyn Fn(&mut LunarSchemUi)));
    for (name, start) in one_by_one.chain(all) {
        let ctx = egui::Context::default();
        let mut app = LunarSchemUi::new();
        let frame = |app: &mut LunarSchemUi, events| {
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
        frame(&mut app, Vec::new());
        assert!(!app.escape_has_work(&ctx), "{name}: before");
        start(&mut app);
        frame(&mut app, Vec::new());
        frame(&mut app, Vec::new());
        assert!(app.escape_has_work(&ctx), "{name}: nothing to end");
        let mut presses = 0;
        while app.escape_has_work(&ctx) {
            presses += 1;
            assert!(presses < 25, "{name} does not end");
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            frame(&mut app, Vec::new());
        }
    }
}
