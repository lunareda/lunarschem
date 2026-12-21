// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Event, Modifiers, RawInput};

use super::*;

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn arrows_skip_disabled_rows_and_enter_activates() {
    let ctx = egui::Context::default();
    let rows = [
        ListRow::new("Wire"),
        ListRow::new("Probe").enabled(false),
        ListRow::new("Zoom"),
    ];
    let run = |selected, events| {
        let mut out = ListResponse::default();
        let _ = ctx.run(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    out = SelectList::new(selected).keyboard(true).show(
                        ui,
                        &UiTheme::default(),
                        &rows,
                        |_, _| {},
                    );
                });
            },
        );
        out
    };
    assert_eq!(run(Some(0), vec![press(Key::ArrowDown)]).selected, Some(2));
    assert_eq!(run(Some(2), vec![press(Key::ArrowDown)]).selected, None);
    assert_eq!(run(Some(2), vec![press(Key::Enter)]).activated, Some(2));
    assert_eq!(run(None, vec![press(Key::Enter)]).activated, Some(0));
}

/// A narrow panel drew file names over their `SCH` caption (2026-12-21). The
/// label keeps its room; the caption shrinks, then goes, and they never meet.
#[test]
fn row_label_and_trailing_text_never_overlap() {
    use super::{RowWidths, TRAILING_GAP};
    let fits = RowWidths::fit(300.0, 120.0, Some(30.0));
    assert_eq!(fits.label, 120.0);
    assert_eq!(fits.trailing, Some(30.0));

    for room in [60.0_f32, 140.0, 160.0, 200.0] {
        let w = RowWidths::fit(room, 150.0, Some(180.0));
        let used = w.label + w.trailing.map_or(0.0, |t| t + TRAILING_GAP);
        assert!(used <= room + 0.01, "room {room}: {w:?}");
    }
    assert_eq!(RowWidths::fit(140.0, 150.0, Some(30.0)).trailing, None);
}
