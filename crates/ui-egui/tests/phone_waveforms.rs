// SPDX-License-Identifier: GPL-3.0-or-later
//! The waveform viewer on a phone (plan/mobile-browser-layout.md, phase 6): one
//! pane at a time with a switcher, a row of buttons that open sheets, taps that
//! place the cursors, pinch and pan with two fingers, the menu as an action
//! sheet and the expression dialog as a sheet.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase, Vec2};
use ferroschem_ui_egui::PanelId;
use ferroschem_ui_egui::waveform::paint::build_active_plot_spec;
use ferroschem_ui_egui::waveform::phone::PhoneWaveSheet;
use ferroschem_waveform::PlotTheme;

const W: f32 = 390.0;
const H: f32 = 844.0;

/// Two signals over 1 ms, ten points each.
fn raw() -> Vec<u8> {
    let mut text = String::from(
        "Title: test\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 3\nNo. Points: 11\nVariables:\n\t0\ttime\ttime\n\t1\tv(vin)\tvoltage\n\t2\tv(out)\tvoltage\nValues:\n",
    );
    for i in 0..=10 {
        let t = f64::from(i) * 1e-4;
        let vin = f64::from(i) * 0.5;
        let out = f64::from(i) * 0.25;
        text.push_str(&format!("{i}\t{t:e}\n\t{vin:e}\n\t{out:e}\n"));
    }
    text.into_bytes()
}

/// A phone with results loaded, the viewer open as a page, and two panes.
fn phone() -> Result<Harness, String> {
    let mut h = Harness::new();
    h.size = Vec2::new(W, H);
    h.idle(3);
    h.app.deliver_raw_import("test.raw", &raw());
    h.idle(3);
    h.app.open_panel(PanelId::Waveforms);
    h.idle(3);
    let wf = &mut h.app.waveform_ui;
    wf.panes.clear();
    wf.active_pane_idx = None;
    wf.add_pane_for("v(vin)");
    wf.add_pane_for("v(out)");
    wf.select_pane(0);
    h.idle(3);
    if !h.has("waveform.plot") {
        return Err("the viewer is not showing".to_owned());
    }
    Ok(h)
}

fn tap(h: &mut Harness, pos: Pos2) {
    h.frame(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        h.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    h.idle(2);
}

fn tap_control(h: &mut Harness, id: &str) -> Result<(), String> {
    let pos = h.control(id)?.center();
    tap(h, pos);
    Ok(())
}

/// The plot's area left of its X axis labels and inside its frame, roughly.
fn plot_point(h: &Harness, fx: f32) -> Result<Pos2, String> {
    let plot = h.control("waveform.plot")?;
    Ok(Pos2::new(
        plot.left() + plot.width() * fx,
        plot.top() + plot.height() * 0.45,
    ))
}

fn pane_count(h: &Harness) -> Result<usize, String> {
    let ds = h.app.session.sim_dataset().ok_or("no results")?;
    let spec = build_active_plot_spec(ds, &h.app.waveform_ui, 390, 500, PlotTheme::Dark)
        .ok_or("no spec")?;
    Ok(spec.panes.len())
}

#[test]
fn a_phone_shows_one_pane_with_a_switcher_and_the_sheet_buttons() -> Result<(), String> {
    let mut h = phone()?;
    assert!(h.app.waveform_ui.phone.on);
    for id in [
        "waveform.phone.signals",
        "waveform.phone.cursors",
        "waveform.phone.measure",
        "waveform.phone.more",
        "waveform.phone.pane.0",
        "waveform.phone.pane.1",
    ] {
        assert!(h.has(id), "missing {id}");
    }
    // The desktop toolbar and the side drawer stay away.
    assert!(!h.has("waveform.fit"));
    assert!(!h.has("waveform.side_drawer"));
    for id in ["signals", "cursors", "measure", "more"] {
        let rect = h.control(&format!("waveform.phone.{id}"))?;
        assert!(rect.height() >= 44.0, "{id} is {rect:?}");
    }
    assert_eq!(pane_count(&h)?, 1);

    tap_control(&mut h, "waveform.phone.pane.1")?;
    assert_eq!(h.app.waveform_ui.target_pane_index(), Some(1));
    assert_eq!(pane_count(&h)?, 1);

    // Off a phone, every pane shows again.
    h.size = Vec2::new(1280.0, 800.0);
    h.idle(3);
    assert!(!h.app.waveform_ui.phone.on);
    assert_eq!(pane_count(&h)?, 2);
    Ok(())
}

#[test]
fn the_buttons_open_sheets_and_more_holds_the_keyboard_actions() -> Result<(), String> {
    let mut h = phone()?;
    tap_control(&mut h, "waveform.phone.signals")?;
    assert_eq!(h.app.waveform_ui.phone.sheet, Some(PhoneWaveSheet::Signals));
    assert!(h.has("waveform.phone.sheet.signals"));
    assert!(h.has("waveform.sig.v(out)"));

    tap_control(&mut h, "waveform.phone.cursors")?;
    assert_eq!(h.app.waveform_ui.phone.sheet, Some(PhoneWaveSheet::Cursors));

    h.app.waveform_ui.x_range = Some((2e-4, 4e-4));
    tap_control(&mut h, "waveform.phone.more")?;
    for id in [
        "fit",
        "undo_zoom",
        "nudge_back",
        "nudge_forward",
        "spectrum",
        "add_expr",
    ] {
        assert!(h.has(&format!("waveform.phone.more.{id}")), "missing {id}");
    }
    tap_control(&mut h, "waveform.phone.more.fit")?;
    assert_eq!(h.app.waveform_ui.x_range, None);
    assert_eq!(h.app.waveform_ui.phone.sheet, None);
    Ok(())
}

#[test]
fn taps_place_cursor_a_then_cursor_b() -> Result<(), String> {
    let mut h = phone()?;
    assert!(!h.app.waveform_ui.cursors_enabled);
    let left = plot_point(&h, 0.35)?;
    tap(&mut h, left);
    assert!(h.app.waveform_ui.cursors_enabled);
    let a = h.app.waveform_ui.cursor_a;

    let right = plot_point(&h, 0.8)?;
    tap(&mut h, right);
    let wf = &h.app.waveform_ui;
    assert!(
        (wf.cursor_a - a).abs() < 1e-12,
        "A moved: {a} -> {}",
        wf.cursor_a
    );
    assert!(
        wf.cursor_b > wf.cursor_a,
        "B {} not right of A {}",
        wf.cursor_b,
        wf.cursor_a
    );

    // A drag that starts on cursor B's line moves B, not the view.
    let b_before = wf.cursor_b;
    let range_before = wf.x_range;
    h.drag(right + Vec2::new(12.0, 0.0), right - Vec2::new(60.0, 0.0));
    h.idle(2);
    let wf = &h.app.waveform_ui;
    assert!(
        wf.cursor_b < b_before,
        "B did not move: {b_before} -> {}",
        wf.cursor_b
    );
    assert_eq!(wf.x_range, range_before);
    Ok(())
}

fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
    Event::Touch {
        device_id: TouchDeviceId(0),
        id: TouchId(id),
        phase,
        pos,
        force: None,
    }
}

#[test]
fn two_fingers_pinch_to_zoom_x_and_one_finger_pans() -> Result<(), String> {
    let mut h = phone()?;
    let mid = plot_point(&h, 0.55)?;
    let (a0, b0) = (mid - Vec2::new(40.0, 0.0), mid + Vec2::new(40.0, 0.0));
    h.frame(vec![
        touch(0, TouchPhase::Start, a0),
        Event::PointerMoved(a0),
        Event::PointerButton {
            pos: a0,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ]);
    h.frame(vec![touch(1, TouchPhase::Start, b0)]);
    for step in 1..=4 {
        let d = Vec2::new(15.0 * step as f32, 0.0);
        h.frame(vec![
            touch(0, TouchPhase::Move, a0 - d),
            touch(1, TouchPhase::Move, b0 + d),
            Event::PointerMoved(a0 - d),
        ]);
    }
    let end = a0 - Vec2::new(60.0, 0.0);
    h.frame(vec![
        touch(0, TouchPhase::End, end),
        touch(1, TouchPhase::End, b0 + Vec2::new(60.0, 0.0)),
        Event::PointerButton {
            pos: end,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
        Event::PointerGone,
    ]);
    h.idle(2);
    let (lo, hi) = h.app.waveform_ui.x_range.ok_or("the pinch did not zoom")?;
    assert!(hi - lo < 0.9e-3, "the X span is still {}", hi - lo);
    // Lifting two fingers places no cursor.
    assert!(!h.app.waveform_ui.cursors_enabled);

    let from = plot_point(&h, 0.6)?;
    h.drag(from, from + Vec2::new(80.0, 0.0));
    h.idle(2);
    let (lo2, hi2) = h.app.waveform_ui.x_range.ok_or("the pan lost the zoom")?;
    assert!(lo2 < lo, "a drag right did not pan back: {lo} -> {lo2}");
    assert!(
        ((hi2 - lo2) - (hi - lo)).abs() < 1e-9,
        "the pan changed the span"
    );
    Ok(())
}

#[test]
fn a_long_press_opens_the_menu_as_an_action_sheet() -> Result<(), String> {
    let mut h = phone()?;
    let pos = plot_point(&h, 0.5)?;
    // egui reports a long touch as a secondary click.
    h.frame(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        h.frame(vec![Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    h.idle(2);
    let sheet = h.control("waveform.phone.menu")?;
    assert!(sheet.width() >= W - 1.0, "the menu is {sheet:?}");
    assert!((sheet.bottom() - H).abs() < 2.0, "the menu is {sheet:?}");
    tap_control(&mut h, "waveform.phone.menu.close")?;
    assert!(!h.has("waveform.phone.menu"));
    Ok(())
}

#[test]
fn the_expression_dialog_opens_as_a_sheet() -> Result<(), String> {
    let mut h = phone()?;
    tap_control(&mut h, "waveform.phone.more")?;
    tap_control(&mut h, "waveform.phone.more.add_expr")?;
    assert!(h.app.waveform_ui.axis_dialog.is_some());
    let dialog: Rect = h.control("waveform.dialog")?;
    assert!(dialog.width() >= W - 1.0, "the dialog is {dialog:?}");
    assert!(
        (dialog.bottom() - H).abs() < 2.0,
        "the dialog is {dialog:?}"
    );
    let field = h.control("waveform.dialog.expr")?;
    assert!(field.width() > 300.0, "the field is {field:?}");
    Ok(())
}

#[test]
fn a_phone_draws_the_axis_labels_inside_so_the_plot_fills_the_page() -> Result<(), String> {
    let h = phone()?;
    let ds = h.app.session.sim_dataset().ok_or("no results")?;
    let spec = build_active_plot_spec(ds, &h.app.waveform_ui, 390, 500, PlotTheme::Dark)
        .ok_or("no spec")?;
    assert!(spec.labels_inside, "a phone keeps the labels inside");
    let layout =
        ferroschem_waveform::build_plot_layout(&ds.plots[0], &spec).map_err(|e| e.to_string())?;
    let pane = layout.panes.first().ok_or("no pane")?;
    assert!(
        pane.rect.w > 390.0 - 10.0,
        "the pane leaves room for outside labels: {:?}",
        pane.rect
    );

    // An export keeps them outside, as on a larger screen.
    let mut desk = h.app.waveform_ui.clone();
    desk.phone.on = false;
    let spec = build_active_plot_spec(ds, &desk, 390, 500, PlotTheme::Dark).ok_or("no spec")?;
    assert!(!spec.labels_inside);
    Ok(())
}

#[test]
fn an_operating_point_puts_its_filter_on_its_own_row() -> Result<(), String> {
    let mut h = Harness::new();
    h.size = Vec2::new(W, H);
    h.idle(3);
    let raw = "Title: op\nDate: today\nPlotname: Operating Point\nFlags: real\nNo. Variables: 3\nNo. Points: 1\nVariables:\n\t0\tv(in)\tvoltage\n\t1\tv(mid)\tvoltage\n\t2\ti(v1)\tcurrent\nValues:\n0\t3.0\n\t1.1\n\t-1e-3\n";
    h.app.deliver_raw_import("op.raw", raw.as_bytes());
    h.idle(3);
    h.app.open_panel(PanelId::Waveforms);
    h.idle(3);
    let filter = h.control("waveform.op.filter")?;
    let plot_lines = h.control("waveform.op.plot_lines")?;
    assert!(
        !filter.intersects(plot_lines),
        "{filter:?} runs under {plot_lines:?}"
    );
    assert!(
        filter.top() >= plot_lines.bottom() - 0.5,
        "not on its own row"
    );
    Ok(())
}
